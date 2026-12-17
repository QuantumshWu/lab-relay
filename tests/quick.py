"""Real Windows wizard, real Docker Desktop and real CLI. No live app creation.
The QA resource pack mocks the Feishu binding callback and removes all external
container networking. The only language model is a local API fixture.
"""
from pathlib import Path
import time,subprocess,json,os,sys,uuid,shutil
from concurrent.futures import ThreadPoolExecutor
import journey
import window_probe as win
from model_client import Server
from local_codex import test_profile
from windows_runtime import ROOT,DOCKER,docker,PY


def desktop_run(desktop,name,exe,home,phase,env):
    win.checked(win.set_desk(desktop))
    win.checked(win.permonitor(-4))
    journey.exercise(desktop,name,exe,home,phase,pilot=env)


def test(method):
    with test_profile() as folder,Server() as server:
        home=Path(folder)
        live=method=="live-codex"
        claude=method=="claude"
        exe=journey.build(home,pilot="live" if live else "quick-claude" if claude else "quick")
        bot="pilot-"+home.name[-12:]
        root=home/"LABRELAY_HOME"/bot
        project="labrelay-"+bot
        assert not docker("ps","-aq","--filter","label=com.docker.compose.project="+project).strip()
        assert (home/"compose.yaml").read_text(encoding="utf8").count("network_mode: none")==2
        assert "adapter.probe_bot = lambda" in (home/"bind_feishu.py").read_text(encoding="utf8")
        env=server.env(home)
        for key in ["LOCALAPPDATA","ProgramFiles","ProgramData"]:env[key]=os.environ[key]
        if live:
            for key in ("CODEX_API_KEY","OPENAI_BASE_URL","OPENAI_MODEL","ANTHROPIC_BASE_URL","ANTHROPIC_API_KEY"):
                env.pop(key,None)
            env["CODEX_HOME"]=os.environ.get("CODEX_HOME",str(Path.home()/".codex"))
            for key in ("HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","NO_PROXY"):env[key]=os.environ.get(key,"")
        if claude:
            path=Path(os.environ["LABRELAY_CLAUDE_TEST"]).resolve()
            assert path.name.lower()=="claude.exe" and path.is_file()
            env["PATH"]=str(path.parent)+os.pathsep+env["PATH"]
        settings=home/"USERPROFILE/.docker"
        settings.mkdir(exist_ok=True)
        (settings/"config.json").write_text(json.dumps({"cliPluginsExtraDirs":[str(DOCKER.parent.parent/"cli-plugins")]}))
        name="LabRelayQuick-"+uuid.uuid4().hex
        desktop=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        def compose(*args,**kw):
            return docker("compose","--project-name",project,"--env-file",".env","-f","compose.yaml",*args,cwd=root,**kw)
        try:
            if method=="resume":
                with ThreadPoolExecutor(max_workers=1) as worker:
                    worker.submit(desktop_run,desktop,name,exe,home,3,env).result(timeout=90)
                # Recreate the old template + half-created Hermes profile from
                # synthetic inputs only. Do not use a researcher's home.
                (root/"policy/old-version-sentinel").write_text("old")
                (root/"state/config.yaml").write_text("model: {default: unused}\n")
                (root/"state/keep-user-state").write_text("preserved")
                saved=(root/"published/SOUL.md").read_bytes()
                path=home/"LOCALAPPDATA/LabRelay/tasks/last.json"
                snapshot=json.loads(path.read_text(encoding="utf8"))
                snapshot.update(status="running",active=True,currentAction="setup")
                path.write_text(json.dumps(snapshot),encoding="utf8")
            with ThreadPoolExecutor(max_workers=1) as worker:
                worker.submit(desktop_run,desktop,name,exe,home,2 if method=="qr" else 1,env).result(timeout=360)
            if method=="resume":
                assert (root/"published/SOUL.md").read_bytes()==saved
                assert (root/"state/keep-user-state").read_text()=="preserved"
                assert list(root.glob("runtime-backups/*/previous/policy/old-version-sentinel"))
                print("PASS: resumed interrupted setup, upgraded stale public files, retained state and v1 knowledge")
            events=journey.entries(home/"events")
            elapsed=next(int(e.split("-")[1]) for e in reversed(events) if e.startswith("elapsed-"))
            assert elapsed<18000,elapsed
            assert server.command==0 and server.returned==0 and server.probes==0, "Unexpected planning requests"
            print(f"PASS: {method}, handoff to Feishu in {elapsed}ms, no planning model, no secondary provider choice",flush=True)
            task=(home/"LOCALAPPDATA/LabRelay/tasks/last.json").read_text(encoding="utf8")
            assert json.loads(task)["status"]=="blocked"
            assert "qa_synthetic" not in task and "ou_permitted" not in task and "feishu.cn/" not in task
            assert (root/"assistant.json").is_file() and (root/"model.ready").is_file()
            kind=json.loads((root/"assistant.json").read_text(encoding="utf8"))["kind"]
            assert kind==("claude" if claude else "codex")
            service=compose("ps","-q","hermes").strip()
            work=compose("ps","-q","work").strip()
            assert service and work
            assert docker("inspect",service,"--format","{{.HostConfig.NetworkMode}}").strip()=="none"
            assert docker("inspect",work,"--format","{{.HostConfig.NetworkMode}}").strip()=="none"
            # The GUI is closed. Invoke the exact platform adapter and model in
            # the running gateway. No helper is left in the installed image.
            shutil.copyfile(ROOT/"tests/hermes_live.py",root/"state/hermes_live.py")
            started=time.monotonic()
            output=docker("exec","-u","hermes","-e","HOME=/opt/data","-e","HERMES_MANAGED_DIR=/opt/lab/managed",
                "-e","LABRELAY_TEST_ONLY=sealed-fixture",service,PY,"-B","-u","/opt/data/hermes_live.py",timeout=540)
            print("Inference and execution seconds",round(time.monotonic()-started,2),flush=True)
            assert "PASS: 2 replies" in output
            print("\n".join(x for x in output.splitlines() if x.startswith("PASS:")))
            result=docker("exec","--user","hermes",work,"/bin/bash","-c",
                "test ! -e /workspace/SHOULD_NOT_EXIST && test ! -e /opt/data/.env && test ! -e /var/run/docker.sock && grep -q DIRECT_OK /workspace/direct.txt && cat /workspace/R81-result.txt")
            assert result.strip()=="10027"
            if not live:assert server.command==1 and server.returned==1 and server.other==0 and not server.bad_tools, (server.command,server.returned,server.other)
            else:assert server.command==0 and server.returned==0
            print(f"PASS: closed GUI -> Feishu event -> Hermes -> local {kind} -> Docker work Python -> 10027 -> correct Feishu reply target")
        finally:
            win.close_desk(desktop)
            if (root/"compose.yaml").is_file():
                assert (root/"compose.yaml").read_text(encoding="utf8").count("network_mode: none")==2
                for identifier in compose("ps","--all","-q").splitlines():
                    if identifier:
                        print("QA status",docker("inspect",identifier,"--format","{{.Name}} {{.State.Status}}").strip())
                        logs=docker("logs","--tail","70",identifier)
                        print("Markers", [s[:90] for s in logs.splitlines() if s.startswith("LABRELAY_")])
                compose("down","--timeout","4","-v")
                for _ in range(36):
                    if not (root/"model.ready").exists():break
                    time.sleep(.25)
                assert not (root/"model.ready").exists()
                time.sleep(.5)

if __name__=="__main__":
    for mode in (sys.argv[1:] or (["manual","qr","resume","claude"] if "LABRELAY_CLAUDE_TEST" in os.environ else ["manual","qr","resume"])):
        test(mode)
