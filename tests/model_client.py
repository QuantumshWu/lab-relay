"""Loopback test model for the actual Codex and Claude Code CLIs.
No subscription files, network model or real Feishu credentials in this QA profile.
"""
import http.server,threading,subprocess,os,json,sys,uuid,time
from pathlib import Path
from local_codex import test_profile

def dump(data):return json.dumps(data,ensure_ascii=False)
class Endpoint(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def do_GET(self):self.send_error(404)
    def do_CONNECT(self):self.send_error(403)
    def send_payload(self,payload,mime):
        self.send_response(200)
        self.send_header('Content-Type',mime)
        self.send_header('Content-Length',str(len(payload)))
        self.end_headers(); self.wfile.write(payload)
    def do_POST(self):
        raw=self.rfile.read(int(self.headers.get('Content-Length','0')))
        if b"OWNER_PRIVATE_NOTE" in raw:self.server.exposed=True
        if self.path.startswith("/v1/messages/count_tokens"):
            return self.send_payload(b'{"input_tokens":120}',"application/json")
        codex=self.path.startswith("/v1/responses")
        if not codex and not self.path.startswith("/v1/messages"):
            return self.send_error(404)
        body=json.loads(raw)
        names=[str(t.get("name",t.get("type"))) for t in body.get("tools",[])]
        bad={"Read","Bash","Glob","Edit","Write","PowerShell","shell_command","exec_command","apply_patch","view_image","image_generation","web_search"}
        if bad.intersection(names):
            self.server.bad_tools=names
            return self.send_error(400)
        prompt=dump(body.get('input') or body.get('messages'))
        if "LABTWIN_STREAM_CASE" in prompt:
            revised="改成 88 kHz" in prompt
            response={"action":"answer","value":"新条件是 88 kHz，结果已经更新。" if revised else "已核对输入条件，正在进行第一轮计算。最早的测试值为 100 kHz。"}
        elif 'RABI_REQUEST' in prompt:
            if 'LABTWIN_RABI_DONE' in prompt:
                self.server.visual_ok=all(x in prompt for x in ('rabi.png','population.csv','staged'))
                response={"action":"answer","value":"理想模型计算。π 脉冲 5 μs，振荡周期 10 μs。"}
            elif not getattr(self.server,'visual_started',False):
                from pathlib import Path
                self.server.visual_started=True
                program=(Path(__file__).parent/"rabi_example.py").read_text(encoding="utf8")
                response={"action":"shell","value":"python - <<'PY'\n"+program+"\nPY"}
            else:
                response={"action":"answer","value":"PLOT_FAILED"}
        elif 'LABRELAY_MODEL_OK' in prompt:
            response={"action":"answer","value":"LABRELAY_MODEL_OK"}
            self.server.probes+=1
        elif "R81" in prompt and "37 ohm" in prompt and "What is the value" in prompt:
            if "R81 procedure card" in prompt and not self.server.office:
                assert "identity" in prompt and "feishu" in prompt
                response={"action":"feishu","value":dump({"op":"identity"})}
                self.server.office+=1
            elif "R81 procedure card" in prompt and "HERMES_VERIFIED_VALUE" not in prompt:
                self.server.identity=("Tester" in prompt and "ou_permitted_fixture" in prompt)
                response={"action":"reference","value":getattr(self.server,"revision","v1")+"-1"}
                self.server.references+=1
            elif "R81 procedure card" in prompt and "APPROVED_SKILL_QA" not in prompt:
                response={"action":"reference","value":getattr(self.server,"revision","v1")+"-2"}
                self.server.references+=1
            elif "10027" in prompt:
                response={"action":"answer","value":"37 ohm, 10027"}
                self.server.returned+=1
            else:
                response={"action":"shell","value":"python -c 'print(37 * 271)' > /workspace/R81-result.txt && cat /workspace/R81-result.txt"}
                self.server.command+=1
        else:
            response={"action":"answer","value":"LabTwin QA"}
            self.server.other+=1
        reply=dump(response)
        id=uuid.uuid4().hex
        if codex:
            item={"type":"message","role":"assistant","id":"msg_"+id,"status":"completed",
                  "content":[{"type":"output_text","text":reply,"annotations":[]}]}
            events=[{"type":"response.created","response":{"id":"resp_"+id,"status":"in_progress"}},
                {"type":"response.output_item.done","output_index":0,"item":item},
                {"type":"response.completed","response":{"id":"resp_"+id,"status":"completed","output":[item]}}]
        else:
            block={"type":"text","text":reply}
            result={"id":"msg_"+id,"type":"message","model":body["model"],"role":"assistant","content":[block],
                    "stop_reason":"end_turn","stop_sequence":None,"usage":{"input_tokens":100,"output_tokens":27}}
            if not body.get("stream"):return self.send_payload(dump(result).encode(),"application/json")
            events=[{"type":"message_start","message":{**result,"stop_reason":None,"content":[]}},
                    {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},
                    {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":reply}},
                    {"type":"content_block_stop","index":0},
                    {"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":None},"usage":{"output_tokens":27}},
                    {"type":"message_stop"}]
        if "LABTWIN_STREAM_CASE" in prompt and not revised:
            prefix=reply[:reply.index("最早")]
            if codex:
                start=[events[0],{"type":"response.output_item.added","output_index":0,"item":{**item,"content":[],"status":"in_progress"}},
                       {"type":"response.content_part.added","item_id":item["id"],"output_index":0,"content_index":0,"part":{"type":"output_text","text":"","annotations":[]}},
                       {"type":"response.output_text.delta","item_id":item["id"],"output_index":0,"content_index":0,"delta":prefix}]
                tail=[{"type":"response.output_text.delta","item_id":item["id"],"output_index":0,"content_index":0,"delta":reply[len(prefix):]},*events[1:]]
            else:
                start=[*events[:2],{**events[2],"delta":{"type":"text_delta","text":prefix}}]
                tail=[{**events[2],"delta":{"type":"text_delta","text":reply[len(prefix):]}},*events[3:]]
            self.send_response(200);self.send_header("Content-Type","text/event-stream");self.end_headers()
            try:
                for batch in [start,tail]:
                    self.wfile.write("".join(f"event: {e['type']}\ndata: {dump(e)}\n\n" for e in batch).encode())
                    self.wfile.flush()
                    if batch is start:time.sleep(10)
            except OSError:pass
            return
        data="".join(f"event: {e['type']}\ndata: {dump(e)}\n\n" for e in events).encode()
        self.send_payload(data,"text/event-stream")

class Server(http.server.ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1",0),Endpoint)
        self.office=0;self.identity=False;self.references=0;self.probes=0; self.other=0; self.command=0; self.returned=0;self.bad_tools=[];self.exposed=False
        self.base=f"http://127.0.0.1:{self.server_port}"
        threading.Thread(target=self.serve_forever,daemon=True).start()
    def env(self,folder):
        root=Path(folder)
        env={k:os.environ[k] for k in ("SystemRoot","WINDIR","SystemDrive","ProgramFiles","ProgramFiles(x86)","PATHEXT","OS","PROCESSOR_ARCHITECTURE","COMSPEC") if k in os.environ}
        for key in ("HOME","USERPROFILE","LOCALAPPDATA","APPDATA","TMP","TEMP","ProgramData","LABRELAY_HOME","CODEX_HOME","CLAUDE_CONFIG_DIR"):
            p=root/key;p.mkdir(exist_ok=True);env[key]=str(p)
        env.update(PATH=os.pathsep.join([str(Path(env["SystemRoot"])/p) for p in ["System32","System32/WindowsPowerShell/v1.0"]]),
            CODEX_API_KEY="test-only",OPENAI_BASE_URL=self.base+"/v1",OPENAI_MODEL="gpt-5.4",
            ANTHROPIC_BASE_URL=self.base,ANTHROPIC_API_KEY="test-only",CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
            DISABLE_AUTOUPDATER="1",HTTP_PROXY=self.base,HTTPS_PROXY=self.base,ALL_PROXY=self.base,NO_PROXY="localhost,127.0.0.1")
        return env
    def __exit__(self,*args):
        self.shutdown()
        super().__exit__(*args)

if __name__=="__main__":
    exe=Path(sys.argv[1]).resolve()
    with test_profile() as folder, Server() as server:
        for name,path in [("codex",""),("claude",os.getenv("LABRELAY_CLAUDE_TEST",""))]:
            if not path and name=="claude":continue
            before=server.probes;env=server.env(folder)
            # Claude Code also reads .claude/CLAUDE.md of every folder above its working directory, such as the real profile.
            for note in [Path(env["CODEX_HOME"])/"AGENTS.md",Path(folder)/".claude/CLAUDE.md"]:
                note.parent.mkdir(exist_ok=True);note.write_text("OWNER_PRIVATE_NOTE",encoding="utf8")
            r=subprocess.run([exe,"--check-model",name,path],cwd=folder,env=env,
                timeout=75,capture_output=True,creationflags=subprocess.CREATE_NO_WINDOW)
            out=json.loads(r.stdout)
            print(name,r.returncode,out,server.probes,server.bad_tools)
            assert r.returncode==0 and out["ready"] and server.probes>before and not server.bad_tools and not server.exposed
            print("PASS: real",name,"model adapter with no native host execution tools or private instructions")
