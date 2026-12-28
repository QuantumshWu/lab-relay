"""A per-container, loopback-only Hermes model endpoint.

The sole upstream transport is the owner's 'docker exec -i' pipe.
Frames carry a request ID and a model turn, report or container task.
A conversation stays in one session of Codex or Claude Code. Each step only brings what that session has not read.
The client cannot supply executable names, host options or request IDs.
"""
from __future__ import annotations

import hashlib
import json
import sys
import time
import uuid
import threading
import queue
import re
import selectors
import socket
from collections import OrderedDict, deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODEL = "labrelay-local"
LIMIT = 2_000_000
FRAME = 40_000_000  # With pictures. The text part keeps the limit above.
MAX_SOURCE = 150_000
MAX_PDF = 4_000_000
MAX_REPLY = FRAME  # With files from the PC.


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


# There is no way to the model just now, and the question is not the reason. What the card says meanwhile.
AWAY={"network":"现在连不上模型服务。请检查运行 LabTwin 的电脑的网络和代理，连上后会自动接着做",
      "busy":"模型服务繁忙，稍后会自动接着做",
      "timeout":"模型服务没有及时回应，稍后会自动接着做",
      "launch":"现在启动不了 Codex 或 Claude Code，可能正在更新。能启动后会自动接着做"}


class Away(Exception):
    """A step of the model changes nothing outside. So whoever wants this one can ask again, after so many seconds (live.py)."""
    def __init__(self,pause):
        super().__init__("The model cannot be reached just now.")
        self.pause=pause


# One random route per admitted Feishu turn. These keys never enter an LLM
# prompt or a chat history.
ACTIVE=threading.local()
ROUTES={}
ROUTE_LOCK=threading.RLock()


class Live:
    """What the gateway may know about the model's work on one turn."""
    def __init__(self):
        self.at=time.monotonic()
        self.stopped=False
        self.place=""  # Of the conversation. Nobody else continues its session.
        self.open=[0]  # The numbers of the messages that wait for an answer. The model has read all of them.
        self.quiet=[]  # Those of them that nobody waits for. An empty answer means that the robot says nothing.
        self.gone=[]  # Those that were taken back. There need not be an answer either.
        self.reach=""  # What the person may use on the PC: nothing, the prepared "programs", or "all".
        self.to=0  # The one that the last step was for.
        self.step={}  # The part that is written so far. Empty while the model thinks.
        self.say={}  # What the model said last, by message.
        self.waits=False  # All places are taken.
        self.away="";self.since=0.0  # Why the model cannot be reached, and since when.
        self.rows=[]  # The conversation as the model has read it last.
        self.request=None
        self.helpers={}  # The sub-agents of this turn, by task. Each works while the model itself thinks.

    def aim(self,to):
        """A step for a message that is not open is for the oldest one that is."""
        return to if to in self.open else self.open[0]

    def view(self):return {"step":self.step,"to":self.to,"say":self.say,"waits":self.waits,"away":self.away}

    def reached(self):
        with ROUTE_LOCK:self.away,self.since="",0.0

    def lost(self,code):
        """There is no way to the model since now. Whoever looks at the card reads why."""
        with ROUTE_LOCK:
            if code in AWAY:self.away,self.since=AWAY[code],self.since or time.monotonic()

    def missed(self,code):
        """The model could not be reached. After a day that is the answer."""
        with ROUTE_LOCK:
            self.lost(code)
            past=time.monotonic()-self.since
        if past<86400:raise Away(min(60,max(5,past/4)))


def flow(token,op="status",rounds=None):
    if rounds and "bridge" in globals():bridge.rounds(*rounds)
    if not isinstance(token,str) or not re.fullmatch("[a-f0-9]{32}",token):raise ValueError("invalid route")
    pc=dict(getattr(globals().get("bridge"),"shown",{}))
    if op=="pc":return {"pc":pc}
    with ROUTE_LOCK:
        if op=="close":
            ROUTES.pop(token,None)
            return {}
        if op=="chat":return {"chat":so_far(ROUTES[token].rows if token in ROUTES else [])}
        if len(ROUTES)>256:
            for k,v in list(ROUTES.items()):
                if time.monotonic()-v.at>7200:ROUTES.pop(k,None)
        if token not in ROUTES and len(ROUTES)>=512:raise Busy()
        r=ROUTES.setdefault(token,Live())
        if op=="stop":
            for one in (r,*r.helpers.values()):
                one.stopped=True
                one.step={}
                if one.request:
                    owner,key=one.request
                    owner.interrupt(key)
        return {**r.view(),"helpers":{k:v.view() for k,v in r.helpers.items()},"stopped":r.stopped,"pc":pc}


STOPPED={"role":"assistant","content":"已停止接收后续操作。"},"stop"


def so_far(rows):
    """What the person and the robot have said to each other, for a sub-agent. Without the steps in between, their results and
    what the robot itself has added to the words. What was only overheard is marked, it asks the robot for nothing. Of a message that was
    changed or taken back meanwhile only the last form counts."""
    import attachments
    said=[];at={}  # Where the words of a message stand, by its number in the round.
    def add(who,text,n=None):
        text=re.sub(r"<attachments\b[^>]*>(.*?)</attachments>",r"Files:\1",text,flags=re.S)  # Their names, without the note for the robot.
        text=attachments.MARK.sub("",re.sub(r"\s*<(earlier|room|sent|delivery|gateway)\b[^>]*>.*?</\1>","",text,flags=re.S))
        text="\n".join(l for l in text.splitlines() if l.strip())
        if n in at:said[at.pop(n)]=""
        if text:
            if n is not None:at[n]=len(said)
            said.append(who+": "+text)
    for r in rows:
        if r["role"]=="user":
            first=_STILL.sub("",_ADDED.sub("",r["content"])).strip()
            if first:at.clear()  # A new round.
            for n,text in (("0",first),*_ADDED.findall(r["content"])):
                if text:add("not said to the robot" if "<room>" in text else "person",text,n)  # room.py adds that one below such words.
        elif r["role"]=="assistant":add("robot",re.split(r"(?m)^lab_\w+ ",r["content"])[0])
    return re.sub(r"<(?=/?chat\b)","＜","\n\n".join(filter(None,said))[-24_000:],flags=re.I)


def routed_completion(body,token,open=None,place="",quiet=(),reach="",stopped=False,gone=()):
    if not token:return completion(body)
    flow(token)
    coder=bool(body.get("labtwin_coder"))
    turn=ROUTES[token]
    turn.stopped|=stopped  # This process can be a new one that has not heard of it.
    with ROUTE_LOCK:r=turn.helpers.setdefault(str(body.get("labtwin_task") or ""),Live()) if coder else turn
    r.step={}
    if open:turn.open=open
    if not coder:turn.quiet,turn.gone,turn.reach=list(quiet),list(gone),reach
    if place:turn.place=place
    r.place=turn.place
    deadline=body.get("labtwin_deadline") if coder else None
    if deadline is not None and (type(deadline) not in (int,float) or deadline<=time.monotonic()):
        raise CodingError("子 agent 的时间已用完。请先核对已有结果。")
    if r.stopped or turn.stopped:return STOPPED
    ACTIVE.deadline=deadline
    ACTIVE.current=r
    try:result=completion(body)
    except Exception:
        if r.stopped:return STOPPED
        raise
    finally:
        ACTIVE.current=None
        ACTIVE.deadline=None
    return STOPPED if r.stopped else result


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
    Whoever finds all places taken waits for one. config.yaml and research.py allow for both times.
    """
    def __init__(self, width, queue_timeout=900, reply_timeout=790, compile_timeout=180):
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
        self.quick_waiting = deque()
        self.pending = {}
        self.preview = {}
        self.tasks = {}  # What runs on the PC or in the container, by request.
        self.shown = {}  # What each of them says, does or has printed.
        self.outgoing = queue.Queue()  # What is pending limits it.
        self.told = 0,[]  # The conversations in the middle of a round, as the PC knows them.
        self.closed = False

    def exchange(self, payload):
        key = uuid.uuid4().hex
        answer = queue.Queue(maxsize=1)
        frame = {**payload, "request_id": key}
        # For whom something is said in a group: a short question that must not wait for long tasks.
        lane = "quick" if payload.get("quick") else "pc" if payload.get("target") else payload["type"]
        active=getattr(ACTIVE,"current",None) if lane=="completion" else None
        budget=getattr(ACTIVE,"deadline",None) if active else None
        caller=getattr(ACTIVE,"caller",None) if active or lane in ("job","pc") else None
        def bounded(seconds):
            return seconds if budget is None else max(0,min(seconds,budget-time.monotonic()))
        if active and not payload.get("learn"):frame["live"]=True
        if lane=="job":
            waiting,width,timeout=self.job_waiting,4,payload["timeout"]+245
            if payload.get("task"):self.tasks[key]=payload["task"]
        elif lane=="pc":
            # It has a thread of its own on the PC and may take hours. Words for it must not wait behind anything.
            waiting,width,timeout=deque(),256,float("inf")
            if payload["op"] in ("run","wait"):frame["live"]=True;self.tasks[key]=payload["task"]
        elif lane=="quick":
            waiting,width,timeout=self.quick_waiting,2,self.reply_timeout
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
                until=time.monotonic()+bounded(self.queue_timeout)
                while not self.changed.wait_for(ready,timeout=max(0,min(.5,until-time.monotonic()))):
                    if budget is not None and time.monotonic()>=budget:raise TimeoutError("delegate expired")
                    if time.monotonic()>=until:raise Busy()
                    if active:active.waits=True
                    if active and active.stopped or gone(caller):raise ConnectionError("the caller has left")
                if self.closed:
                    raise ConnectionError("owner disconnected")
                self.outgoing.put(frame)
                self.pending[key] = (lane,answer)
                if active:self.preview[key]=active
            finally:
                if active:active.waits=False
                waiting.remove(key)
                self.changed.notify_all()
        try:
            if active:
                with ROUTE_LOCK:
                    active.request=(self,key)
                    if active.stopped:self.interrupt(key)
            until=time.monotonic()+bounded(timeout);given_up=None
            while True:
                try:
                    response = answer.get(timeout=max(0,min(.5,until-time.monotonic())))
                    break
                except queue.Empty:
                    late=time.monotonic()>=until
                    if given_up is None:
                        if gone(caller):given_up=ConnectionError("the caller has left")
                        elif late:given_up=TimeoutError("owner response timed out")
                        else:continue
                        # Nobody waits for this any more. It must not go on using up the quota and a place in the queue.
                        # The computer answers when it has really ended.
                        if active or lane=="job":
                            self.interrupt(key);until=time.monotonic()+30
                            continue
                    elif not late:continue
                    raise given_up from None
            if response is None:
                raise ConnectionError("owner disconnected")
            if given_up and lane!="job":raise given_up
            if type(response.get("side")) is int:self.side=response["side"]
            return response
        finally:
            if active:
                with ROUTE_LOCK:
                    if active.request==(self,key):active.request=None
            with self.changed:
                self.pending.pop(key, None)
                self.preview.pop(key,None)
                self.shown.pop(self.tasks.pop(key,None),None)
                self.changed.notify_all()

    def interrupt(self,key):
        # The computer ends the model step, or removes the container of the
        # command. A task on the PC itself ends by a request of its own (research.py).
        with self.changed:
            if key in self.pending:self.outgoing.put({"type":"cancel","request_id":key})

    def rounds(self,at,now):
        """Which conversations are in the middle of a round, whenever that changes. What the others have open on the PC only
        rests, and somebody else may need the device. `at`: by the clock of this machine, a later word counts."""
        with self.changed:
            if at>self.told[0]:
                if now!=self.told[1]:self.outgoing.put({"type":"rounds","places":now})
                self.told=at,now

    def accept(self, frame):
        key = frame.pop("request_id")
        if not isinstance(key, str) or not re.fullmatch("[0-9a-f]{32}", key):
            raise ValueError("bad response id")
        if frame.get("event")=="preview":
            with self.changed:
                active=self.preview.get(key)
                if key in self.tasks and isinstance(frame.get("shown"),dict):self.shown[self.tasks[key]]=frame["shown"]
            if active:
                with ROUTE_LOCK:
                    if active.request==(self,key) and not active.stopped:
                        # A client that has lost the connection tries again by itself, and says so.
                        if frame.get("away"):active.lost(frame["away"])
                        else:active.reached()
                        if "away" not in frame:
                            active.to=active.aim(frame.get("to"))
                            active.step={**{k:frame[k] for k in ("action","files","lines","text") if k in frame},"to":active.to}
                            if frame.get("say"):active.say[str(active.to)]=str(frame["say"])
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
                    if "request_id" in frame and frame["request_id"] not in self.pending:
                        continue  # Nobody waits for its answer any more.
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


# Words that arrived during the task, and those that still wait after a summary (live.py), with what Hermes puts around them.
_ADDED=re.compile(r'\s*(?:\[OUT-OF-BAND USER MESSAGE[^\n]*\n)?<added(?: n="(\d+)")?[^>]*>\n(.*?)\n</added>(?:\n\[/OUT-OF-BAND USER MESSAGE\])?',re.S)
_STILL=re.compile(r"\[STILL IN PROGRESS[^\n]*")


def asked(messages):
    """The question under way together with everything its author added since. Hermes joins two user rows in a row."""
    said=[]
    for m in reversed(messages):
        if m["role"]!="user":continue
        said+=[text for _,text in _ADDED.findall(m["content"])][::-1]
        first=_ADDED.sub("",m["content"]).strip()
        if first or "<added" not in m["content"]:
            said.append(_STILL.sub("",first).strip());break
    return "\n".join(reversed(said))


TOOLS={"lab_shell":"shell","lab_reference":"reference","lab_delegate":"delegate","lab_computer":"computer","lab_host":"host","lab_mcp":"mcp",
       "lab_instrument":"instrument","lab_report":"report","lab_feishu":"feishu","lab_task":"task"}


def row(item):
    """A message as the model reads it. An answer always looks the same, whether or not the turn went on after it. So does a call,
    whoever has written it down: Hermes sorts its fields."""
    text=flatten(item.get("content"))
    for tool in item.get("tool_calls") or []:
        function=tool.get("function") or {}
        name,given=function.get("name"),function.get("arguments") or ""
        try:given=json.loads(given)
        except ValueError:pass
        if name=="lab_answer" and isinstance(given,dict):
            import delivery
            text+="\n"+delivery.sealed(given.get("text") or "",given.get("files") or [],given.get("to") or 0)
        elif name in TOOLS:text+="\n"+name+" "+(given if isinstance(given,str) else json.dumps(given,ensure_ascii=False,sort_keys=True))
    return {"role":item.get("role"),"content":text.strip("\n")}


def rows_of(item):
    """What people have said meanwhile is stored behind the result of a tool (live.beside). For the model it is a row of its own: it
    does not come from the tool. A result is JSON in one line and holds nothing that looks like it."""
    r=row(item)
    text,mark,said=r["content"].partition("\n\n<room ") if r["role"]=="tool" else (r["content"],"","")
    return [{**r,"content":text},{"role":"developer","content":mark.strip()+" "+said}] if mark else [r]


def convert(body):
    """The conversation, what the model may do, and whether it can answer without ending the turn."""
    # Do not forward optional SDK fields, raw headers, identities or paths.
    rows=[r for m in body.get("messages",[]) for r in rows_of(m) if r["content"] and r["role"] in ("system","developer","user","assistant","tool")]
    if not rows:
        raise ValueError("empty prompt")
    tools = {f.get("name"): f for t in body.get("tools") or [] if (f := t.get("function"))}
    if body.get("tool_choice") == "none":
        tools.clear()
    learn=body.get("labtwin_learn") is True
    if learn and tools:raise ValueError("Learning cannot invoke tools")
    coder=body.get("labtwin_coder")
    if coder is not None and (coder not in ("codex","claude") or body.get("labtwin_research") is not True
                              or set(tools)!={"lab_shell","lab_task"}):
        raise ValueError("Invalid coding tool")
    return rows,{"type":"completion","learn":learn,"quick":learn and body.get("labtwin_quick") is True,"coder":coder,**{flag:name in tools for name,flag in TOOLS.items()},
                 "feishu":tools.get("lab_feishu",{}).get("description","")[:4000]},"lab_answer" in tools


class Talk:
    """A session of Codex or Claude Code on the PC that has read every row of one conversation so far."""
    def __init__(self,place=""):
        self.id=uuid.uuid4().hex
        self.place=place  # Of a conversation with the robot. Helpers have none, several can work in the same one.
        self.knowledge=""  # As it was told last.
        self.shown=[0,0]  # Pictures and recordings.
        self.extra=0  # Characters beyond the conversation itself.


TALKS=OrderedDict()  # The fingerprint of all that a session has read and said, and the session.
EXTRA=30_000  # It counts for the length of the conversation, and Hermes sums up a long one.


def prints(rows,seed):
    """A fingerprint of the conversation after every row. Blanks do not count, Hermes may store them differently."""
    mark=hashlib.sha256(seed.encode());out=[]
    for r in rows:
        mark.update(json.dumps([r["role"]," ".join(r["content"].split())]).encode())
        out.append(mark.hexdigest())
    return out


def keep(talk,rows,seed):
    with ROUTE_LOCK:
        TALKS[prints(rows,seed)[-1]]=talk
        while len(TALKS)>64:TALKS.popitem(last=False)


class CodingError(Exception):
    pass


def reason(message):
    """The host only sends fixed Chinese sentences. Anything that does not look like one stays out of the chat."""
    text=" ".join(str(message or "").split())
    odd=r"[\\/~<>{}\[\]=@\"\x60|$*#]|[a-z0-9_-]{16,}|\bsk-|traceback|exception|panicked"
    return "" if len(text)>200 or not re.search("[\u4e00-\u9fff]{4}",text) or re.search(odd,text,re.I) else text


class Unwritten(Exception):
    """A summary of a long conversation could not be written. A sentence about it would be stored as the summary."""


def failed(text):
    # A transport-level 502 causes an immediate non-streaming replay of the
    # entire draft, followed by multiple automatic retries.
    import learning
    return {"role":"assistant","content":text+"\n"+learning.FAILED},"stop"


# Failures of the connection rather than of the question. Asking again has no side effects.
PASSING={"network","invalid"}
# Failures that a picture or recording in the question can cause. It stays in the history and must not block the chat.
REFUSED={"request","length","policy","invalid","other"}


def afresh(place):
    """A new session. If the conversation had one already, the new one takes its name, and the PC ends the old program."""
    talk=Talk(place)
    with ROUTE_LOCK:
        for key in [k for k,v in TALKS.items() if place and v.place==place]:talk.id=TALKS.pop(key).id
    return talk


def ask(rows,flags,knowledge="",live=None):
    """One step of the model. It goes on in the session that has read the conversation so far and gets what is new.
    Whenever there is no such session, a new one gets all of it. So a lost session costs time, never content."""
    import attachments
    side=getattr(globals().get("bridge"),"side",2000)
    if flags["coder"]=="claude":side=min(side,2000)
    talk=None;at=0;stays=live is not None
    place=live.place if stays and not flags["coder"] else ""
    if stays:
        marks=prints(rows,live.place+str(flags["coder"]))
        with ROUTE_LOCK:
            at=next((n for n in range(len(rows)-1,0,-1) if marks[n-1] in TALKS),0)
            if at and TALKS[marks[at-1]].extra<=EXTRA:talk=TALKS.pop(marks[at-1])
    def step(talk,new,goes_on=False,shows=True,**more):
        new=[dict(r) for r in new]
        if knowledge and knowledge!=talk.knowledge:
            new.insert(next((i for i,r in enumerate(new) if r["role"] not in ("system","developer")),0),{"role":"tool","name":"knowledge","content":knowledge})
            talk.knowledge=knowledge;talk.extra+=len(knowledge)
        # A session that reads everything again gets the pictures of the present question. It can open earlier ones.
        since=0 if goes_on else max((i for i,r in enumerate(new) if r["role"]=="user"),default=0)
        media=attachments.media(new,side,talk.shown,since)
        reply=exchange({**flags,**more,"messages":new,**({"media":media} if media and shows else {}),
                        **({"session":talk.id} if stays else {}),**({"continues":True} if goes_on else {})})
        return reply,reply.get("code") if reply.get("action")=="error" else None,bool(media)
    if talk:
        reply,code,_=step(talk,rows[at:],True)
        if code!="gone":return reply,talk
    talk=afresh(place);reply,code,media=step(talk,rows)
    # Whoever waits for a turn asks again as long as there is no way to the model.
    if code in PASSING and not (stays and code in AWAY):talk=afresh(place);reply,code,media=step(talk,rows)
    if code in REFUSED and media:
        note={"role":"developer","content":"The attached pictures or recordings could not be delivered. Say so plainly and answer what is possible without them."}
        talk=afresh(place);reply,code,_=step(talk,[*rows,note],shows=False)
    return reply,talk


def completion(body):
    rows,flags,answers=convert(body)
    live=getattr(ACTIVE,"current",None)
    reach=live.reach if live else ""
    flags.update({k:flags[k] and reach=="all" for k in ("computer","host","mcp")},instrument=flags["instrument"] and reach!="")
    if live:flags["patient"]=True  # Its tools can come back while their work goes on (live.py), and a script can take longer.
    if live and not flags["coder"]:
        live.rows=rows
        if reach:flags["scope"]=live.place
    knowledge=""
    if flags["reference"] and not flags["learn"] and not flags["coder"]:
        try:
            import attachments,learning
            knowledge=learning.context(attachments.words(re.sub(r"</?quoted\b[^>]*>","",asked(rows))))  # "Is that right?" is about what it quotes.
        except Exception:
            # An unavailable notebook must not interrupt normal messages.
            pass
    if rows[-1]["role"]=="user" and rows[-1]["content"].startswith(("!run ","!run\n","!run\r\n")):
        # A timed-out plugin must never be replayed as an LLM-generated tool call.
        return {"role":"assistant","content":"未能确认本次执行结果。请核对工作文件，避免重复执行。"}, "stop"
    aside=not (flags["shell"] or flags["coder"] or live)  # An auxiliary call, such as this summary, has neither tools nor a turn.
    try:
        reply,talk=ask(rows,{**flags,**({k:v for k,v in (("silent",live.quiet),("gone",live.gone)) if v} if live else {})},knowledge,live)
    except TimeoutError:
        if aside:raise Unwritten()
        if flags["coder"]:raise CodingError("子 agent 等待超时，请先检查已有结果。")
        return failed("本轮模型等待超时。请让我根据已有结果继续，避免重复执行任务。")
    if reply.get("action")=="error":
        said=reason(reply.get("message"))
        if live and reply.get("code") in AWAY:live.missed(reply["code"])
        # What the conversation itself causes comes again every time. Then Hermes shortens it without the model.
        if aside:raise ValueError("no model output") if reply.get("code") in REFUSED else Unwritten()
        if flags["coder"]:raise CodingError((said or "子 agent 当前不可用，请核对登录与额度。")+"不要重复有副作用的任务。")
        if reply.get("code")=="slow":return failed("本轮模型生成超时。请让我从已有结果继续，未自动重做计算。")
        return failed(said or "本机助手暂时无法回答。")
    if live:live.reached()
    ACTIVE.usage=reply.get("usage")
    message,finish=spoken(reply,flags,answers,live)
    if live:keep(talk,[*rows,row(message)],live.place+str(flags["coder"]))
    return message,finish


def attempt(text):
    try:return json.loads(text)
    except ValueError:return None


def spoken(reply,flags,answers,live):
    """The step of the model as Hermes stores it."""
    value,action=reply.get("value"),reply.get("action")
    to=live.aim(reply.get("to")) if live else 0
    if not isinstance(value,str) or not value.strip() and not (action=="answer" and live and to in (*live.quiet,*live.gone)):
        raise ValueError("no model output")
    # What the model says beside a step stays in the history. The gateway shows it below the message it is for.
    say=str(reply.get("say") or "").strip() or None
    if live:
        with ROUTE_LOCK:
            live.to=to
            if action!="answer":  # The text of an answer stays until it is delivered.
                live.step={}
                if say:live.say[str(to)]=say
    def call(name,**arguments):
        if type(reply.get("limit")) is int and name=="lab_shell":arguments["timeout"]=reply["limit"]
        return {"role":"assistant","content":say,"tool_calls":[{"type":"function","id":"call_"+uuid.uuid4().hex,
                "function":{"name":name,"arguments":json.dumps(arguments,ensure_ascii=False)}}]},"tool_calls"
    if action in ("codex","claude") and flags["delegate"]:
        # Without the chat only if the model says so.
        given=attempt(value)
        if isinstance(given,dict) and given.get("chat") is False and isinstance(given.get("task"),str):return call("lab_delegate",agent=action,task=given["task"],chat=False)
        return call("lab_delegate",agent=action,task=value)
    if action=="computer" and flags[action]:return call("lab_computer",task=value,files=reply.get("files") or [])
    if action=="host" and flags[action] and reply.get("files"):return call("lab_host",command=value,files=reply["files"])
    if action=="feishu" and flags["task"]:return call("lab_task",request=value)  # A sub-agent has nothing else of it.
    fields = {"host":"command", "mcp":"request", "instrument":"request", "report":"source", "feishu":"request", "reference":"id", "shell":"command"}
    if action in fields and flags[action]:return call("lab_"+action,**{fields[action]:value})
    if action!="answer":
        raise ValueError("invalid model turn")
    if live:
        import delivery
        files=reply.get("files") or []
        if answers and len(live.open)>1:
            say=None
            return call("lab_answer",to=to,text=value,files=files)
        value=delivery.sealed(value,files,to)
    return {"role":"assistant","content":value}, "stop"


def counted(size):
    """The size of the model step in the form of the OpenAI interface. Hermes decides with it when a long conversation needs a
    summary. The input is all that the session has read, not only the new rows. What the client did not say is left out."""
    if not size:return {}
    parts={name:size[key] for name,key in (("cached_tokens","cached"),("cache_write_tokens","written")) if key in size}
    return {"usage":{"prompt_tokens":size["input"],
                     **({"completion_tokens":size["output"],"total_tokens":size["input"]+size["output"]} if "output" in size else {}),
                     **({"prompt_tokens_details":parts} if parts else {})}}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def result(self, data, code=200, mime="application/json", later=None):
        if not isinstance(data,bytes):
            data=json.dumps(data, ensure_ascii=False).encode()
        self.send_response(code)
        if later:self.send_header("Retry-After",str(round(later)))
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
            if n<1 or n>(FRAME if job else LIMIT):
                return self.result({"ok":False,"error":"Request too large."} if compile_report
                                   else {"error":{"message":"Request too large."}},413)
            body=json.loads(self.rfile.read(n))
            if control:
                return self.result(flow(body.get("token"),body.get("op","status"),body.get("rounds")))
            if job:
                if not isinstance(body,dict):return self.result({"error":"无效的工作请求。"},400)
                pc=body.get("target") in ("computer","windows","mcp","instrument")
                fields={"command","scope","actor","private","timeout","task",*(("target","op","folder","files","agent","chat","servers") if pc else ("uid",))}
                if (set(body)!=fields or type(body["timeout"]) is not int
                    or (pc and (body["timeout"]!=0 or body["op"] not in ("run","wait","tell","stop") or not isinstance(body["files"],dict)
                        or not all(isinstance(body[k],str) for k in ("folder","chat")) or not isinstance(body["servers"],list) or body["agent"] not in ("","codex","claude") or not body["task"]))
                    or (not pc and (not 1<=body["timeout"]<=3600 or type(body["uid"]) is not int or not 20000<=body["uid"]<=59999))
                    or not isinstance(body["task"],str) or not re.fullmatch("([a-f0-9]{8,64})?",body["task"])
                    or type(body["private"]) is not bool or not isinstance(body["command"],str)
                    or not 0<len(body["command"].encode())<=256*1024
                    or not all(isinstance(body[k],str) and re.fullmatch("[a-f0-9]{64}",body[k]) for k in ("actor","scope"))):
                    return self.result({"error":"无效的工作请求。"},400)
                ACTIVE.caller=self.connection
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
            ACTIVE.usage=None
            waiting,quiet,gone=([int(n) for n in (self.headers.get("X-LabTwin-"+k) or "").split(",") if n.isdigit()] for k in ("Open","Quiet","Gone"))
            msg, finish=routed_completion(body,self.headers.get("X-LabTwin-Turn"),waiting,self.headers.get("X-LabTwin-Place") or "",quiet,
                self.headers.get("X-LabTwin-Reach") or "",self.headers.get("X-LabTwin-Stopped")=="1",gone)
            usage=counted(ACTIVE.usage)
            stream=bool(body.get("stream"))
            fields={"id":"chatcmpl-"+uuid.uuid4().hex, "created":int(time.time()), "model":MODEL,
                    "object":"chat.completion.chunk" if stream else "chat.completion"}
            if stream:
                if finish=="tool_calls":
                    msg["tool_calls"][0]["index"]=0
                def part(delta,reason=None,**more):
                    packet={**fields,"choices":[{"index":0,"delta":delta,"finish_reason":reason}],**more}
                    return "data: "+json.dumps(packet,ensure_ascii=False)+"\n\n"
                data=part(msg)+part({},finish,**usage)+"data: [DONE]\n\n"
                return self.result(data.encode(),mime="text/event-stream")
            self.result({**fields,"choices":[{"index":0,"message":msg,"finish_reason":finish}],**usage})
        except CodingError as exc:
            return self.result({"labtwin_error":str(exc)})
        except Away as exc:
            # Hermes repeats a request at once if the status is one of a server that has failed.
            return self.result({"error":{"message":str(exc)}},424,later=exc.pause)
        except Exception as exc:
            if isinstance(exc,Unwritten) or isinstance(exc,Busy) and not self.headers.get("X-LabTwin-Turn") and not compile_report and not job:
                # With this status Hermes leaves the conversation as it is and tries again later.
                code,message=500,"LabTwin 现在写不了摘要，稍后再试。"
            elif isinstance(exc,Busy):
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
