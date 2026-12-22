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
# prompt or a chat history. A follow-up may supersede a model decision while
# it is still being generated; completed tools are never replayed.
ACTIVE=threading.local()
ROUTES={}
ROUTE_LOCK=threading.RLock()


class Live:
    def __init__(self):
        self.at=time.monotonic()
        self.rev=0
        self.notes=[]
        self.stopped=False
        self.preview=""
        self.answered=False
        self.request=None
        self.accepted=0
        self.seen=set()


def flow(token,op="status",text="",mid=""):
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
        if op in ("amend","stop") and mid not in r.seen:
            if not isinstance(mid,str) or not mid or len(mid)>200:raise ValueError()
            if r.answered or r.stopped:return {"late":True}
            if op=="amend":
                if not isinstance(text,str) or not text.strip() or len(text)>60000 or len(r.notes)>=32:raise ValueError()
                r.notes.append(text)
            else:r.stopped=True
            r.seen.add(mid)
            r.rev+=1
            r.preview=""
            if r.request:
                owner,key=r.request
                owner.interrupt(key)
        return {"preview":r.preview,"rev":r.rev,"accepted":r.accepted,"stopped":r.stopped}


def routed_completion(body,token):
    if not token:return completion(body)
    flow(token)
    with ROUTE_LOCK:r=ROUTES[token]
    while True:
        with ROUTE_LOCK:
            rev=r.rev
            if r.stopped:return {"role":"assistant","content":"已停止接收后续操作。"},"stop"
            request=dict(body)
            if r.notes:
                extra="\n".join(r.notes)
                messages=list(body["messages"])
                # Keep tool receipts after their originating user request.
                # Moving the user boundary past an attachment would hide it.
                for i in range(len(messages)-1,-1,-1):
                    if messages[i].get("role")=="user":
                        messages[i]={**messages[i],"content":flatten(messages[i].get("content"))+
                            "\n同一提问人对本轮任务的最新补充。优先遵从新条件，复用仍有效的结果，不重复有副作用的操作。\n"+extra}
                        break
                request["messages"]=messages
            r.preview=""
            r.accepted=rev
        deadline=body.get("labtwin_deadline") if body.get("labtwin_coder") else None
        if deadline is not None:
            if type(deadline) not in (int,float) or not 0<deadline-time.monotonic()<=1101:
                raise CodingError("委派已到时。请先核对已有结果。")
        ACTIVE.deadline=deadline
        ACTIVE.current=(r,rev)
        try:
            try:result=completion(request)
            except Exception:
                with ROUTE_LOCK:
                    if r.rev!=rev:continue
                raise
        finally:
            ACTIVE.current=None
            ACTIVE.deadline=None
        with ROUTE_LOCK:
            if r.rev!=rev:continue
            if not body.get("labtwin_coder") and result[1]=="stop":r.answered=True
            else:r.preview=""
            return result


class Bridge:
    """Bound waiting callers separately from active work. Serialize writes,
    never the model calls. A late, duplicate or unknown reply has no recipient.
    """
    def __init__(self, width, queue_timeout=60, reply_timeout=255, compile_timeout=180):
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
            waiting,width,timeout=self.waiting,self.width,790 if payload.get("long_turn") else self.reply_timeout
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
                r,rev=active
                with ROUTE_LOCK:
                    r.request=(self,key)
                    if r.rev!=rev:self.interrupt(key)
            try:
                response = answer.get(timeout=bounded(timeout))
            except queue.Empty:
                if active:self.interrupt(key)
                raise TimeoutError("owner response timed out") from None
            if response is None:
                raise ConnectionError("owner disconnected")
            if type(response.get("side")) is int:self.side=response["side"]
            return response
        finally:
            if active:
                with ROUTE_LOCK:
                    if r.request==(self,key):r.request=None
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
            if active and isinstance(frame.get("text"),str):
                r,rev=active
                with ROUTE_LOCK:
                    if r.rev==rev and not r.stopped:r.preview=frame["text"][:6000]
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
    question=attachments.words(next((m["content"] for m in reversed(messages) if m["role"]=="user"),""))
    extended=bool(body.get("labtwin_research") is True or
                  "lab_report" in tools and re.search(r"pdf|[xluae]*latex|lab_report|排版|报告|讲义|推导|文稿|论文",question,re.I))
    return {"type":"completion","messages":messages,**({"media":media} if media else {}),"long_turn":extended,"learn":learn,
            "host":"lab_host" in tools, "instrument":"lab_instrument" in tools, "coder":coder,
            "shell":"lab_shell" in tools, "reference":"lab_reference" in tools,
            "delegate":"lab_delegate" in tools, "report":"lab_report" in tools,
            "feishu":tools.get("lab_feishu",{}).get("description","")[:4000]}


_WORK = r"/workspace/(?:[\w.()-]+/)*[\w.() -]+?\.(?:png|jpe?g|gif|webp|csv|pdf|zip|xlsx|pptx|docx|py|svg|txt|md|json|ipynb|tsv|np[yz]|mat|h5|hdf5|tiff?|eps|dat|log|ya?ml|m)"
_MEDIA = re.compile(r"(?:MEDIA\s*[:：]\s*[\x60\"']?|\!?\[[^\]\n]*\]\(|\x60|(?<![\w/]))("+_WORK+r")(?:[\x60\"']|\))?(?![\w./])",re.I)


_FIGURE = r".{0,22}(?:曲线|图像|图表|示意图|散点图|光谱|振荡图|张图|幅图|个图|这图|作图)"
# 给出, 输出 or 做 ask for a figure only when it is their object: not 给出光谱的原理, not 激光器输出光谱.
_WANT_PLOT = re.compile(
    r"(?:画|绘制|给我看|(?<![器机仪的])(?:生成|显示|展示))(?!出?来?的)"+_FIGURE+
    r"|(?:补|做(?=[一个张幅成出]|[^的]{0,8}图(?!像))|发(?!射|光|散|给?你)|(?<![器机仪的])(?:给|输出)(?!你|了|定|出?的))"+_FIGURE+r"(?:图片?)?(?=$|[\s、和及与给来看吧吗呢啊呀呗哈啦哦嘛谢出以随长]|变化|的图|对比|说明|发[我给到])"
    r"|画一下|画出来(?!的)|画图(?![时用的])|作图|可视化|\b(?:plot|visuali[sz]e)\b"
    r"|\b(?:graph|scatterplot|histogram)\b(?!\s+(?!(?:of|for|the|it|this|with|showing|please|vs)\b)\w)",re.I)
_SHOW_RESULT = re.compile(r"图呢|图在哪里|拉比.{0,12}给我看|算.{0,30}(?:振荡|衍射|光谱|曲线).{0,12}(?:看|展示)")
_CLAUSE = re.compile(r"[，。；！？\n,;!?]|并|再|然后|同时|\b(?:and|then)\b",re.I)
# The rest of a clause after such a word asks about a figure. 怎么没画图 still asks for one.
_ABOUT = re.compile(r"(?:什么|怎么)(?!没|不)|为[何啥]|怎样|如何|哪|是否|解释|\b(?:what|why|how|explain)\b",re.I)
_SKIP_PLOT = re.compile(r"(?:不用|无需|不必|不要|先不|不想).{0,12}(?:画|图|绘制|可视化)|只(?:要|给|用|需).{0,6}(?:公式|文字|代码|数据)|\b(?:no plot|code only|text only|don.t plot)\b",re.I)
_PICTURE = re.compile(r"\.(?:png|jpe?g|gif|webp)$",re.I)


def wants_plot(question):
    return not _SKIP_PLOT.search(question) and bool(_SHOW_RESULT.search(question) or any(
        _WANT_PLOT.search(_ABOUT.split(clause,maxsplit=1)[0]) for clause in _CLAUSE.split(question)))


def output_context(request):
    """Consult delivery results only from the current user turn. Ignore stdout,
    earlier replies and copied code. Tool results can be top-level or nested."""
    import learning
    staged=set()
    attempts=set()
    question=""
    for m in reversed(request["messages"]):
        if m["role"]=="user":
            import attachments
            # Hermes merges the saved preferences into the message. They request nothing, and neither does an attached file.
            question=re.sub(re.escape(learning.STYLE)+r"\{[^{}]{0,2000}\}","",attachments.words(m["content"]))
            break
        if m["role"]=="assistant":
            for line in m["content"].splitlines():
                if not line.startswith("lab_feishu "):continue
                try:
                    action=json.loads(json.loads(line[11:])["request"])
                    if action.get("op")=="attach":
                        attempts.update(p for p in action.get("files",[]) if isinstance(p,str))
                except (ValueError,TypeError,KeyError,AttributeError):pass
        if m["role"]!="tool":continue
        try:
            data=json.loads(m["content"])
            info=data.get("delivery",data)
            staged.update(p for p in info.get("staged",[]) if isinstance(p,str))
        except (ValueError,TypeError,AttributeError):pass
    return question,staged,attempts


def attachment_turn(request,reply,context=None):
    """Resolve explicit MEDIA and plot links against the current work service.
    A path mentioned in a discussion is not authorization to send a file."""
    text=reply["value"]
    hits=list(_MEDIA.finditer(text))
    if not hits:return None
    question,staged,attempted=context or output_context(request)
    matches=[]
    for match in hits:
        path=match[1]
        if any(part.startswith(".") for part in path.split("/")):continue
        explicit=match[0].upper().startswith(("MEDIA","!["))
        if explicit or wants_plot(question) and _PICTURE.search(path) or re.search("发给?我|给我下载|附带|下载|附件|传给?我|发送|attach",question,re.I):
            if path not in matches:matches.append(path)
    requested=[p for p in matches if p not in attempted and p.rsplit("/",1)[1] not in staged]
    if request["feishu"] and requested and len(attempted)<8:
        item=json.dumps({"op":"attach","files":requested[:8]},ensure_ascii=False)
        return {"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":"lab_feishu","arguments":json.dumps({"request":item},ensure_ascii=False)}}
    if matches or staged:
        reply["value"]=_MEDIA.sub(lambda m:"" if m[1] in matches or m[1].rsplit("/",1)[1] in staged else m[0],text).strip() or (
            "结果见附件。" if staged else "文件未能交付，请检查工作区。")
    return None


def needs_plot(request,reply,ctx):
    question,staged,attempted=ctx
    if (any(name.lower().endswith(".pdf") for name in staged)
        and not re.search(r"\bpng\b|单独.{0,4}(?:图片|图表)|另附.{0,4}图",question,re.I)):
        return False
    return (request["shell"] and request["feishu"] and reply.get("action")=="answer"
        and not attempted and not any(_PICTURE.search(p) for p in staged)
        and wants_plot(question)
        and not _MEDIA.search(reply["value"])
        and not re.search(r"请提供|请补充|还需|缺少|缺失|无法|失败|请上传|请确认|[?？]\s*$",reply["value"]))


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


def completion(body):
    request = convert(body)
    latest = request["messages"][-1]
    if request["reference"] and not request["learn"] and not request["coder"]:
        try:
            import attachments,learning
            question=attachments.words(next((m["content"] for m in reversed(request["messages"]) if m["role"]=="user"),""))
            knowledge=learning.context(question)
            if knowledge:request["messages"].insert(0,{"role":"tool","content":knowledge})
        except Exception:
            # An unavailable notebook must not interrupt normal messages.
            pass
    if latest["role"]=="user" and latest["content"].startswith(("!run ","!run\n","!run\r\n")):
        # A timed-out plugin must never be replayed as an LLM-generated tool call.
        return {"role":"assistant","content":"未能确认本次执行结果。请核对工作文件，避免重复执行。"}, "stop"
    try:
        reply = exchange(request)
        said=str(reply.get("message",""))
        if request.get("media") and reply.get("action")=="error" and not re.search("超时|已停止|限流|登录",said):
            if re.search("有效结果|连接|网络",said):reply=exchange(request)  # Not about the picture. Ask once more.
            if reply.get("action")=="error":
                # A picture stays in the history. One that the model service refuses must not block this chat for good.
                note={"role":"developer","content":"The attached pictures or recordings could not be delivered. Say so plainly and answer what is possible without them."}
                reply=exchange({**{k:v for k,v in request.items() if k!="media"},"messages":[*request["messages"],note]})
    except TimeoutError:
        if request["coder"]:raise CodingError("编程助手等待超时，请先检查已有结果。")
        return failed("本轮模型等待超时。请让我根据已有结果继续，避免重复执行任务。")
    if reply.get("action")=="error":
        said=reason(reply.get("message"))
        if request["coder"]:raise CodingError((said or "编程助手当前不可用，请核对登录与额度。")+"不要重复有副作用的任务。")
        if "超时" in str(reply.get("message")):return failed("本轮模型生成超时。请让我从已有结果继续，未自动重做计算。")
        # An auxiliary call, such as the compression of a long history, has neither
        # tools nor a turn. The sentence would be stored as its result.
        if not request["shell"] and not getattr(ACTIVE,"current",None):raise ValueError("no model output")
        return failed(said or "本机助手暂时无法回答。")
    if not isinstance(reply.get("value"),str) or not reply["value"].strip():
        raise ValueError("no model output")
    ctx=output_context(request)
    if needs_plot(request,reply,ctx):
        # Exactly one model correction per missed final, no automatic command
        # replay. The model chooses a new plotting action or explains the gap.
        supplement={"role":"developer","content":
            "The user requested a visual demonstration. No image is staged for this turn. "
            "Use one lab_shell action to compute and save the requested plot as a PNG in "
            "os.environ['LABTWIN_OUTPUT_DIR'], using existing data when available. "
            "Do not repeat any side effects or invent experimental data. If inputs are missing "
            "explain what is needed. Do not claim that an image was sent."}
        try:corrected=exchange({**request,"messages":[*request["messages"],supplement]})
        except Exception:corrected={}  # A replay by Hermes would lose the finished answer.
        if corrected.get("action") in ("answer","shell","codex","claude","report") and isinstance(corrected.get("value"),str) and corrected["value"].strip():
            reply=corrected
        if needs_plot(request,reply,ctx):
            reply["value"]="本次未能生成可发送的图片。\n\n"+reply["value"]
    action = reply.get("action")
    if action in ("codex","claude") and request["delegate"]:
        arguments=json.dumps({"agent":action,"task":reply["value"]},ensure_ascii=False)
        return {"role":"assistant","content":None,"tool_calls":[{"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":"lab_delegate","arguments":arguments}}]}, "tool_calls"
    fields = {"host":"command", "instrument":"request", "report":"source", "feishu":"request", "reference":"id", "shell":"command"}
    if action in fields and request[action]:
        arguments = json.dumps({fields[action]:reply["value"]}, ensure_ascii=False)
        call = {"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":"lab_"+action,"arguments":arguments}}
        return {"role":"assistant","content":None,"tool_calls":[call]}, "tool_calls"
    if reply.get("action") != "answer":
        raise ValueError("invalid model turn")
    attachment=attachment_turn(request,reply,ctx)
    if attachment:return {"role":"assistant","content":None,"tool_calls":[attachment]},"tool_calls"
    clean=re.sub(r"(?im)^\s*MEDIA\s*[:：].*$","",reply["value"]).strip()
    return {"role":"assistant","content":clean or "未能传送指定文件。"}, "stop"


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
                return self.result(flow(body.get("token"),body.get("op","status"),body.get("text",""),body.get("mid","")))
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
