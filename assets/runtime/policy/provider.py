"""A per-container, loopback-only Hermes model endpoint.

The sole upstream transport is the Windows owner's 'docker exec -i' pipe.
It carries text messages and a two-field model response, never host commands,
paths, executable names, account tokens or SDK authentication headers.
"""
from __future__ import annotations

import json
import sys
import time
import uuid
import threading
import queue
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODEL = "labrelay-local"
LIMIT = 2_000_000


def send_frame(value):
    line = json.dumps(value, ensure_ascii=False, separators=(",", ":"))
    if len(line.encode()) > LIMIT:
        raise ValueError("frame size")
    sys.stdout.buffer.write(line.encode() + b"\n")
    sys.stdout.buffer.flush()


answers = queue.Queue(maxsize=1)
model_lock = threading.Lock()


def read_owner(http):
    try:
        while True:
            line = sys.stdin.buffer.readline(LIMIT + 1)
            if not line or len(line) > LIMIT or not line.endswith(b"\n"):
                return
            answers.put(json.loads(line), timeout=2)
    finally:
        http.shutdown()


def exchange(payload):
    # Serialize the single owner-model stream. Independent !run requests
    # can still complete while a natural-language turn is waiting for a model.
    with model_lock:
        send_frame(payload)
        return answers.get()


def flatten(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(str(x.get("text", "")) for x in content if isinstance(x, dict) and x.get("type") in ("text","input_text","output_text"))
    return ""


def convert(body):
    # Do not forward optional SDK fields, raw headers, identities or paths.
    messages = []
    for item in body.get("messages", []):
        role = item.get("role")
        if role not in ("system","developer","user","assistant","tool"):
            continue
        content = flatten(item.get("content"))
        for tool in item.get("tool_calls") or []:
            function = tool.get("function") or {}
            if function.get("name") == "lab_shell":
                content += "\nlab_shell " + function.get("arguments", "")
        if content:
            messages.append({"role":role,"content":content})
    if not messages:
        raise ValueError("empty prompt")
    allow = body.get("tool_choice") != "none" and any(
        (t.get("function") or {}).get("name") == "lab_shell" for t in body.get("tools") or [])
    return {"type":"completion","messages":messages,"shell":allow}


def completion(body):
    request = convert(body)
    latest = request["messages"][-1]
    if latest["role"]=="user" and latest["content"].startswith(("!run ","!run\n","!run\r\n")):
        # A timed-out plugin must never be replayed as an LLM-generated tool call.
        return {"role":"assistant","content":"未能确认本次执行结果。请核对工作文件，避免重复执行。"}, "stop"
    reply = exchange(request)
    if not isinstance(reply.get("value"),str) or not reply["value"].strip():
        raise ValueError("no model output")
    if reply.get("action") == "shell" and request["shell"]:
        command = json.dumps({"command":reply["value"]}, ensure_ascii=False)
        call = {"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":"lab_shell","arguments":command}}
        return {"role":"assistant","content":None,"tool_calls":[call]}, "tool_calls"
    if reply.get("action") != "answer":
        raise ValueError("invalid model turn")
    return {"role":"assistant","content":reply["value"].replace("MEDIA:", "MEDIA：")}, "stop"


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def result(self, data, code=200, mime="application/json"):
        if not isinstance(data,bytes):
            data=json.dumps(data, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type",mime)
        self.send_header("Content-Length",str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path=="/v1/models":
            return self.result({"object":"list","data":[{"id":MODEL,"object":"model","owned_by":"labrelay"}]})
        self.result({},404)

    def do_POST(self):
        if self.path!="/v1/chat/completions":
            return self.result({},404)
        try:
            n=int(self.headers.get("Content-Length","0"))
            if n<1 or n>LIMIT:
                return self.result({"error":{"message":"Request too large."}},413)
            body=json.loads(self.rfile.read(n))
            msg, finish=completion(body)
            stream=bool(body.get("stream"))
            fields={"id":"chatcmpl-"+uuid.uuid4().hex, "created":int(time.time()), "model":MODEL,
                    "object":"chat.completion.chunk" if stream else "chat.completion"}
            if stream:
                if finish=="tool_calls":
                    msg["tool_calls"][0]["index"]=0
                def part(delta,reason=None):
                    packet={**fields,"choices":[{"index":0,"delta":delta,"finish_reason":reason}]}
                    return "data: "+json.dumps(packet,ensure_ascii=False)+"\n\n"
                data=part(msg)+part({},finish)+"data: [DONE]\n\n"
                return self.result(data.encode(),mime="text/event-stream")
            self.result({**fields,"choices":[{"index":0,"message":msg,"finish_reason":finish}]})
        except Exception:
            self.result({"error":{"message":"LabRelay local model is unavailable. Check the selected CLI."}},502)


class Server(ThreadingHTTPServer):
    def handle_error(self, *args):
        pass


if __name__ == "__main__":
    with Server(("127.0.0.1",18761),Handler) as http:
        send_frame({"type":"ready","version":1})
        threading.Thread(target=read_owner,args=(http,),daemon=True).start()
        http.serve_forever(poll_interval=0.35)
