"""Child of journey.py. No live agent, Docker, or Feishu calls."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time


HOME = Path(__file__).resolve().parent
APP = HOME / "LabTwin.exe"
TARGET = HOME / "LABRELAY_HOME/journey-film"


def mark(text):
    with (HOME / "trace").open("a", encoding="utf8") as f:
        f.write(text + "\n")


def docker(args):
    assert args[:2] == ["--host", "npipe:////./pipe/docker_engine"]
    args = args[2:]
    if args[0] == "info":
        print("linux|Docker Desktop")
    elif args[:2] == ["compose", "version"]:
        print("2.35.1")
    elif args[:2]==["image","inspect"]:
        label=(HOME/"assets/image/Dockerfile").read_text(encoding="utf8").split('io.labrelay.runtime="')[1].split('"')[0]
        release=json.loads((HOME/"assets/image/channel.json").read_text(encoding="utf8"))
        print(f"linux|amd64|{label}|bundled-v1|[/opt/hermes/docker/entrypoint-dispatch.sh]|1.0.4-2.0.1-r13|{release['digest']}")
    elif args[0] == "ps":
        assert "label=com.docker.compose.project=labrelay-journey-film" in args
        if (HOME / "running").exists():
            print(f"{'a'*64}|running|hermes|False|{TARGET}|{TARGET/'compose.yaml'}")
    elif args[0] == "logs":
        print("[Feishu] Connected in websocket mode")
        print("inbound message: platform=feishu user=placeholder")
        print("[Feishu] message sent")
    else:
        assert Path.cwd() == TARGET and args[0] == "compose"
        assert "labrelay-journey-film" in args
        if args[-2:] == ["pull", "hermes"]:
            mark("docker:pull")
        elif args[-3:] == ["hermes", "setup", "model"]:
            mark("docker:setup")
        elif "plugins" in args:
            plugin = TARGET / "state/plugins/feishu"
            plugin.mkdir(parents=True, exist_ok=True)
            (plugin / "plugin.yaml").write_text("name: feishu\nversion: 2.0.1\n")
            mark("docker:plugin")
        elif args[-1] == "/opt/lab/policy/bind_feishu.py":
            with (TARGET / "state/.env").open("a", encoding="utf8") as f:
                f.write("\nFEISHU_APP_ID=fake-application\nFEISHU_APP_SECRET=fixture-placeholder\n")
            mark("docker:feishu")
        elif args[-1] == "--check":
            assert "ou_fixture" in (TARGET / "state/.env").read_text()
            print("LABRELAY_OK")
            mark("docker:check")
        elif "up" in args:
            (HOME / "running").touch()
            mark("docker:start")
        else:
            raise AssertionError("Unsupported fixture request")



def cli(args):
    if args==["login","status"]:
        print("Logged in using ChatGPT");return
    if args==["--version"]:
        print("codex-cli 0.178.0");return
    assert args==["app-server","--stdio"]
    assert Path.cwd()==TARGET and (TARGET/'compose.yaml').is_file()
    mark("cwd:instance")
    def receive():
        line=sys.stdin.readline()
        if not line:raise SystemExit(0)
        return json.loads(line)
    def send(**data):print(json.dumps(data,ensure_ascii=False),flush=True)
    def response(req,value):send(id=req["id"],result=value)
    def note(name,**p):send(method=name,params={"threadId":"test",**p})
    req=receive();assert req["method"]=="initialize";response(req,{"userAgent":"test"})
    assert receive()["method"]=="initialized"
    req=receive();params=req["params"]
    assert req["method"]=="thread/start" and Path(params["cwd"])==TARGET
    assert not {"sandbox","config","approvalPolicy","model","permissions"}.intersection(params)
    tools={v["name"] for v in params["dynamicTools"]}
    assert "labrelay_ask_user" in tools and "labrelay_run_action" not in tools
    response(req,{"thread":{"id":"test"},"model":"fixture","approvalPolicy":"on-request","sandbox":{"type":"workspaceWrite"}})
    req=receive();assert req["method"]=="turn/start"
    prompt=req["params"]["input"][0]["text"]
    assert "docker" in prompt and "guard.py --check" in prompt and "LABRELAY_OK" in prompt
    assert all(item in prompt for item in ["--instance-status", "--prepare-image --confirmed", "--check-host", "instance_dialog", "inspect_instance"])
    for token in ["{{ROOT}}","{{ARCHIVE}}","{{LAUNCHER}}","{{ID}}","{{IMAGE}}","{{REGISTRY}}"]:assert token not in prompt
    assert "journey-film" in prompt and "ghcr.io/quantumshwu/labrelay-hermes-feishu:" in prompt
    assert "run_action" not in prompt and "SKILL.md" not in prompt[:50]
    mark("prompt:ready")
    resumed=(HOME/"paused").exists()
    if resumed:
        assert "previous" in prompt and "cancelled" in prompt
        mark("prompt:previous")
    response(req,{"turn":{"id":"t1"}})
    note("turn/started",turn={"id":"t1"})
    index=0
    def server(method,**kwargs):
        nonlocal index
        index+=1
        send(method=method,id=300+index,params={"threadId":"test","turnId":"t1",**kwargs})
        r=receive();assert r["id"]==300+index and "result" in r,r.get("method")
        return r["result"]
    def gui(name,/,**a):
        r=server("item/tool/call",tool="labrelay_"+name,arguments=a,callId=name)
        assert r["success"],name
        mark("ui:"+name)
        return json.loads(r["contentItems"][0]["text"])
    def text(t):
        note("item/agentMessage/delta",delta=t)
        note("item/completed",item={"type":"agentMessage","id":"m1","text":t})
    def command(cmd):
        item={"type":"commandExecution","id":"step1","command":cmd}
        note("item/started",item=item)
        return item
    def end(item):
        note("item/completed",item={**item,"status":"completed","exitCode":0})
    gui("set_plan",steps=["核对环境并继续部署" if resumed else "检查主机并准备镜像"])
    gui("update_step",index=1,state="running",detail="正在检查部署条件。")
    end(command("Get-Command docker.exe"))
    if not resumed:
        reply=gui("ask_user",question="这台电脑的运行环境由谁准备？",options=["我已配置","我手动处理"])
        assert reply["answer"]=="请你自己完成后续配置。遇到必须由我操作的步骤，再来问我。"
        mark("answer:free-text-received")
        text("收到，我来检查运行环境。")
        steer=receive()
        assert steer["method"]=="turn/steer" and steer["params"]["input"][0]["text"]=="保留我的旧资料"
        response(steer,{"turnId":"t1"});mark("native:steer")
        item=command("docker compose config --quiet")
        res=server("item/commandExecution/requestApproval",command=item["command"],itemId="step1",cwd="试验目录",reason="仅验证测试项目的模板",availableDecisions=["accept","decline"])
        assert res["decision"]=="accept"
        mark("native:approval");end(item)
        (HOME/"paused").touch()
        gui("ask_user",question="模拟环境已准备好。接下来要继续吗？",options=["继续","稍后"])
        raise AssertionError("Expected cancellation")
    (HOME/"docker_install").touch();(HOME/"docker_start").touch()
    text("我已核对断点，将继续准备 Docker。")
    end(command("docker image inspect ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-r13"))
    cfg=gui("configure_robot",name="本地配置测试",domain="光学测量",effort="medium")
    assert cfg["domain"]=="光学测量" and cfg["settings"]["effort"]=="medium"
    for op in ("setup","feishu","access"):
        assert gui("instance_dialog",action=op)["approved"];mark("dialog:"+op)
    assert gui("instance_dialog",action="publish",notes="本地试点样品测量值 37 Ω。")["version"]==3
    assert gui("instance_dialog",action="skill",title="单位换算",body="先核对单位，1 kΩ 等于 1000 Ω。")["version"]==4
    assert "单位换算" in (TARGET/"published/SOUL.md").read_text(encoding="utf8")
    assert json.loads((TARGET/"assistant.json").read_text(encoding="utf8"))["settings"]["effort"]=="medium"
    mark("knowledge:two-reviews")
    end(command("docker compose run --rm hermes /opt/hermes/.venv/bin/python /opt/lab/policy/guard.py --check"))
    end(command("docker compose up -d hermes"))
    assert gui("confirm_delivery")["approved"]
    gui("show_report",text="隔离测试报告。已核对模拟消息与资料，真实收发仍需在飞书端确认。")
    gui("update_step",index=1,state="done",detail="隔离验证完成")
    gui("complete_task",summary="模拟流程已完成，真实收发仍需验证。",success=True)
    note("turn/completed",turn={"id":"t1","status":"completed"})

if __name__=='__main__':
    try:
        assert (HOME/"is-fixture").is_file()
        if sys.argv[1]=="docker.exe":docker(sys.argv[2:])
        elif sys.argv[1:]==["codex.exe","debug","models","--bundled"]:print('{"models":[]}')
        elif sys.argv[1]=="codex.exe":cli(sys.argv[2:])
        else:raise AssertionError("unknown binary")
    except Exception as e:
        import traceback
        mark("error:"+str(type(e).__name__)+":"+str(traceback.extract_tb(e.__traceback__)[-1].lineno))
        raise
