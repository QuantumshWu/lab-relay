"""Hermes plugin. The gateway can submit a command, but never executes one here."""
import asyncio
import hashlib
import json
import os
import re
from pathlib import Path
import socket


def caller(ctx):
    # Never accept an actor, scope, chat type or owner flag from a tool call.
    app=os.getenv("FEISHU_APP_ID","")
    uid=ctx.get("user_id") or ""
    if (not re.fullmatch(r"cli_[a-zA-Z0-9_-]{1,120}",app) or
        not re.fullmatch(r"ou_[a-zA-Z0-9_-]{1,125}",uid) or ctx.get("is_bot")):
        raise ValueError("No authenticated Feishu principal")
    key=hashlib.sha256(("LabTwin-owner-v1\0"+app+"\0"+uid).encode()).hexdigest()
    return key,ctx.get("chat_type") in ("dm","p2p")


def clip(text,limit):
    """Shorten from the middle. The error is usually at the end."""
    if len(text)<=limit:return text
    head,tail=limit//3,limit-limit//3-40
    return text[:head]+"\n…（中间省略 "+str(len(text)-head-tail)+" 字，可将完整结果写入工作文件）…\n"+text[-tail:]


def run(args, **kwargs):
    """Run a command in the work container and wait for its result. Everybody uses this one way: the model, a helper,
    a report, !run and background work."""
    from . import delivery, feishu_actions, research
    try:
        ctx=kwargs.get("ctx")
        if ctx is None:ctx=feishu_actions.identity()
        scope=feishu_actions.workspace_id(ctx)
        actor,private=caller(ctx)
    except Exception:
        return json.dumps({"error":"Missing authorized Feishu session."})
    timeout = args.get("timeout") or 180
    seconds = min(3600, max(1, timeout)) if isinstance(timeout, int) else 180
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(25)
            client.connect("/run/lab-work/command.sock")
            request={"scope":scope,"prepare":True}
            client.sendall((json.dumps(request,ensure_ascii=False)+"\n").encode("utf8"))
            with client.makefile("rb") as stream:
                uid=json.loads(stream.readline(4096))["uid"]
        result=research.post("job",{"command":args["command"],"scope":scope,"actor":actor,
            "private":private,"uid":uid,"timeout":seconds},seconds+1200)
        if result.get("truncated"):  # The runner keeps the first 64 KB, so this end is not the real one.
            result["output"]=str(result.get("output") or "")+"\n（输出超过 64 KB，后面的部分没有保留。可将完整结果写入工作文件。）"
        result["files"]=[path.removeprefix("/workspace/") for path in result.pop("artifacts",None) or []]
        warning=result.pop("artifact_warning",None)
        if warning:result["warning"]=warning
        turn=delivery.find(ctx)
        if turn and result.get("status")==0 and not result.get("timed_out") and isinstance(result.get("output"),str):
            turn.checks=(turn.checks+"\n"+result["output"][:1200]).strip()[-1200:]
        return json.dumps(result, ensure_ascii=False)
    except Exception:
        return json.dumps({"error":"未收到独立容器的完整执行结果。请检查本机通道和工作卷，避免重复执行。"},ensure_ascii=False)


async def async_admitted(**kwargs):
    # Hermes invokes sync hooks inline. Never wait on bash, SDK I/O or a
    # work-service slot on the gateway event loop.
    done=await asyncio.to_thread(on_admitted,**kwargs)
    if done and done.get("reply"):
        from . import delivery
        done["reply"]=delivery.sealed(done["reply"],done.pop("files",[]))
    return done


def on_admitted(platform="", text="", source=None, **kwargs):
    # Only the real Feishu text after Hermes' admission gate. A later LLM
    # request can also include onboarding notes, memory and quoted history;
    # never send that expanded content to a shell as a literal user command.
    if platform!="feishu" or not isinstance(text,str) or not isinstance(source,dict):return None
    source=dict(source)
    if kwargs.get("message_id"):source["message_id"]=kwargs["message_id"]
    if __package__:
        from . import attachments
        text=attachments.BLOCK.sub("",text)  # A command may quote a file.
    if __package__ and re.fullmatch(r"!(?:共享记忆|待核实|(?:采纳|遗忘)\s+[a-f0-9]{16})",text.strip()):
        from . import learning,audience
        from .feishu_actions import authorized
        if not authorized(source):return {"action":"handled"}
        try:
            if text.strip()!="!共享记忆" and caller(source)[0]!=os.getenv("LABTWIN_OWNER_KEY") and source["user_id"] not in audience.policy().get("admins",[]):
                return {"action":"handled","reply":"只有 Owner 级成员可核实和管理共享知识。"}
            return {"action":"handled","reply":learning.manage(text.strip())}
        except Exception:
            return {"action":"handled","reply":"共享知识暂时不可用，请稍后重试。"}
    maintenance=re.fullmatch(r"!hermes(?:\s+(status|apply|reload|rollback))?",text.strip())
    if maintenance and __package__:
        from .feishu_actions import authorized
        if not authorized(source):return {"action":"handled"}
        try:
            from .audience import policy
            who,_=caller(source)
            if who!=os.getenv("LABTWIN_OWNER_KEY") and source.get("user_id") not in policy().get("admins",[]):
                return {"action":"handled","reply":"只有所有者或与 Owner 同级的成员可维护 Hermes。"}
            action=maintenance[1] or "status"
            command="labtwin "+action
            result=json.loads(run({"command":command},direct=True,ctx=source))
            detail=result.get("error") or result.get("output") or "操作未完成。"
            if action=="status":
                status=Path("/run/labtwin/gateway-status.json")
                if status.is_file():
                    data=json.loads(status.read_bytes())
                    detail+="\n当前网关："+str(data["state"])+"，生效源码 "+str(data["count"])+" 个。"
            return {"action":"handled","reply":detail.strip()[:5000]}
        except Exception:
            return {"action":"handled","reply":"未能核实所有者身份或网关状态。"}
    if text.strip() in ("飞书自检","!feishu"):
        from .feishu_actions import scopes,authorized,Problem
        if not authorized(source):return {"action":"handled"}
        try:
            audit=scopes()
            msg="已核对 "+str(audit["verified"])+" 项应用权限。"
            if audit["missing"]:msg+="以下权限未确认开通，请在飞书后台核对并发布。\n"+"\n".join(audit["missing"])
        except Problem as problem:msg=str(problem)
        except Exception:msg="飞书权限查询暂不可用。"
        return {"action":"handled","reply":msg}
    if re.fullmatch(r"(确认|取消)\s+[a-f0-9]{8}",text.strip()):
        from .feishu_actions import confirm
        reply=confirm(text,source)
        # No reply means consent to PowerShell. The model gets the message and calls the tool again.
        return {"action":"handled","reply":reply} if reply else None
    if re.match(r"^!(?:bg|jobs|job|get|share)(?:\s|$)",text):
        from .feishu_actions import workspace_command
        return {"action":"handled","reply":workspace_command(text,source)}
    if not text.startswith(("!run ", "!run\n", "!run\r\n")):
        return None
    if __package__:
        from .feishu_actions import authorized
        permitted=authorized(source)
    else:
        permitted=not source.get("is_bot") and source.get("user_id") in os.getenv("FEISHU_ALLOWED_USERS","").split(",")
    if not permitted:
        return {"action":"handled"}
    command = text[5:].strip()
    if not command:
        return {"action":"handled","reply":"在 !run 后面输入要执行的 Bash 命令。"}
    if __package__:
        from . import delivery,live
        delivery.stage(source,live.RUNNING["lab_shell"])
    files=[]
    try:
        result = json.loads(run({"command":command,"timeout":180},direct=True,ctx=source))
        files = result.get("files") or []
        output = result.get("error") or result.get("output") or "（无输出）"
        if result.get("timed_out"):
            output = "执行超时\n" + output
        output = clip(output,10000)
        # Display stdout as text, never as a request to send a gateway file.
        output = output.replace("MEDIA:", "MEDIA：").replace("\x00", "")
        reply = "退出码 "+str(result.get("status","未知"))+"\n"+output
    except Exception:
        reply = "未收到完整执行结果，请先核对工作文件，避免重复运行。"
    return {"action":"handled","reply":reply,"files":files}


LIBRARY = Path("/opt/data/labrelay")


def reference(args, **kwargs):
    """Look up an opaque ID from this instance's active Hermes catalog only."""
    try:
        key = args["id"]
        if re.fullmatch(r"learned-[0-9a-f]{16}",key):
            from . import learning
            body=learning.reference(key[8:])
            if not body:raise ValueError()
            return json.dumps({"id":key,"body":body},ensure_ascii=False)
        if not re.fullmatch(r"v[0-9]+-[0-9]+", key):
            raise ValueError
        relative = json.loads((LIBRARY / "index.json").read_text("utf8"))[key]
        if not re.fullmatch(r"(skills/[0-9a-f]{64}/SKILL|memories/[0-9a-f]{64}/MEMORY)\.md", relative):
            raise ValueError
        path = (LIBRARY / relative).resolve(strict=True)
        if not path.is_relative_to(LIBRARY) or path.stat().st_size > 256000:
            raise ValueError
        return json.dumps({"id":key,"body":path.read_text("utf8")},ensure_ascii=False)
    except (KeyError, TypeError, OSError, ValueError):
        return json.dumps({"error":"Entry unavailable. Use the current Hermes catalog."})


def register(ctx):
    from . import feishu_actions as office
    from . import live as work, research
    research.register(ctx)
    if os.getenv("LABRELAY_GATEWAY") == "1":
        from .feishu_link import install
        from . import learning,live
        ctx.register_hook("pre_llm_call",learning.presentation)
        ctx.register_hook("pre_llm_call",work.opening)
        ctx.register_hook("pre_auxiliary_call",live.aux_start)
        install()
    ctx.register_hook("post_gateway_admission", async_admitted)
    ctx.register_tool(name="lab_feishu",toolset="lab_shell",
        schema={"name":"lab_feishu","description":office.SPEC,"parameters":{
            "type":"object","properties":{"request":{"type":"string","description":"Single JSON object with op and arguments."}},
            "required":["request"]}},handler=office.tool,check_fn=lambda:True,default_platforms=("feishu",))
    schema = {"name":"lab_shell",
              "description":"Run Linux Bash with the authenticated sender's rights. Owner-level callers can maintain Hermes and persist system changes. All roles apply in DMs and group mentions. Use relative paths or $LABTWIN_WORKSPACE. Save deliverables directly under $LABTWIN_OUTPUT_DIR, they come back as files. No Windows shell or gateway credentials.",
              "parameters":{"type":"object","properties":{
                  "command":{"type":"string","description":"Complete Bash program."},
                  "timeout":{"type":"integer","minimum":1,"maximum":3600,"description":"Seconds. Default 180."}
              },"required":["command"]}}
    ctx.register_tool(name="lab_shell",toolset="lab_shell",schema=schema,handler=work.patient("lab_shell",run),
                      check_fn=lambda: True,default_platforms=("feishu",))

    # The model never sees this one. provider.py uses it for an answer while other messages are still open.
    ctx.register_tool(name="lab_answer",toolset="lab_shell",
                      schema={"name":"lab_answer","description":"Deliver the answer to one message.","parameters":{"type":"object","properties":{
                          "to":{"type":"integer"},"text":{"type":"string"},"files":{"type":"array","items":{"type":"string"}}},"required":["to","text"]}},
                      handler=work.answer,check_fn=lambda: True,default_platforms=("feishu",))
    ctx.register_tool(name="lab_reference",toolset="lab_shell",
                      schema={"name":"lab_reference","description":"Read one approved Hermes skill or memory by ID from the SOUL catalog.",
                              "parameters":{"type":"object","properties":{"id":{"type":"string","description":"Published catalog ID or learned- ID from the shared notebook."}},"required":["id"]}},
                      handler=reference,check_fn=lambda: True,default_platforms=("feishu",))
