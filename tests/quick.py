"""Real Windows wizard, real Docker Desktop and real CLI. No live app creation.
The QA resource pack mocks the Feishu binding callback and removes all external
container networking. The only language model is a local API fixture.
"""
from pathlib import Path
import urllib.parse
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


def test(method,review=None):
    with test_profile() as folder,Server() as server:
        home=Path(folder)
        live=method=="live-codex"
        claude=method=="claude"
        exe=journey.build(home,pilot="live" if live else "quick-claude" if claude else "quick",review_size=len(review.topics) if review else 0,team=method=="qr")
        bot="pilot-"+home.name[-12:]
        if review:review.seed(home,bot)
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
        skill=home/"USERPROFILE/.agents/skills/demo"
        skill.mkdir(parents=True,exist_ok=True)
        (skill/"SKILL.md").write_text("---\nname: R81 procedure\ndescription: R81 procedure card\n---\nAPPROVED_SKILL_QA\ntest-person@invalid.test")
        memory=home/"CLAUDE_CONFIG_DIR/projects/demo/memory"
        memory.mkdir(parents=True,exist_ok=True)
        (memory/"profile.md").write_text("# R81 reference\nRead the card for details.\n\n## Record\nCheck the units.\nConfirm the specimen.\nHERMES_VERIFIED_VALUE")
        (memory/"private.md").write_text("# Private test\nDO_NOT_IMPORT_ME")
        settings=home/"USERPROFILE/.docker"
        settings.mkdir(exist_ok=True)
        (settings/"config.json").write_text(json.dumps({"cliPluginsExtraDirs":[str(DOCKER.parent.parent/"cli-plugins")]}))
        name="LabTwinQuick-"+uuid.uuid4().hex
        desktop=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        def compose(*args,**kw):
            return docker("compose","--project-name",project,"--env-file",".env","-f","compose.yaml",*args,cwd=root,**kw)
        try:
            if method in ("resume","upgrade"):
                with ThreadPoolExecutor(max_workers=1) as worker:
                    worker.submit(desktop_run,desktop,name,exe,home,3,env).result(timeout=90)
                # Resume an interrupted deployment created by this exact build.
                (root/"state/keep-user-state").write_text("preserved")
                saved=(root/"published/SOUL.md").read_bytes()
                if method=="upgrade":
                    (root/"policy/worker.py").write_text("# Synthetic prior template\n",encoding="utf8")
                path=home/"LOCALAPPDATA/LabTwin/dialog/last.json"
                snapshot=json.loads(path.read_text(encoding="utf8"))
                snapshot.update(status="running",active=True,currentAction="setup")
                path.write_text(json.dumps(snapshot),encoding="utf8")
            with ThreadPoolExecutor(max_workers=1) as worker:
                worker.submit(desktop_run,desktop,name,exe,home,2 if method=="qr" else 1,env).result(timeout=360)
            if method in ("resume","upgrade"):
                assert (root/"published/SOUL.md").read_bytes()==saved
                assert (root/"state/keep-user-state").read_text()=="preserved"
                if method=="upgrade":
                    assert list((root/"runtime-backups").rglob("worker.py"))
                    assert (root/"policy/worker.py").read_bytes()==(ROOT/"assets/runtime/policy/worker.py").read_bytes()
                    print("PASS: selected runtime template replaced, preserved SOUL, workspace and state")
                else:assert not (root/"runtime-backups").exists()
                print("PASS: resumed interrupted setup, same-version state and knowledge retained without migration")
            pending=urllib.parse.parse_qs(urllib.parse.urlsplit((home/"scope-request").read_text()).query)
            all_scopes=json.loads((ROOT/"assets/runtime/policy/feishu-scopes.json").read_text())["scopes"]["tenant"]
            assert pending["scopes"]==[",".join(sorted(all_scopes)[28:])] and "docx:document:create" in pending["scopes"][0]
            assert (root/"state/qa-applied").is_file()
            print("PASS: batch application covers all missing scopes then waits for 78/78")
            events=journey.entries(home/"events")
            if method=="qr":
                assert events.index("quickbinding")<events.index("quickqr")<events.index("audience")
                print("PASS: invitation before registration, distinct QR screens, callback advanced automatically")
            assert events.index("audience") < events.index("quickdelivery"),events
            grants=json.loads((root/"access/members.json").read_text(encoding="utf8"))
            assert grants["tenant"]==("tenant_fixture" if method=="qr" else "") and grants["sandbox"] is True,grants
            assert grants["groups"]==([] if method=="qr" else ["oc_qa_test"]) and grants["issuer"]==(root/".labtwin-owner").read_text(),grants
            assert all(grants[k]==[] for k in ("users","admins","operators","blocked")),grants
            assert "FEISHU_ALLOWED_USERS=ou_permitted_fixture" in (root/"state/.env").read_text(encoding="utf8")
            print("PASS: fixed primary, isolation on, default organization or explicit custom scope")
            elapsed=next(int(e.split("-")[1]) for e in reversed(events) if e.startswith("elapsed-"))
            assert elapsed<18000,elapsed
            assert server.command==0 and server.returned==0 and server.probes==0, "Unexpected planning requests"
            print(f"PASS: {method}, handoff to Feishu in {elapsed}ms, no planning model, no secondary provider choice",flush=True)
            task=(home/"LOCALAPPDATA/LabTwin/dialog/last.json").read_text(encoding="utf8")
            assert json.loads(task)["status"]=="blocked"
            assert "qa_synthetic" not in task and "ou_permitted" not in task and "feishu.cn/" not in task
            catalog=json.loads((root/"state/labrelay/index.json").read_text())
            if review:
                assert len(review.topics)<=len(catalog)<=2*len(review.topics)
            else:
                assert len(catalog)==2 and "DO_NOT_IMPORT_ME" not in (root/"history/v00000001.json").read_text(encoding="utf8")
                server.revision="v2" if method=="qr" else "v1"
                if method=="qr":
                    assert json.loads((root/"history/v00000002.json").read_text(encoding="utf8"))["name"]=="Local QA bot"
                    print("PASS: automatic Feishu name, no local name prompt",flush=True)
                assert "APPROVED_SKILL_QA" in (root/"state/labrelay"/catalog[server.revision+"-2"]).read_text()
                assert "HERMES_VERIFIED_VALUE" in (root/"state/labrelay"/catalog[server.revision+"-1"]).read_text()
                assert "HERMES_VERIFIED_VALUE" not in task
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
            if review:
                review.run(root,service)
                return
            if method=="qr":
                # The GUI has already closed. Use the same model host and
                # content-addressed image the installed robot would use.
                shutil.copyfile(ROOT/"assets/tex/short.tex",root/"state/demo.tex")
                shutil.copyfile(ROOT/"tests/live_report.py",root/"state/report_qa.py")
                report=docker("exec","-u","hermes","-e","HOME=/opt/data","-e","HERMES_MANAGED_DIR=/opt/lab/managed",
                    "-e","LABRELAY_TEST_ONLY=sealed-fixture",service,PY,"-B","-u","/opt/data/report_qa.py",timeout=230)
                assert "PASS: Hermes registered tool" in report,report
                print(next(line for line in report.splitlines() if line.startswith("PASS: Hermes registered tool")),flush=True)
            started=time.monotonic()
            visual=method in ("manual","claude","live-codex")
            output=docker("exec","-u","hermes","-e","LABTWIN_PLOT_QA="+("live" if live else "yes" if visual else "no"),"-e","HOME=/opt/data","-e","HERMES_MANAGED_DIR=/opt/lab/managed",
                "-e","LABRELAY_TEST_ONLY=sealed-fixture",service,PY,"-B","-u","/opt/data/hermes_live.py",timeout=540)
            print("Inference and execution seconds",round(time.monotonic()-started,2),flush=True)
            assert "PASS: every message has one answer" in output
            if visual:
                assert (live or server.visual_ok) and "PASS: Rabi plot" in output
                shutil.copyfile(root/"state/plot-qa.png",ROOT/("build/rabi-"+method+".png"))
                if live:shutil.copyfile(root/"state/plot-qa.csv",ROOT/"build/rabi-live-codex.csv")
            print("\n".join(x for x in output.splitlines() if x.startswith("PASS:")))
            result=docker("exec","--user","root",work,"/bin/bash","-c",
                "test -z $(find /workspace -name SHOULD_NOT_EXIST -print -quit) && test ! -e /opt/data/.env && test ! -e /var/run/docker.sock && grep -q DIRECT_OK /workspace/.labtwin-spaces/*/work/direct.txt && cat /workspace/.labtwin-spaces/*/work/R81-result.txt")
            assert result.strip()=="10027"
            if not live:assert server.office==1 and server.identity and server.references==2 and server.command==1 and server.returned==1 and server.other==0 and not server.bad_tools, (server.command,server.returned,server.other)
            else:assert server.command==0 and server.returned==0
            if not live:print("PASS: both approved Hermes entries retrieved on demand, unselected item excluded, Feishu identity resolved")
            print(f"PASS: closed GUI -> Feishu event -> Hermes -> local {kind} -> Docker work Python -> 10027 -> correct Feishu reply target")
            if method=="qr":
                grants["users"]=["ou_guest_test"]
                grants["groups"]=["oc_group_test"]
                (root/"access/members.json").write_text(json.dumps(grants),encoding="utf8")
                shutil.copyfile(ROOT/"tests/owner_flow.py",root/"state/owner_flow.py")
                verdict=docker("exec","-u","hermes","-e","HOME=/opt/data","-e","HERMES_MANAGED_DIR=/opt/lab/managed",
                    "-e","LABRELAY_TEST_ONLY=sealed-fixture",service,PY,"-B","-u","/opt/data/owner_flow.py",timeout=440)
                print("\n".join(x for x in verdict.splitlines() if x.startswith("PASS:")),flush=True)
                assert "actual gateway process" in verdict and "retained the owner's working revision" in verdict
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
