"""Integration check with an isolated real Claude Code binary + fake loopback API.
Pass LabTwin.exe and a local path to the signed official Claude Code executable.
No credentials are inherited. The only file in the test workspace is a random test marker.
"""
from pathlib import Path
import os,subprocess,sys,threading,json,http.server,shutil,secrets
from local_codex import test_profile,dump,STEPS

class ClaudeFixture(http.server.BaseHTTPRequestHandler):
    def log_message(self,*a):pass
    def do_CONNECT(self):self.send_error(403)
    def do_GET(self):self.send_error(404)
    def send_bytes(self,data,kind):
        self.send_response(200)
        self.send_header('Content-Type',kind)
        self.send_header('Content-Length',str(len(data)))
        self.end_headers();self.wfile.write(data)
    def do_POST(self):
        b=self.rfile.read(int(self.headers.get('Content-Length','0')))
        if self.path.startswith("/v1/messages/count_tokens"):
            return self.send_bytes(b'{"input_tokens":10}',"application/json")
        if not self.path.startswith('/v1/messages'):
            self.send_error(404);return
        msg=json.loads(b)
        with self.server.lock:
            names=[t.get("name") for t in msg.get('tools',[])]
            prev=msg["messages"][-1].get("content")
            if self.server.turn==0: print("Tool available:",names, "UI context:", "mcp__labrelay__set_plan" in dump(msg), flush=True)
            n=self.server.turn
            # Background calls without the LabTwin tools never advance the test.
            if hasattr(self.server,"respond"):
                step=self.server.respond(msg,prev) if "Twin.md" in dump(msg) else None
            else:
                if "Read" not in names:n=len(STEPS)
                if n==1:print("first ack",dump(prev)[:220],flush=True)
                if n==3:self.server.command_ok=self.server.expected in dump(prev)
                if n==4:self.server.received="已收到" in dump(prev)
                step=STEPS[n] if n<len(STEPS) else None
            if step is not None:
                tool,args=step
                name='mcp__labrelay__'+tool
                if tool=='native':name,args='Read',{'file_path':str(self.server.task/'native-proof.txt')}
                block={'type':'tool_use','name':name,'input':args,'id':f'toolu_{n}'}
                stop="tool_use";self.server.turn+=1
            else:block={'type':'text','text':getattr(self.server,'response_text','OK')};stop="end_turn"
            result={'id':f'msg_fixture_{n}','type':'message','model':msg['model'],'role':'assistant',
                'content':[block],'stop_reason':stop,'stop_sequence':None,'usage':{'input_tokens':150,'output_tokens':12}}
            if not msg.get('stream'):
                return self.send_bytes(dump(result).encode(),"application/json")
            empty={**result,'stop_reason':None,'content':[]}
            content={**block,"input":{}} if stop=="tool_use" else {"type":"text","text":""}
            delta={"type":"input_json_delta","partial_json":dump(block['input'])} if stop=="tool_use" else {"type":"text_delta","text":block["text"]}
            events=[
              {'type':'message_start','message':empty},
              {'type':'content_block_start','index':0,'content_block':content},
              {'type':'content_block_delta','index':0,'delta':delta},
              {'type':'content_block_stop','index':0},
              {'type':'message_delta','delta':{'stop_reason':stop,'stop_sequence':None},'usage':{'output_tokens':12}},
              {'type':'message_stop'}]
            data=''.join(f"event: {e['type']}\ndata: {dump(e)}\n\n" for e in events).encode()
            self.send_bytes(data,"text/event-stream")

def main():
    exe=Path(sys.argv[1]).resolve()
    cli=Path(sys.argv[2]).resolve()
    assert cli.name=="claude.exe" and cli.is_file()
    with test_profile() as folder, http.server.ThreadingHTTPServer(("127.0.0.1",0),ClaudeFixture) as server:
        tmp=Path(folder)
        dest=tmp/"Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/0123456789ab/claude.exe";dest.parent.mkdir(parents=True)
        shutil.copyfile(cli,dest)
        base=f"http://127.0.0.1:{server.server_port}"
        server.task=tmp/"LabTwin/dialog/connection-test";server.task.mkdir(parents=True)
        server.expected=secrets.token_hex(20)
        (server.task/"native-proof.txt").write_text(server.expected)
        server.turn=0;server.lock=threading.Lock()
        server.command_ok=server.received=False
        env={k:os.environ[k] for k in ["SystemRoot","WINDIR","SystemDrive","ProgramFiles","OS","PROCESSOR_ARCHITECTURE","COMSPEC","PATHEXT"] if k in os.environ}
        env.update({k:folder for k in ["HOME","USERPROFILE","LOCALAPPDATA","APPDATA","TMP","TEMP","ProgramData"]})
        env.update(CLAUDE_CONFIG_DIR=str(tmp/'claudecfg'),ANTHROPIC_API_KEY="test-only",
            PATH=os.pathsep.join([str(Path(env["SystemRoot"])/"System32"),str(Path(env["ProgramFiles"])/"Git/cmd")]),
            CLAUDE_CODE_GIT_BASH_PATH=str(Path(env["ProgramFiles"])/"Git/bin/bash.exe"),
            ANTHROPIC_BASE_URL=base,CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC='1',DISABLE_AUTOUPDATER='1',
            HTTP_PROXY=base,HTTPS_PROXY=base,ALL_PROXY=base,NO_PROXY='127.0.0.1,localhost',
            LABRELAY_HOME=str(tmp/"instances"))
        detected=json.loads(subprocess.check_output([str(exe),"--list-agents"],env=env,cwd=tmp,timeout=25,creationflags=subprocess.CREATE_NO_WINDOW))
        assert any(d["kind"]=="claude" and d["available"] and Path(d["path"])==dest for d in detected)
        print("PASS: discovered desktop-bundled Claude Code without PATH")
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            p=subprocess.run([str(exe),"--check-agent","claude"],env=env,cwd=tmp,capture_output=True,timeout=85,creationflags=subprocess.CREATE_NO_WINDOW)
        finally:server.shutdown()
        result=json.loads(p.stdout or b'{}');print(result,server.command_ok,server.received,server.turn)
        assert p.returncode==0 and result.get("status")=="completed" and server.received and server.command_ok
if __name__=='__main__':main()
