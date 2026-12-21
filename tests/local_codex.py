"""Real Codex app-server, isolated profile, loopback-only API and real command.
No user account, network service or permanent settings are used."""
import http.server
import json
import os
import secrets,sys,contextlib
import shutil
import subprocess
import tempfile
import threading
from pathlib import Path


STEPS = [
    ("set_plan", {"steps": ["测试双向通信"]}),
    ("update_step", {"index": 1, "state": "running", "detail": "已连接到本机窗口"}),
    ("native", {}),
    ("ask_user", {"question": "是否收到这条联调消息？", "options": ["已收到", "结束测试"]}),
    ("show_report", {"text": "已收到"}),
    ("update_step", {"index": 1, "state": "done", "detail": "已完成联调"}),
    ("complete_task", {"summary": "已验证双向通信", "success": True}),
]


def dump(value):
    return json.dumps(value, ensure_ascii=False)


def tool_call(body,n,task,step=None):
    name,args=step or STEPS[n]
    tools=list(body.get("tools") or [])
    for part in body["input"]:
        if part.get("type")=="additional_tools": tools.extend(part["tools"])
    command=args.get("cmd") or "Get-Content -LiteralPath '"+str(task/"native-proof.txt").replace("'","''")+"' -Raw"
    tool="labrelay_"+name
    namespace=None
    if name=="native":
        if any(t.get("name")=="exec_command" for t in tools):
            tool="exec_command"
            args={**args,"cmd":command,"yield_time_ms":28000}
        else:
            tool="shell_command"
            args={**{k:v for k,v in args.items() if k!="cmd"},"command":command}
    elif name=="poll":
        tool="write_stdin"
    for t in tools:
        if t.get("type")=="namespace" and t.get("name")=="functions":
            return {"type":"custom_tool_call","id":f"ctc_{n}","call_id":f"call_{n}",
                    "namespace":"functions","name":"exec","input":f"text(await tools.{tool}({dump(args)}))"}
        if t.get("type")=="namespace" and any(x.get("name")==tool for x in t.get("tools",[])):
            namespace=t["name"]
    item={"type":"function_call","id":f"fc_{n}","call_id":f"call_{n}","name":tool,"arguments":dump(args)}
    if namespace: item["namespace"]=namespace
    return item


class Mock(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_CONNECT(self):
        # Fail closed for all proxy traffic, never tunnel a connection.
        self.send_error(403)

    def do_GET(self):
        self.send_error(404)

    def do_POST(self):
        if self.path != "/v1/responses" or self.headers.get("Authorization") != "Bearer test-only":
            self.send_error(403)
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        n = self.server.turn
        answers = [x for x in body["input"] if x.get("type") in
                   ("function_call_output", "custom_tool_call_output")]
        if n and not hasattr(self.server,"send_study") and (not answers or answers[-1].get("call_id") != f"call_{n-1}"):
            self.send_error(400)
            return
        if not hasattr(self.server,"respond") and n==3:
            self.server.command_ok=self.server.expected in dump(answers[-1]["output"])
            if not self.server.command_ok:print("Command test error",str(answers[-1]["output"])[:500])
        if not hasattr(self.server,"respond") and n == 4:
            self.server.received = "已收到" in dump(answers[-1]["output"])
        if hasattr(self.server, "respond"):
            step = self.server.respond(body, answers)
        else:
            step = STEPS[n] if n<len(STEPS) else None
        if step is not None:
            item = tool_call(body, n,self.server.task,step)
        else:
            item = {"type": "message", "role": "assistant", "id": f"msg_{n}", "status": "completed",
                    "content": [{"type": "output_text", "text": getattr(self.server,"response_text","OK"), "annotations": []}]}
        events = [
            {"type": "response.created", "response": {"id": f"resp_{n}", "status": "in_progress"}},
            {"type": "response.output_item.done", "output_index": 0, "item": item},
            {"type": "response.completed", "response": {"id": f"resp_{n}", "status": "completed",
                                                        "output": [item]}},
        ]
        self.server.turn += 1
        if hasattr(self.server,"send_study") and self.server.send_study(self,events,item):
            return
        data = "".join(f"event: {e['type']}\ndata: {dump(e)}\n\n" for e in events).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


@contextlib.contextmanager
def test_profile():
    # Match the ACL inheritance of a normal Windows user-created workspace.
    # Python 3.13 forces a special restrictive DACL on mode 0700 temp dirs.
    base=Path(os.environ["LOCALAPPDATA"])/"LabRelay-build"
    item=base/("cli-profile-"+secrets.token_hex(8))
    item.mkdir(parents=True,exist_ok=False)
    try:yield str(item)
    finally:
        if item.parent.resolve()==base.resolve() and not item.is_symlink() and item.name.startswith("cli-profile-"):
            shutil.rmtree(item,ignore_errors=True)


def main():
    with test_profile() as folder, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Mock) as server:
        tmp = Path(folder)
        base = f"http://127.0.0.1:{server.server_port}"
        exe = Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parents[1]/"dist/public/LabTwin.exe"
        server.expected=secrets.token_hex(24)
        server.command_ok=False
        task=tmp/"LabTwin/dialog/connection-test"
        task.mkdir(parents=True)
        server.task=task
        (task/"native-proof.txt").write_text(server.expected)
        print("Isolated native request:",exe.name,flush=True)
        server.turn = 0
        server.received = False
        home = tmp / "codex"
        home.mkdir()
        (home/"config.toml").write_text(f"""model_provider="labfixture"
model="gpt-5.4"
[windows]
sandbox="unelevated"
[projects.'{task.as_posix()}']
trust_level="trusted"
[model_providers.labfixture]
name="fixture"
base_url="{base}/v1"
wire_api="responses"
env_key="LAB_MOCK_KEY"
[analytics]
enabled=false
""")
        # No inherited CLI settings or credentials. Only the Windows package
        # registry is used to locate the real Codex binary.
        env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "SystemDrive", "ProgramFiles",
                                         "OS", "PROCESSOR_ARCHITECTURE") if k in os.environ}
        env.update({k: folder for k in ("HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA",
                                        "TMP", "TEMP", "ProgramData")})
        env.update(PATH=os.pathsep.join([str(Path(env["SystemRoot"])/x)for x in ["System32","System32/WindowsPowerShell/v1.0"]]), CODEX_HOME=str(home),
                   LAB_MOCK_KEY="test-only", OPENAI_BASE_URL=base + "/v1",
                   HTTP_PROXY=base, HTTPS_PROXY=base, ALL_PROXY=base,
                   NO_PROXY="localhost,127.0.0.1", LABRELAY_HOME=str(tmp / "instances"))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            p = subprocess.run([str(exe), "--check-agent", "codex"], env=env, cwd=tmp,
                               capture_output=True, timeout=80, creationflags=subprocess.CREATE_NO_WINDOW)
        finally:
            server.shutdown()
        result = json.loads(p.stdout or b"{}")
        print(dump(result), "rounds", server.turn, "answer", server.received,"native_read",server.command_ok)
        assert p.returncode == 0 and result["status"] == "completed"
        assert result["received"] and result["calls"] == len(STEPS)-1
        assert server.command_ok and server.received and server.turn >= len(STEPS)


if __name__ == "__main__":
    main()
