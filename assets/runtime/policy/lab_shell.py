"""Hermes plugin. The gateway can submit a command, but never executes one here."""
import json
import os
import socket


def run(args, **kwargs):
    timeout = args.get("timeout") or 180
    seconds = min(3600, max(1, timeout)) if isinstance(timeout, int) else 180
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(seconds+25)
            client.connect("/run/lab-work/command.sock")
            request = {"command":args["command"], "timeout":seconds}
            client.sendall((json.dumps(request,ensure_ascii=False)+"\n").encode("utf8"))
            with client.makefile("rb") as stream:
                result = json.loads(stream.readline(600000))
            return json.dumps(result, ensure_ascii=False)
    except Exception:
        return json.dumps({"error":"LabRelay work container unavailable. Check its service."})


def on_admitted(platform="", text="", source=None, **kwargs):
    # Only the real Feishu text after Hermes' admission gate. A later LLM
    # request can also include onboarding notes, memory and quoted history;
    # never send that expanded content to a shell as a literal user command.
    if platform != "feishu" or not isinstance(text, str) or not text.startswith(("!run ", "!run\n", "!run\r\n")):
        return None
    allowed = {s.strip() for s in os.getenv("FEISHU_ALLOWED_USERS","").split(",") if s.strip().startswith("ou_")}
    if not isinstance(source,dict) or source.get("user_id") not in allowed or source.get("is_bot"):
        return {"action":"handled"}
    command = text[5:].strip()
    if not command:
        return {"action":"handled","reply":"在 !run 后面输入要执行的 Bash 命令。"}
    try:
        result = json.loads(run({"command":command,"timeout":180}))
        output = result.get("error") or result.get("output") or "（无输出）"
        if result.get("timed_out"):
            output = "执行超时\n" + output
        if len(output)>10000 or result.get("truncated"):
            output = output[:10000]+"\n（输出过长，已截断。可将完整结果写入工作文件。）"
        # Display stdout as text, never as a request to send a gateway file.
        output = output.replace("MEDIA:", "MEDIA：").replace("\x00", "")
        reply = "退出码 "+str(result.get("status","未知"))+"\n"+output
    except Exception:
        reply = "未收到完整执行结果，请先核对工作文件，避免重复运行。"
    return {"action":"handled","reply":reply}


def register(ctx):
    if os.getenv("LABRELAY_GATEWAY") == "1":
        from .feishu_link import install
        install()
    ctx.register_hook("post_gateway_admission", on_admitted)
    schema = {"name":"lab_shell",
              "description":"Execute a complete Bash program inside this robot's Linux work container. Working directory /workspace persists. Supports Python, scripts, arbitrary installed commands and files. Return stdout, stderr and exit status. The Linux work container has no Windows host or gateway credentials.",
              "parameters":{"type":"object","properties":{
                  "command":{"type":"string","description":"Complete Bash program."},
                  "timeout":{"type":"integer","minimum":1,"maximum":3600,"description":"Seconds. Default 180."}
              },"required":["command"]}}
    ctx.register_tool(name="lab_shell",toolset="lab_shell",schema=schema,handler=run,
                      check_fn=lambda: True,default_platforms=("feishu",))
