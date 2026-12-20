"""Opt-in real Windows WebView -> MSIX Codex -> Docker Desktop -> Hermes pilot.
Only disposable synthetic data. The Codex model is a loopback HTTP fixture,
the Feishu adapter runs with a local model and no external network, and real
delivery is deliberately left unconfirmed. All owner prompts are scripted.
"""
import http.server
import sys
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import threading
import uuid
from concurrent.futures import ThreadPoolExecutor

import journey
import local_codex
import window_probe as win
from windows_runtime import DOCKER, ENGINE, ROOT, docker

def ps(text):
    return "'" + str(text).replace("'","''") + "'"

class Sequence:
    def __init__(self,root,target):
        self.home=root
        self.target=target
        self.job="labrelay-"+target.name
        self.index=-1
        self.error=None
        self.finished=False
        self.ready=False
        self.args=["compose","--project-name",self.job,"--env-file",".env","-f","compose.yaml","-f","sealed.yaml"]
        assert not docker("ps","-aq","--filter",f"label=com.docker.compose.project={self.job}").strip()

    def fixture(self):
        root=self.target
        assert root.parent==self.home/"LABRELAY_HOME" and not root.is_symlink()
        assert (root/"state/.env").read_text().strip()=="FEISHU_ALLOW_ALL_USERS=false\nGATEWAY_ALLOW_ALL_USERS=false"
        assert "Sample R81 measured 37 ohm" in (root/"published/SOUL.md").read_text(encoding="utf8")
        with (root/"state/.env").open("a") as env:
            env.write("\nFEISHU_APP_ID=cli_fixture_pilot\nFEISHU_APP_SECRET=local_qa_only\nFEISHU_ALLOWED_USERS=ou_permitted_fixture\n")
        (root/"state/config.yaml").write_text("model: {default: local}\n")
        shutil.copyfile(ROOT/"tests/hermes_live.py",root/"state/hermes_live.py")
        (root/"sealed.yaml").write_text("services:\n  hermes:\n    network_mode: none\n    restart: 'no'\n")
        cfg=json.loads(docker(*self.args,"config","--format","json",cwd=root))["services"]["hermes"]
        assert cfg["network_mode"]=="none" and cfg["pull_policy"]=="never" and not cfg.get("ports")
        self.ready=True

    def answer(self,body,answers):
        if self.error:return None
        try:return self.act(body,answers)
        except Exception as error:
            self.error=f"{type(error).__name__} {str(error)[:790]}"
            print("Pilot failure",self.error,flush=True)
            return ("complete_task",dict(success=False,summary="隔离测试未完成。"))

    def act(self,body,answers):
        last=local_codex.dump(answers[-1]["output"]) if answers else ""
        if self.index in (1,5):
            session=re.search(r"(?:session ID |session_id[^\d]{1,8})(\d+)",last,re.I)
            if session:
                return ("poll",dict(session_id=int(session[1]),chars="",yield_time_ms=18000))
        self.index+=1
        i=self.index
        print("Pilot",i,flush=True)
        if i==0:
            request=local_codex.dump(body["input"])
            assert all(s in request for s in ("--instance-status",self.target.name,"guard.py --check","--prepare-image"))
            return ("set_plan",dict(steps=["核对本机镜像","在断网容器核对 R81","确认实际送达"]))
        if i==1:
            exe=ps(ROOT/"dist/public/LabTwin.exe")
            cmd=f"""$ErrorActionPreference='Stop'
$env:LABRELAY_HOME={ps(self.target.parent)}
$lab={exe}
$state=& $lab --instance-status {self.target.name} | Out-String | ConvertFrom-Json
Write-Output ("STATE current={{0}} engine={{1}} app={{2}} err={{3}}" -f $state.runtimeCurrent,$state.engine,$state.appReady,$state.error)
if (!$state.runtimeCurrent -or $state.appReady) {{ throw 'state' }}
if (!$state.engine -and !$state.permissionDenied) {{ throw 'docker diagnosis' }}
Write-Output 'INSTANCE_READY'"""
            return ("native",dict(cmd=cmd))
        if i==2:
            assert "INSTANCE_READY" in last, last[:775]
            print("Terminal and Docker can communicate directly:", "engine=True" in last)
            return ("inspect_instance",{})
        if i==3:
            assert "imageReady" in last and "true" in last and "runtimeCurrent" in last, last[:450]
            return ("ask_user",dict(question="下一项测试如何继续？",options=["结束测试"]))
        if i==4:
            assert "由你继续进行本地自检" in last and "不要发到飞书" in last
            self.fixture()
            return ("update_step",dict(index=2,state="running",detail="Hermes 正在处理样品 R81"))
        if i==5:
            params=ENGINE+self.args+["run","--rm","--no-deps","--pull","never","-T","-e",
                "LABRELAY_TEST_ONLY=sealed-fixture","hermes","/opt/hermes/.venv/bin/python","-u","/opt/lab/policy/guard.py","--check"]
            cmd=f"""$ErrorActionPreference='Stop'
Set-Location -LiteralPath {ps(self.target)}
$env:PATH={ps(DOCKER.parent)}+';'+$env:PATH
$pass=& {ps(DOCKER)} {' '.join(ps(a) for a in params)} | Where-Object {{ $_ -eq 'LABRELAY_OK' }}
if ($LASTEXITCODE -ne 0) {{ throw 'Hermes check failed' }}
$pass"""
            if "--full" in sys.argv:return ("native",dict(cmd=cmd))
            return ("native",dict(cmd=cmd,sandbox_permissions="require_escalated",justification="Run the isolated QA-only Docker project "+self.job+" with no network."))
        if i==6:
            assert "LABRELAY_OK" in last,last[:775]
            return ("confirm_delivery",{})
        if i==7:
            assert "approved" in last and "false" in last
            return ("show_report",{"text":"本机镜像、测试样品与消息路由已核对。未连接真实机构。"})
        if i==8:
            self.finished=True
            return ("complete_task",dict(summary="真实飞书收发尚未验证。",success=False))
        return None

def run(server,sequence,desktop,name,exe,home):
    win.checked(win.set_desk(desktop))
    win.checked(win.permonitor(-4))
    base=f"http://127.0.0.1:{server.server_port}"
    codex=home/"CODEX_HOME"
    codex.mkdir()
    # Fresh local profile has no Docker Desktop CLI plugin links. Discover
    # the official Compose plugin without copying anyone's config or login.
    docker_home=home/"USERPROFILE/.docker"
    docker_home.mkdir(parents=True)
    (docker_home/"config.json").write_text(json.dumps({"cliPluginsExtraDirs":[str(DOCKER.parent.parent/"cli-plugins")]}))
    (codex/"config.toml").write_text(f"""model_provider="labfixture"
model="gpt-5.4"
approval_policy="on-request"
[windows]
sandbox="unelevated"
[projects.'{sequence.target.as_posix()}']
trust_level="trusted"
[model_providers.labfixture]
name="fixture"
base_url="{base}/v1"
wire_api="responses"
env_key="LAB_MOCK_KEY"
[analytics]
enabled=false
""",encoding="utf8")
    env={k:os.environ[k] for k in ("LOCALAPPDATA","ProgramFiles","ProgramData")}
    env.update(PATH=os.pathsep.join([str(Path(os.environ["SystemRoot"])/d)
                          for d in ("System32","System32/WindowsPowerShell/v1.0")]),
               LAB_MOCK_KEY="test-only",OPENAI_BASE_URL=base+"/v1",HTTP_PROXY=base,HTTPS_PROXY=base,
               NO_PROXY="localhost,127.0.0.1",ALL_PROXY=base)
    journey.exercise(desktop,name,exe,home,1,pilot=env)
    saved=(home/"LOCALAPPDATA/LabTwin/dialog/last.json").read_text(encoding="utf8")
    assert json.loads(saved)["status"]=="blocked"
    assert all(x not in saved for x in ("ou_permitted","local_qa","由你继续","cli_fixture","37 ohm"))
    assert not sequence.error and sequence.finished
    if "--full" in sys.argv:print("PASS: Full Access selected in WebView -> Docker and Hermes without command approval")
    print("PASS: real WebView -> real Codex tools -> verified EXE image -> Docker Desktop -> real Hermes -> GUI receipt withheld")

def main():
    assert os.name=="nt"
    info=json.loads(subprocess.check_output([ROOT/"dist/public/LabTwin.exe","--image-info"]))
    assert docker("image","inspect",info["tag"],"--format",'{{index .Config.Labels "io.labrelay.runtime"}}').strip()==info["label"]
    with local_codex.test_profile() as folder,http.server.ThreadingHTTPServer(("127.0.0.1",0),local_codex.Mock) as server:
        root=Path(folder)
        sequence=Sequence(root,root/"LABRELAY_HOME"/("pilot-"+root.name[-12:]))
        server.turn=0;server.task=sequence.target;server.respond=sequence.answer
        exe=journey.build(root,pilot="full" if "--full" in sys.argv else True)
        name="LabTwinPilot-"+uuid.uuid4().hex
        desktop=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            with ThreadPoolExecutor(max_workers=1) as pool:
                pool.submit(run,server,sequence,desktop,name,exe,root).result(timeout=350)
        finally:
            server.shutdown()
            win.close_desk(desktop)
            if sequence.ready:docker(*sequence.args,"down","--timeout","8","-v",cwd=sequence.target)

if __name__=="__main__": main()
