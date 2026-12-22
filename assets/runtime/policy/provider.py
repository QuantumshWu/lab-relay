"""A per-container, loopback-only Hermes model endpoint.

The sole upstream transport is the Windows owner's 'docker exec -i' pipe.
Frames carry a request ID and a model turn, report or container task.
The client cannot supply executable names, host options or request IDs.
"""
from __future__ import annotations

import json
import sys
import time
import uuid
import threading
import queue
import re
import selectors
import socket
from collections import deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODEL = "labrelay-local"
LIMIT = 2_000_000
FRAME = 40_000_000  # With pictures. The text part keeps the limit above.
MAX_SOURCE = 150_000
MAX_PDF = 4_000_000
MAX_REPLY = MAX_PDF + 4096


def send_frame(value):
    line = json.dumps(value, ensure_ascii=False, separators=(",", ":"))
    if len(line.encode()) + 1 > FRAME:
        raise ValueError("frame size")
    data = memoryview(line.encode() + b"\n")
    while data:
        n = sys.stdout.buffer.write(data)
        if not n:
            raise ConnectionError("owner disconnected")
        data = data[n:]
    sys.stdout.buffer.flush()


class Busy(Exception):
    pass


# One random route per admitted Feishu turn. These keys never enter an LLM
# prompt or a chat history.
ACTIVE=threading.local()
ROUTES={}
ROUTE_LOCK=threading.RLock()


class Live:
    """What the gateway may know about the model's work on one turn."""
    def __init__(self,helper=True):
        self.at=time.monotonic()
        self.stopped=False
        self.step={}  # The part that is written so far. Empty while the model thinks.
        self.say=""
        self.said=0  # Finished steps that said something.
        self.request=None
        self.helper=Live(False) if helper else None  # It can work while the model itself thinks.

    def view(self):return {"step":self.step,"say":self.say,"said":self.said}


def flow(token,op="status"):
    if not isinstance(token,str) or not re.fullmatch("[a-f0-9]{32}",token):raise ValueError("invalid route")
    with ROUTE_LOCK:
        if op=="close":
            ROUTES.pop(token,None)
            return {}
        if len(ROUTES)>256:
            for k,v in list(ROUTES.items()):
                if time.monotonic()-v.at>7200:ROUTES.pop(k,None)
        if token not in ROUTES and len(ROUTES)>=512:raise Busy()
        r=ROUTES.setdefault(token,Live())
        if op=="stop":
            for one in (r,r.helper):
                one.stopped=True
                one.step={}
                if one.request:
                    owner,key=one.request
                    owner.interrupt(key)
        return {**r.view(),"helper":r.helper.view(),"stopped":r.stopped}


STOPPED={"role":"assistant","content":"已停止接收后续操作。"},"stop"


def routed_completion(body,token):
    if not token:return completion(body)
    flow(token)
    coder=bool(body.get("labtwin_coder"))
    r=ROUTES[token].helper if coder else ROUTES[token]
    r.step={}
    deadline=body.get("labtwin_deadline") if coder else None
    if deadline is not None:
        if type(deadline) not in (int,float) or not 0<deadline-time.monotonic()<=1101:
            raise CodingError("委派已到时。请先核对已有结果。")
    if r.stopped:return STOPPED
    ACTIVE.deadline=deadline
    ACTIVE.current=r
    try:result=completion(body)
    except Exception:
        if r.stopped:return STOPPED
        raise
    finally:
        ACTIVE.current=None
        ACTIVE.deadline=None
    if r.stopped:return STOPPED
    with ROUTE_LOCK:
        if coder or result[1]!="stop":  # The text of an answer stays until it is delivered.
            r.step={}
            if result[1]!="stop" and result[0].get("content"):r.say,r.said=result[0]["content"],r.said+1
    return result


def gone(sock):
    """Whether the caller has hung up, for example because new words arrived and Hermes asks again."""
    if sock is None:return False
    try:
        with selectors.DefaultSelector() as s:
            s.register(sock,selectors.EVENT_READ)
            return bool(s.select(0)) and sock.recv(1,socket.MSG_PEEK)==b""
    except (OSError,ValueError):return True


class Bridge:
    """Bound waiting callers separately from active work. Serialize writes,
    never the model calls. A late, duplicate or unknown reply has no recipient.
    """
    def __init__(self, width, queue_timeout=60, reply_timeout=790, compile_timeout=180):
        if type(width) is not int or not 1 <= width <= 16:
            raise ValueError("invalid parallelism")
        self.width = width
        self.queue_timeout = queue_timeout
        self.reply_timeout = reply_timeout
        self.compile_timeout = compile_timeout
        self.changed = threading.Condition()
        self.waiting = deque()
        self.compile_waiting = deque()
        self.job_waiting = deque()
        self.pending = {}
        self.preview = {}
        self.outgoing = queue.Queue(maxsize=width+5)
        self.closed = False

    def exchange(self, payload):
        key = uuid.uuid4().hex
        answer = queue.Queue(maxsize=1)
        frame = {**payload, "request_id": key}
        lane = payload["type"]
        active=getattr(ACTIVE,"current",None) if lane=="completion" else None
        budget=getattr(ACTIVE,"deadline",None) if active else None
        def bounded(seconds):
            return seconds if budget is None else max(0,min(seconds,budget-time.monotonic()))
        if active and not payload.get("coder") and not payload.get("learn"):frame["live"]=True
        if lane=="job":
            waiting,width,timeout=self.job_waiting,4,payload["timeout"]+245
        elif lane=="compile":
            waiting,width,timeout=self.compile_waiting,1,self.compile_timeout
        else:
            waiting,width,timeout=self.waiting,self.width,self.reply_timeout
        def ready():
            # PDF compilation runs in a separate short-lived container. It must
            # never take a model slot or block the head of the model queue.
            return self.closed or (waiting[0] == key and
                                   sum(r == lane for r,_ in self.pending.values()) < width)
        if len(json.dumps(frame, ensure_ascii=False, separators=(",", ":")).encode())+1 > FRAME:
            raise ValueError("frame size")
        with self.changed:
            if len(waiting) >= width * 8:
                raise Busy()
            waiting.append(key)
            try:
                admitted = self.changed.wait_for(ready, timeout=bounded(self.queue_timeout))
                if budget is not None and time.monotonic()>=budget:raise TimeoutError("delegate expired")
                if self.closed:
                    raise ConnectionError("owner disconnected")
                if not admitted:
                    raise Busy()
                try:
                    self.outgoing.put_nowait(frame)
                except queue.Full:
                    raise Busy() from None
                self.pending[key] = (lane,answer)
                if active:self.preview[key]=active
            finally:
                waiting.remove(key)
                self.changed.notify_all()
        try:
            if active:
                with ROUTE_LOCK:
                    active.request=(self,key)
                    if active.stopped:self.interrupt(key)
            until=time.monotonic()+bounded(timeout)
            while True:
                try:
                    response = answer.get(timeout=max(0,min(.5,until-time.monotonic())))
                    break
                except queue.Empty:
                    left=active and gone(getattr(ACTIVE,"caller",None))
                    if not left and time.monotonic()<until:continue
                    # Nobody waits for this any more. Do not let it use up the quota and a place in the queue.
                    if active:self.interrupt(key)
                    if left:raise ConnectionError("the caller has left") from None
                    raise TimeoutError("owner response timed out") from None
            if response is None:
                raise ConnectionError("owner disconnected")
            if type(response.get("side")) is int:self.side=response["side"]
            return response
        finally:
            if active:
                with ROUTE_LOCK:
                    if active.request==(self,key):active.request=None
            with self.changed:
                self.pending.pop(key, None)
                self.preview.pop(key,None)
                self.changed.notify_all()

    def interrupt(self,key):
        # Only model requests can be cancelled this way. A hardware operation,
        # already running shell command or compiler is never force-killed.
        with self.changed:
            if key not in self.preview:return
            try:self.outgoing.put_nowait({"type":"cancel","request_id":key})
            except queue.Full:pass

    def accept(self, frame):
        key = frame.pop("request_id")
        if not isinstance(key, str) or not re.fullmatch("[0-9a-f]{32}", key):
            raise ValueError("bad response id")
        if frame.get("event")=="preview":
            with self.changed:active=self.preview.get(key)
            if active:
                with ROUTE_LOCK:
                    if active.request==(self,key) and not active.stopped:
                        active.step={k:frame[k] for k in ("action","say","files","lines","text") if k in frame}
                        if frame.get("say"):active.say=str(frame["say"])
            return
        with self.changed:
            target = self.pending.pop(key, None)
            if target is not None:
                _,answer = target
                answer.put_nowait(frame)
                self.changed.notify_all()

    def close(self):
        with self.changed:
            if self.closed:
                return
            self.closed = True
            for _,answer in self.pending.values():
                answer.put_nowait(None)
            self.pending.clear()
            self.changed.notify_all()

    def write_owner(self, http):
        try:
            while not self.closed:
                try:
                    frame = self.outgoing.get(timeout=1)
                except queue.Empty:
                    continue
                with self.changed:
                    if frame["request_id"] not in self.pending:
                        continue
                send_frame(frame)
        finally:
            self.close()
            http.shutdown()

    def read_owner(self, http):
        try:
            while not self.closed:
                line = sys.stdin.buffer.readline(MAX_REPLY+1)
                if not line or len(line)>MAX_REPLY or not line.endswith(b"\n"):
                    break
                self.accept(json.loads(line))
        finally:
            self.close()
            http.shutdown()


def exchange(payload):
    return bridge.exchange(payload)


def flatten(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(str(x.get("text", "")) for x in content if isinstance(x, dict) and x.get("type") in ("text","input_text","output_text"))
    return ""


# Words that arrived during the task (live.py), with what Hermes puts around them.
_ADDED=re.compile(r"\s*(?:\[Context from the interrupted assistant response\](?:(?!<added\b).)*)?(?:\[(?:OUT-OF-BAND USER MESSAGE|Additional user correction\])[^\n]*\n)?"
                  r"<added\b[^>]*>\n(.*?)\n</added>(?:\n\[/OUT-OF-BAND USER MESSAGE\])?",re.S)


def asked(messages):
    """The question under way together with everything its author added since. Hermes joins two user rows in a row."""
    said=[]
    for m in reversed(messages):
        if m["role"]!="user":continue
        said+=_ADDED.findall(m["content"])[::-1]
        first=_ADDED.sub("",m["content"]).strip()
        if first or "<added" not in m["content"]:
            said.append(first);break
    return "\n".join(reversed(said))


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
            if function.get("name") in ("lab_shell", "lab_reference", "lab_feishu", "lab_delegate", "lab_host", "lab_instrument", "lab_report"):
                content += "\n" + function["name"] + " " + function.get("arguments", "")
        if content:
            messages.append({"role":role,"content":content})
    if not messages:
        raise ValueError("empty prompt")
    import attachments
    side=getattr(globals().get("bridge"),"side",2000)
    media=attachments.media(messages,min(side,2000) if body.get("labtwin_coder")=="claude" else side)
    tools = {f.get("name"): f for t in body.get("tools") or [] if (f := t.get("function"))}
    if body.get("tool_choice") == "none":
        tools.clear()
    learn=body.get("labtwin_learn") is True
    if learn and tools:raise ValueError("Learning cannot invoke tools")
    coder=body.get("labtwin_coder")
    if coder is not None and (coder not in ("codex","claude") or body.get("labtwin_research") is not True
                              or set(tools)!={"lab_shell"}):
        raise ValueError("Invalid coding tool")
    return {"type":"completion","messages":messages,**({"media":media} if media else {}),"learn":learn,
            "host":"lab_host" in tools, "instrument":"lab_instrument" in tools, "coder":coder,
            "shell":"lab_shell" in tools, "reference":"lab_reference" in tools,
            "delegate":"lab_delegate" in tools, "report":"lab_report" in tools,
            "feishu":tools.get("lab_feishu",{}).get("description","")[:4000]}


class CodingError(Exception):
    pass


def reason(message):
    """The host only sends fixed Chinese sentences. Anything that does not look like one stays out of the chat."""
    text=" ".join(str(message or "").split())
    odd=r"[\\/~<>{}\[\]=@\"\x60|$*#]|[a-z0-9_-]{16,}|\bsk-|traceback|exception|panicked"
    return "" if len(text)>200 or not re.search("[\u4e00-\u9fff]{4}",text) or re.search(odd,text,re.I) else text


def failed(text):
    # A transport-level 502 causes an immediate non-streaming replay of the
    # entire draft, followed by multiple automatic retries.
    import learning
    return {"role":"assistant","content":text+"\n"+learning.FAILED},"stop"


# Failures of the connection rather than of the question. Asking again has no side effects.
PASSING={"network","invalid"}
# Failures that a picture or recording in the question can cause. It stays in the history and must not block the chat.
REFUSED={"request","length","policy","invalid","other"}


def ask(request):
    reply=exchange(request)
    if reply.get("action")=="error" and reply.get("code") in PASSING:reply=exchange(request)
    if reply.get("action")=="error" and request.get("media") and reply.get("code") in REFUSED:
        note={"role":"developer","content":"The attached pictures or recordings could not be delivered. Say so plainly and answer what is possible without them."}
        reply=exchange({**{k:v for k,v in request.items() if k!="media"},"messages":[*request["messages"],note]})
    return reply


def completion(body):
    request = convert(body)
    latest = request["messages"][-1]
    if request["reference"] and not request["learn"] and not request["coder"]:
        try:
            import attachments,learning
            question=attachments.words(asked(request["messages"]))
            knowledge=learning.context(question)
            if knowledge:request["messages"].insert(0,{"role":"tool","content":knowledge})
        except Exception:
            # An unavailable notebook must not interrupt normal messages.
            pass
    if latest["role"]=="user" and latest["content"].startswith(("!run ","!run\n","!run\r\n")):
        # A timed-out plugin must never be replayed as an LLM-generated tool call.
        return {"role":"assistant","content":"未能确认本次执行结果。请核对工作文件，避免重复执行。"}, "stop"
    try:
        reply = ask(request)
    except TimeoutError:
        if request["coder"]:raise CodingError("编程助手等待超时，请先检查已有结果。")
        return failed("本轮模型等待超时。请让我根据已有结果继续，避免重复执行任务。")
    if reply.get("action")=="error":
        said=reason(reply.get("message"))
        if request["coder"]:raise CodingError((said or "编程助手当前不可用，请核对登录与额度。")+"不要重复有副作用的任务。")
        if reply.get("code")=="slow":return failed("本轮模型生成超时。请让我从已有结果继续，未自动重做计算。")
        # An auxiliary call, such as the compression of a long history, has neither
        # tools nor a turn. The sentence would be stored as its result.
        if not request["shell"] and not getattr(ACTIVE,"current",None):raise ValueError("no model output")
        return failed(said or "本机助手暂时无法回答。")
    if not isinstance(reply.get("value"),str) or not reply["value"].strip():
        raise ValueError("no model output")
    action = reply.get("action")
    # What the model says beside a step stays in the history. The gateway shows it.
    say=str(reply.get("say") or "").strip() or None
    if action in ("codex","claude") and request["delegate"]:
        arguments=json.dumps({"agent":action,"task":reply["value"]},ensure_ascii=False)
        return {"role":"assistant","content":say,"tool_calls":[{"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":"lab_delegate","arguments":arguments}}]}, "tool_calls"
    fields = {"host":"command", "instrument":"request", "report":"source", "feishu":"request", "reference":"id", "shell":"command"}
    if action in fields and request[action]:
        arguments = json.dumps({fields[action]:reply["value"]}, ensure_ascii=False)
        call = {"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":"lab_"+action,"arguments":arguments}}
        return {"role":"assistant","content":say,"tool_calls":[call]}, "tool_calls"
    if reply.get("action") != "answer":
        raise ValueError("invalid model turn")
    text=reply["value"]
    if getattr(ACTIVE,"current",None):
        import delivery
        text=delivery.sealed(text,reply.get("files") or [],reply.get("covers") or [])
    return {"role":"assistant","content":text}, "stop"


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
        control=self.path=="/v1/live"
        compile_report = self.path=="/v1/compile"
        job = self.path=="/v1/job"
        if not (compile_report or job or control) and self.path!="/v1/chat/completions":
            return self.result({},404)
        try:
            self.connection.settimeout(20)
            n=int(self.headers.get("Content-Length","0"))
            if n<1 or n>LIMIT:
                return self.result({"ok":False,"error":"Request too large."} if compile_report
                                   else {"error":{"message":"Request too large."}},413)
            body=json.loads(self.rfile.read(n))
            if control:
                return self.result(flow(body.get("token"),body.get("op","status")))
            if job:
                if not isinstance(body,dict):return self.result({"error":"无效的工作请求。"},400)
                host=body.get("target") in ("windows","instrument")
                fields={"command","scope","actor","private","timeout","target" if host else "uid"}
                if (set(body)!=fields or (host and body["timeout"]!=180)
                    or (not host and (type(body["uid"]) is not int or not 20000<=body["uid"]<=59999))
                    or type(body["timeout"]) is not int or not 1<=body["timeout"]<=3600
                    or type(body["private"]) is not bool or not isinstance(body["command"],str)
                    or not 0<len(body["command"].encode())<=256*1024
                    or not all(isinstance(body[k],str) and re.fullmatch("[a-f0-9]{64}",body[k]) for k in ("actor","scope"))):
                    return self.result({"error":"无效的工作请求。"},400)
                return self.result(exchange({**body,"type":"job"}))
            if compile_report:
                source=body.get("source") if isinstance(body,dict) else None
                if not isinstance(source,str) or not source.strip() or len(source.encode())>MAX_SOURCE:
                    return self.result({"ok":False,"error":"报告源码为空或超过 150,000 字节。"},400)
                report=exchange({"type":"compile","source":source})
                if report.get("ok") is True:
                    pdf=report.get("pdf")
                    if not isinstance(pdf,str) or not pdf or len(pdf.encode())>MAX_PDF:
                        raise ValueError("Invalid report")
                    return self.result({"ok":True,"pdf":pdf})
                return self.result({"ok":False,"error":str(report.get("error","报告编译未完成。"))[:4096]})
            ACTIVE.caller=self.connection
            msg, finish=routed_completion(body,self.headers.get("X-LabTwin-Turn"))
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
        except CodingError as exc:
            return self.result({"labtwin_error":str(exc)})
        except Exception as exc:
            if isinstance(exc,Busy):
                code,message=429,"LabTwin 工作队列已满，请稍后重试。"
            elif isinstance(exc,TimeoutError):
                code,message=504,"LabTwin 等待本机助手超时。"
            else:
                code,message=502,"LabTwin 本机助手不可用，请检查连接。"
            self.result({"ok":False,"error":message} if compile_report else {"error":{"message":message}},code)


class Server(ThreadingHTTPServer):
    def handle_error(self, *args):
        pass


def serve(port=18761):
    global bridge
    sys.path.append("/opt/hermes/plugins/lab_shell")
    with Server(("127.0.0.1",port),Handler) as http:
        send_frame({"type":"ready","version":2})
        config=json.loads(sys.stdin.buffer.readline(1024))
        if config.get("type")!="configure" or config.get("version")!=2:
            raise ValueError("Invalid bridge configuration")
        bridge=Bridge(config.get("parallelism"))
        bridge.side=config.get("side") if type(config.get("side")) is int else 2000
        send_frame({"type":"started","version":2,"port":http.server_port})
        for worker in (bridge.read_owner,bridge.write_owner):
            threading.Thread(target=worker,args=(http,),daemon=True).start()
        http.serve_forever(poll_interval=0.35)


if __name__ == "__main__":
    serve()
