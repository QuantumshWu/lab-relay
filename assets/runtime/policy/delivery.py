"""Feishu reply delivery for the pinned adapter.

Every message of a person has one card and one answer, and the answer is written nowhere else. An answer names its message
and its files. Only this module decides what goes out and what is asked again. inbox.py keeps an answer until it is known
to have arrived. The progress and the final render of a message share a lock and a single Feishu card ID.
"""
from __future__ import annotations

import asyncio
import contextlib
import contextvars
from dataclasses import dataclass, field
import hashlib
import io
import itertools
import json
import logging
from pathlib import PurePosixPath
import re
import threading
import time
import secrets
from typing import Any

log = logging.getLogger(__name__)
FINAL = contextvars.ContextVar("labtwin_final_delivery", default=None)
ONCE = contextvars.ContextVar("labtwin_once", default="")  # Names what is being sent. Feishu takes it only once an hour.
BELOW = contextvars.ContextVar("labtwin_below", default=None)  # Set by below(): what Feishu has said last.
GUARD = threading.RLock()
# Same process as the adapter; the provider and work container have no handle.
TURNS: dict[tuple[str, str], "Turn"] = {}
PAUSED=[]  # Messages of ended turns that wait for the next start.
ORDER = itertools.count(1)
MAX_COUNT = 8
MAX_FILE = 16 * 1024 * 1024
MAX_IMAGE = 9 * 1024 * 1024
UPLOADS = asyncio.Semaphore(3)  # Files that are in memory at the same time.


@dataclass
class Item:
    name: str
    inline: bool  # Shown as a picture. Everything else goes out as a file.
    key: str
    sent: bool = False


@dataclass(eq=False)
class Message:
    """What a person wrote, the card below it and the answer in that card."""
    chat: str
    mid: str
    metadata: dict
    text: str = ""  # With the blocks about its files.
    n: int = 0  # The name the model knows it by. 0 is the one that the turn began with.
    event: Any = None
    ctx: dict = field(default_factory=dict)  # Whose folder its files are in.
    read: Any = None  # Reads a file of this conversation.
    own: bool = True  # A person waits for it. False: a result that arrives by itself.
    patient: bool = False  # Whoever sends such a result comes back with it as long as it is not out.
    task: str = ""  # Whose result that is.
    quiet: bool = False  # Nobody waits for an answer. Nothing is seen of it before there is one, and there need not be one.
    gone: bool = False  # Its author has taken it back. There need not be an answer any more.
    again: bool = False  # It was under way when the robot broke down, or its answer never went out.
    asked: int = 0
    seen: bool = True  # The model has it in front of it.
    changed: bool = False  # Its author has changed it after the model had read it.
    started: float = field(default_factory=time.monotonic)
    stage: str = ""
    finishing: bool = False  # Its answer is written.
    result: Any = None
    # The files of its answer. They are uploaded while the last words are written.
    files: dict[str, Any] = field(default_factory=dict)
    formulas: dict[str, str] = field(default_factory=dict)  # The keys of their pictures.
    said: Any = None  # What Feishu has taken last for the card.
    lost: bool = False  # An update was given up, and nobody knows whether it still arrives.
    # Its card.
    lock: asyncio.Lock = field(default_factory=asyncio.Lock)
    card_id: str = ""
    shown: str = ""
    disabled: bool = False
    failures: int = 0
    refused: int = 0  # Feishu does not take it as a card.
    retry_at: float = 0.0

    def name(self,part):
        """Of a part of its answer. Feishu takes what has the same name only once an hour. So it is safe to send it again when
        nobody knows whether it has arrived."""
        return f"{self.mid}#{part}" if self.own else f"{self.mid}#{self.task}#{part}" if self.task else ""


@dataclass(eq=False)
class Turn:
    """One run of the agent. It ends when every message that the model has read is answered."""
    first: Message
    actor: str
    person: str = ""
    channel: str = ""
    waits: bool = False  # Hermes has it in its queue.
    began: bool = False  # The agent works on it.
    order: int = field(default_factory=lambda:next(ORDER))
    alive: float = field(default_factory=time.monotonic)  # The agent, or its work, was last heard of.
    session: str = ""
    place: str = ""  # Its conversation, from the first step of the model until the answer is out.
    token: str = field(default_factory=lambda:secrets.token_hex(16))
    loop: Any = None
    adapter: Any = None
    cancelled: bool = False
    finishing: bool = False  # Its last answer is written. Nothing can be added any more.
    answered: bool = False  # Its last answer was one, not a failure.
    result: Any = None
    checks: str = ""
    added: list[Message] = field(default_factory=list)  # Written while it was under way.
    to: int = 0  # The message that the last step was for.
    looks: Any = None  # How its messages stand in Feishu is being looked up (live.py),
    looked: bool = False  # and has just been, after the last step.
    talk: Any = None  # What was said in the group meanwhile, for the next result (live.beside).
    sending: list = field(default_factory=list)  # Answers on their way out while the agent goes on.
    ends: list = field(default_factory=list)  # What a stop has ended, also of earlier rounds.

    @property
    def chat(self):return self.first.chat

    @property
    def mid(self):return self.first.mid

    def all(self):return [self.first,*self.added]

    def open(self):return [m for m in self.all() if not m.finishing]

    def at(self,n):
        """The open message with this number. Any other number means the oldest one that is open."""
        rest=self.open()
        rest=[m for m in rest if m.seen] or rest or [self.first]
        return next((m for m in rest if m.n==n),rest[0])

    def whole(self):
        """Everything the person wrote for this turn."""
        return "\n".join(m.text for m in self.all())


# An answer carries what the gateway needs to deliver it. Hermes stores it like this, so the model can see later which
# files went out. The person never sees this line.
_SEAL=re.compile(r"\s*<delivery>(.*?)</delivery>\s*",re.S)
_CODE=re.compile(r"(?s)(\x60{3}.*?\x60{3}|\x60[^\x60\n]*\x60)")
_LOCAL=re.compile(r"(?im)^[ \t]*MEDIA[ \t]*[:：].*$\n?|!\[[^\]\n]*\]\((?!https?://)[^)\n]*\)")


def clean(text):
    """A path in the text is not a delivery. Hermes and Feishu would both try to act on one."""
    text=_SEAL.sub("\n",str(text)).replace("<delivery>","")
    return "".join(part if i%2 else _LOCAL.sub("",part).replace("MEDIA:","MEDIA：") for i,part in enumerate(_CODE.split(text))).strip()


def sealed(text,files,to=0):
    note={"files":[str(f).removeprefix("/workspace/") for f in files],"to":to}
    if not text and not files:note["sent"]=False  # The model has chosen to say nothing.
    note=json.dumps(note,ensure_ascii=False,separators=(",",":"))
    return clean(text)+"\n\n<delivery>"+note.replace("<","\\u003c")+"</delivery>"


def opened(content):
    """The words of an answer, its files and the number of its message. None: not an answer to one message, but a failure."""
    text=str(content or "")
    seals=_SEAL.findall(text)
    if not seals:return text,[],None
    try:note=json.loads(seals[-1])
    except ValueError:note={}
    return _SEAL.sub("\n",text).strip(),note.get("files") or [],note.get("to") or 0


def message(event):
    src=event.source
    return addressed(src.user_id,src.chat_id,getattr(src,"chat_type","") or "",getattr(src,"thread_id",None),event.message_id,
        str(getattr(event,"text","") or ""))


def addressed(who,chat,kind,thread,mid,text=""):
    from . import feishu_actions as office
    ctx={"platform":"feishu","user_id":who,"chat_id":chat,"chat_type":kind,"thread_id":thread or "","message_id":mid}
    return Message(chat,mid,{"thread_id":thread,"reply_to_message_id":mid} if thread else {},text=text,ctx=ctx,
        read=lambda path:office.work_file(path,ctx=ctx))


def row_of(mid):
    from . import inbox
    return inbox.BOX.open.get(mid) if inbox.BOX else None


def known(event,n=0):
    """The message of this event under its number. One that is asked again keeps its card."""
    row=row_of(event.message_id)
    m=row and row.message or message(event)
    if row:row.message,m.card_id,m.again,m.quiet=m,m.card_id or row.card,m.again or row.tries>0,row.quiet
    m.n,m.seen,m.event,m.stage,m.asked=n,not n,event,"",m.asked+1
    m.text=str(getattr(event,"text","") or "") or m.text
    m.finishing,m.result=False,None
    m.files.clear()
    return m


def recall(row):
    """The message behind a line of the inbox, also when Hermes has not seen it in this run."""
    if row.message is None:
        event=json.loads(row.event or "{}").get("event") or {}
        raw=event.get("message") or {}
        who=((event.get("sender") or {}).get("sender_id") or {}).get("open_id") or ""
        row.message=addressed(who,row.chat,"dm" if raw.get("chat_type")=="p2p" else "group",raw.get("thread_id"),row.mid)
        row.message.card_id,row.message.quiet=row.card,row.quiet
    return row.message


def busy(chat):
    with GUARD:return any(turn.chat==chat for turn in TURNS.values())


def holds(mid):
    with GUARD:return any(m.mid==mid for turn in TURNS.values() for m in turn.all())


def begin(event):
    src=event.source
    with GUARD:
        key=(src.chat_id,event.message_id)
        if key in TURNS:return TURNS[key]
        turn=TURNS[key]=Turn(known(event),src.user_id,person=str(getattr(src,"user_name","") or ""),
            channel="dm" if getattr(src,"chat_type","") in ("dm","p2p") else "group",waits=bool(getattr(event,"_labtwin_waits",False)))
        return turn


def find(ctx):
    with GUARD:
        turn=TURNS.get((ctx.get("chat_id"),ctx.get("message_id")))
        return turn if turn and turn.actor==ctx.get("user_id") else None


def stage(ctx,detail):
    with GUARD:
        turn=find(ctx)
        if turn and not turn.finishing:
            if not turn.cancelled:start(turn)
            turn.alive=time.monotonic()
            turn.at(turn.to).stage=detail


def start(turn):
    """Only the agent at work reports a stage or asks the model. Until then a message waits its turn."""
    if not turn.began:
        turn.began=True
        turn.first.started=time.monotonic()


def idle(turn):
    """Seconds since anything happened for it."""
    from . import live
    return 0 if any(not j.done.is_set() for j in live.own(turn)) else time.monotonic()-turn.alive


def ahead(turn):
    """How many answers of the same conversation come first."""
    with GUARD:
        return sum(t.session==turn.session and t.order<turn.order and not t.finishing for t in TURNS.values())


# --- Files ---------------------------------------------------------------------------------------------------------------

def accept_file(path):
    if not isinstance(path,str) or len(path)>450 or any(c in path for c in ("\x00","\\","\r","\n")):
        raise ValueError("工作文件路径无效")
    p=PurePosixPath(path)
    if not p.is_absolute():p=PurePosixPath("/workspace")/p
    if (p.parts[:2]!=("/","workspace") or len(p.parts)<3 or any(part.startswith(".") for part in p.parts[2:])
        or len(p.name)>160):
        raise ValueError("不是工作区内的公开文件")
    return p


def picture(data):
    """What Feishu can show at full size. Everything else goes out as a file."""
    from PIL import Image
    try:
        with Image.open(io.BytesIO(data)) as im:
            kind=im.format
            if kind not in ("PNG","JPEG","WEBP","GIF") or im.width*im.height>48_000_000:return None
            im.verify()
        if len(data)>MAX_IMAGE or kind=="WEBP":
            with Image.open(io.BytesIO(data)) as im:
                buf=io.BytesIO()
                im.convert("RGB").save(buf,"JPEG",quality=91)
                data=buf.getvalue()
        return data if len(data)<=MAX_IMAGE else None
    except Exception:return None


def prepare(path,read):
    p=accept_file(path)
    data=read(str(p))
    if not isinstance(data,bytes) or not data:raise ValueError("文件为空")
    if len(data)>MAX_FILE:raise ValueError("文件超过 16 MB")
    return p.name,data,picture(data)


async def carry(adapter,read,path):
    """Read and upload one file of an answer. Gives the item, or the reason why it stays behind. Without a connection it
    raises: the whole answer waits for the connection."""
    name=PurePosixPath(str(path)).name[:80] or "文件"
    async with UPLOADS:
        try:name,data,image=await asyncio.to_thread(prepare,path,read)
        except Exception as exc:
            # A ValueError here and an office.Problem carry fixed sentences.
            known=type(exc).__name__ in ("ValueError","Problem")
            return Item(name,False,""),str(exc).partition("。")[0] if known else "没有读到"
        for inline in (True,False) if image else (False,):
            try:return Item(name,inline,await upload(adapter,name,image if inline else data,inline)),""
            except ValueError as exc:
                if not inline:return Item(name,False,""),str(exc)  # A picture that is refused, for example because it is too long, goes out as a file.


def load(adapter,m,paths):
    """The answer can still be under way. Its files are ready, or nearly, when its last word is written."""
    for path in paths[:MAX_COUNT]:
        if path not in m.files:m.files[path]=asyncio.create_task(carry(adapter,m.read,path))


def background_target(ctx):
    """Where a result goes that arrives by itself: below the message it is for, even after the turn has closed."""
    turn=find(ctx)
    if not turn or not turn.loop or not turn.adapter:return None
    m=turn.at(turn.to)
    return turn.loop,turn.adapter,m.chat,m.mid,dict(m.metadata),m.ctx


def send_background(target,text,paths,read,still_authorized,task="",patient=False):
    """Deliver on the original event loop, even after the caller's turn closed. None: nobody knows whether it has arrived. It
    can be sent again under the name of its task."""
    loop,adapter,chat,mid,meta,ctx=target
    if not loop.is_running():return None
    async def post():
        if not still_authorized():return False
        result=await render(adapter,Message(chat,mid,meta,ctx=dict(ctx),read=read,own=False,task=task,patient=patient),clean(text),list(dict.fromkeys(paths)))
        return None if getattr(result,"error","")==NO_LINK else bool(getattr(result,"success",False))
    return asyncio.run_coroutine_threadsafe(post(),loop).result(timeout=300)


NO_LINK="no connection"


def link(adapter):
    """The connection there is now. After a long break Hermes builds its adapter anew, and what began before that has the old one."""
    from . import inbox
    return getattr(inbox.BOX,"adapter",None) or adapter


# --- The card ------------------------------------------------------------------------------------------------------------

async def drawn(adapter,m,text):
    """The formulas of an answer as pictures, all in one go. One that fails stays readable as it was written."""
    from . import attachments,cards
    new=[f for f in cards.formulas(text) if f not in m.formulas]
    if new and m.ctx:
        try:found=await asyncio.to_thread(attachments.formulas,m.ctx,new)
        except Exception:found={};log.warning("The formulas of an answer were not drawn",exc_info=True)
        async def give(expr):
            m.formulas[expr]=await upload(adapter,"formula.png",found[expr],True)
        await asyncio.gather(*(give(f) for f in new if f in found),return_exceptions=True)
    return m.formulas


@contextlib.contextmanager
def below():
    """A card that shows progress stands below its message or not at all. When that is gone, Hermes would put it loosely into the
    chat. Only what the model still has to say then may stand alone."""
    cookie=BELOW.set([None])
    try:yield
    finally:BELOW.reset(cookie)


async def create_card(adapter,m,payload,name="card"):
    adapter=link(adapter)
    cookie=ONCE.set(m.name(name))
    try:
        raw=await adapter._feishu_send_with_retry(chat_id=m.chat,msg_type="interactive",
            payload=json.dumps(payload,ensure_ascii=False),reply_to=m.mid,metadata=dict(m.metadata) or None)
    finally:ONCE.reset(cookie)
    return adapter._finalize_send_result(raw,"card send failed")


async def patch_card(adapter,m,payload):
    from lark_oapi.api.im.v1 import PatchMessageRequest,PatchMessageRequestBody
    adapter=link(adapter)
    body=PatchMessageRequestBody.builder().content(json.dumps(payload,ensure_ascii=False)).build()
    req=PatchMessageRequest.builder().message_id(m.card_id).request_body(body).build()
    try:raw=await adapter._run_blocking(adapter._client.im.v1.message.patch,req)
    except Exception:m.lost=True;raise
    result=adapter._finalize_send_result(raw,"card update failed")
    if result.success:result.message_id=m.card_id;m.said=payload
    return result


async def last_word(adapter,m):
    """Feishu takes the updates of a card in the order in which they arrive, and one that was given up can still arrive
    after the answer, as long as something on the way goes on sending it. TCP waits two minutes at most between two
    attempts. After that the answer is put in once more, and nothing older can follow."""
    for _ in range(10):
        await asyncio.sleep(130)
        try:return await patch_card(adapter,m,m.said)
        except Exception:pass


async def show(adapter,m,payload):
    """Into the card of this message, which is made when it is needed first."""
    from . import inbox
    if m.card_id:return await patch_card(adapter,m,payload)
    row=inbox.BOX.open.get(m.mid) if m.own and inbox.BOX else None
    found=row is not None and await inbox.BOX.ask_card(row)
    result=await create_card(adapter,m,payload)
    if not result.success or not result.message_id:
        if row is not None and not passing(result):await inbox.BOX.look_at(row)  # Often this is the first news that it was taken back.
        return result
    m.card_id=result.message_id
    if row is not None:inbox.BOX.carded(m.mid,m.card_id)
    # Under its name Feishu gives back a card that was made before, with what it said then.
    return await patch_card(adapter,m,payload) if found else result


def passing(result):
    """Feishu is busy. That is no answer to what was sent."""
    raw=getattr(result,"raw_response",result)
    http=getattr(getattr(raw,"raw",None),"status_code",200) or 200
    return http>=500 or http==429 or getattr(raw,"code",0) in (99991400,230020)


async def settled(send):
    """Feishu's own answer to what was sent. While it is busy it gets the same again, under the same name. Raises when nobody
    knows whether it has arrived."""
    for pause in (.5,2,6,None):
        try:
            result=await send()
            if result.success or not passing(result):return result
        except Exception:
            if pause is None:raise
        if pause is None:raise ConnectionError("Feishu is busy")
        await asyncio.sleep(pause)


async def status(adapter,m,text,line=""):
    """What the card says until the answer is there. line stands in for a text that Feishu does not take."""
    from . import cards,feishu_link
    async with m.lock:
        if m.quiet or m.finishing or m.disabled or m.gone and not m.card_id or m.shown==text or time.monotonic()<m.retry_at:return
        known=True
        for words in dict.fromkeys((text,line or text)):
            try:
                body=(cards.sheets(words,m.formulas)[0] if words==text else cards.bare(words))
                with feishu_link.brief(),below():result=await show(adapter,m,cards.card(body,cards.brief(words),open=True))
            except Exception:known=False;break
            if result.success:
                m.shown,m.failures,m.refused=text,0,0
                return
            if passing(result):known=False;break
            if m.gone:return
        # Later again. Only a card that Feishu refuses is given up.
        m.failures+=1
        m.retry_at=time.monotonic()+min(30,2**m.failures)
        m.refused+=known
        if m.refused>=3:m.disabled=True


async def tick(adapter,turn,done,pause=.9):
    """Keep the cards up to date until the answers are there."""
    from . import live
    turn.loop,turn.adapter=asyncio.get_running_loop(),adapter
    idle=0.0
    if not live.command(turn.first.text):await asyncio.wait([done],timeout=.15)  # A command is answered at once.
    else:await asyncio.wait([done],timeout=pause)
    while not done.done() and not turn.finishing:
        state={}
        if turn.began and not done.done():
            try:state=await asyncio.to_thread(live.control,turn)
            except Exception:pass
        if done.done() or turn.finishing:return
        if turn.waits and not turn.began:
            idle=0.0 if ahead(turn) else idle or time.monotonic()
            if idle and time.monotonic()-idle>90:  # Hermes has dropped it, for example after /new.
                done.set_result("DROPPED")
                return
        step=state.get("step") or {}
        rest=turn.open()
        for m in rest:
            if step.get("to")==m.n:
                if step.get("files"):load(adapter,m,step["files"])
        await asyncio.gather(*(status(adapter,m,*live.view(turn,m,state)) for m in rest))
        await asyncio.wait([done],timeout=pause)


async def upload(adapter,name,data,inline):
    """Gives the key. A ValueError is Feishu's own refusal. What only fails for want of a connection is tried again."""
    async def once(adapter):
        stream=io.BytesIO(data)
        stream.name=name
        if inline:
            body=adapter._build_image_upload_body(image_type="message",image=stream)
            return await adapter._run_blocking(adapter._client.im.v1.image.create,adapter._build_image_upload_request(body))
        ft,_=adapter._resolve_outbound_file_routing(file_path=name,requested_message_type="file")
        body=adapter._build_file_upload_body(file_type=ft,file_name=name,file=stream,duration=0)
        return await adapter._run_blocking(adapter._client.im.v1.file.create,adapter._build_file_upload_request(body))
    for pause in (1,4,None):
        try:
            raw=await once(link(adapter))
            found=adapter._extract_response_field(raw,"image_key" if inline else "file_key") if adapter._response_succeeded(raw) else ""
            if found:return found
            if not passing(raw):raise ValueError("飞书没有接收，请核对应用的资源权限")
            if pause is None:raise ConnectionError("Feishu is busy")
        except ValueError:raise
        except Exception:
            if pause is None:raise
        await asyncio.sleep(pause)


async def send_key(adapter,m,item,n=0):
    adapter=link(adapter)
    cookie=ONCE.set(m.name(f"file{n}#{item.name}"))
    try:
        raw=await adapter._send_uploaded_key(chat_id=m.chat,reply_to=m.mid,
            metadata=m.metadata or None,caption=None,
            key_msg_type="image" if item.inline else "file",
            key_payload={"image_key" if item.inline else "file_key":item.key},
            media_tag={"tag":"img" if item.inline else "media"})
    finally:ONCE.reset(cookie)
    result=adapter._finalize_send_result(raw,"附件发送失败")
    item.sent=bool(result.success)
    return result


async def plainly(adapter,m,text):
    """An ordinary message below the one it answers."""
    cookie,name=FINAL.set(None),ONCE.set(m.name("text"))
    try:result=await link(adapter).send(m.chat,text,reply_to=m.mid,metadata=m.metadata or None)
    finally:FINAL.reset(cookie);ONCE.reset(name)
    if not result.success and getattr(result,"raw_response",None) is None:raise ConnectionError("Feishu has not answered")
    return result


def hand_in(turn,left):
    """What no answer dealt with is asked again on its own, in the order in which it was written."""
    if not left:return
    from . import inbox,live
    with GUARD:turn.added=[m for m in turn.added if m not in left]
    async def again():
        for m in left:await inbox.BOX.go(m.event)
    live.spawn(again())


def note(turn,m,answer):
    """What was asked and answered goes to the review of the twin."""
    try:
        from . import attachments,inbox,learning,live,room
        question,row=attachments.words(m.text),getattr(m.event,"_labtwin_row",None)
        channel="bot" if inbox.BOX and inbox.BOX.robot(turn.actor) else turn.channel
        if question and not live.command(question):learning.enqueue(m.mid,turn.actor,channel,room.names(question,row.calls) if row else question,answer,turn.checks,turn.person,row.created/1000 if row else None,m.ctx.get("thread_id") or m.chat,
            attachments.tagged(m.text,"quoted"),getattr(m.event,"reply_to_message_id",None) or "",attachments.tagged(m.text,"room note"))
    except Exception:log.warning("Twin review unavailable for this turn")


def answer(turn,m,text,paths):
    """The answer to one message while others are still open. Runs in the thread of a tool, which goes on at once."""
    with GUARD:
        if m.finishing or turn.finishing or turn.cancelled:return
        m.finishing=True
    async def post():
        words=clean(text)
        turn.result=await say(turn.adapter,m,words,list(dict.fromkeys(paths)))
        if turn.result is not True and turn.result.success:note(turn,m,words)
    turn.sending.append(asyncio.run_coroutine_threadsafe(post(),turn.loop))


GONE="这条消息已撤回，没有继续。已经完成的操作不会撤销。"


async def say(adapter,m,text,paths,answer=True):
    """What nobody waits for only goes out if the model has something to say. True: there is nothing to send."""
    if m.gone and m.card_id and not (text or paths):text=GONE
    if (text or paths) and answer or not (m.quiet or m.gone and not text):return await render(adapter,m,text,paths)
    from . import inbox
    inbox.BOX.close(m.mid)
    return True


async def anew(m,text,paths,reads=True):
    """The words nobody waits for are written. What was said in the group meanwhile, if the model is to see it before they
    go out. None: there is no connection to look at the group. They wait for it in the inbox. `reads`: it gets just this."""
    from . import inbox,room
    row=row_of(m.mid) if m.quiet and (text or paths) else None
    if not row or m.card_id:return ""
    try:
        said,told=await room.at(inbox.BOX,m.chat,m.metadata.get("thread_id") or "").anew(m.ctx["user_id"],row)
        if said and reads:told()
        return said
    except Exception as exc:
        log.warning("An answer waits for the connection to Feishu: %s",type(exc).__name__)
        m.finishing=True
        await inbox.BOX.finished(m.mid,text,paths)
        inbox.BOX.waits(m.mid)


async def deliver(adapter,turn,content):
    """The last answer of a turn. A stop ends all of it. A failure is no answer to one message: it is said below every
    one that it leaves without an answer."""
    from . import inbox,live
    text,paths,to=opened(content)
    if to is None and inbox.stopping(adapter):return True  # Only says that the robot goes down. finish() knows better.
    with GUARD:
        turn.finishing=True
        goes=[m for m in turn.open() if m.seen]
        if turn.cancelled:
            goes,paths=turn.open(),[]
            text="" if turn.began or turn.ends else "已取消，没有执行。"
        elif to is not None:
            turn.answered=True
            goes=[turn.at(to)] if goes else []
        for m in goes:m.finishing=True
    answer=to is not None and not turn.cancelled
    if not text and turn.cancelled:
        ends=list(dict.fromkeys([*(j for j in live.own(turn) if j.kind in live.OUTSIDE and j.state!="待运行"),*turn.ends]))
        for j in ends:j.end()
        text=await live.stopped(ends)
    async def out(m):
        # It is asked again when this turn is over, if there is something new. finish() does that with everything the model has not seen.
        if answer:await live.as_they_stand([m])
        said=await anew(m,text,list(dict.fromkeys(paths))) if answer and m.seen else ""
        if said is None:return True
        if said:
            row=row_of(m.mid)
            row.around="",row.around[1],said
            m.event.text,m.seen=inbox.reads(row),False
        if answer and not m.seen:
            m.finishing=False
            return True
        return await say(adapter,m,text,list(dict.fromkeys(paths)),answer)
    results=await asyncio.gather(*map(out,goes))
    for m,result in zip(goes,results):
        turn.result=result
        if getattr(result,"success",False) and not turn.cancelled:note(turn,m,text)
    return turn.result


AT_ONCE=.3  # So long the words wait for pictures and files. After that they are shown before them.


async def render(adapter,m,text,paths):
    """The answer in its card. It is written down before it is sent, and crossed out when Feishu has it."""
    from gateway.platforms.base import SendResult
    from . import feishu_link,inbox
    box=inbox.BOX if m.own else None
    async with m.lock:
        if m.result is not None:return m.result
        m.finishing=True
        if box:await box.finished(m.mid,text,paths)
        row=row_of(m.mid) if box else None
        try:result=await out(adapter,m,text,paths,strict=row.rounds<4 if row else m.patient)
        except Exception as exc:
            log.warning("An answer waits for the connection to Feishu: %s",type(exc).__name__)
            if not row:return SendResult(success=False,error=NO_LINK)
            row.rounds+=1
            box.waits(m.mid)
            return SendResult(success=True,message_id=m.card_id)  # For Hermes it is done. The inbox goes on with it.
        m.result=result
        m.files.clear()
    if m.lost and m.said:feishu_link.spawn(last_word(adapter,m))
    if box:box.close(m.mid)
    return result


async def out(adapter,m,text,paths,strict=True):
    """Everything an answer consists of. Raises when it is not known whether it has arrived. strict: also when a file could
    not be brought up."""
    from . import cards
    def words():
        """Nobody should wait for a picture to read them."""
        sheet=cards.sheets(text,m.formulas)[0]
        return show(adapter,m,cards.card([*sheet,{"tag":"markdown","content":"正在准备图片和附件…"}],cards.brief(text),open=True))
    load(adapter,m,paths)
    going=[m.files[p] for p in paths[:MAX_COUNT]]
    pictures=asyncio.create_task(drawn(adapter,m,text))
    waiting=[f for f in (*going,pictures) if not f.done()]
    if waiting and not m.disabled and not m.quiet:
        try:
            await asyncio.wait(waiting,timeout=AT_ONCE)
            if any(not f.done() for f in waiting):await words()
        except Exception:pass
    await asyncio.wait([pictures],timeout=40)  # They are worth a wait, but not for ever.
    keys=m.formulas
    images=[];files=[];lost=[PurePosixPath(p).name[:80]+f"（一次最多 {MAX_COUNT} 份）" for p in paths[MAX_COUNT:]]
    ready=dict(zip(paths,await asyncio.gather(*going,return_exceptions=True)))
    missing=[p for p,got in ready.items() if isinstance(got,BaseException)]
    for path in missing:m.files.pop(path,None)  # It is uploaded anew the next time.
    if missing:
        if strict:raise ready[missing[0]]
        # A file is only given up while there is a connection. The words show whether there is one.
        if not m.disabled:await settled(words)
        load(adapter,m,missing)
        for path,got in zip(missing,await asyncio.gather(*(m.files[p] for p in missing),return_exceptions=True)):
            if isinstance(got,BaseException):
                m.files.pop(path,None)
                got=Item(PurePosixPath(path).name[:80],False,""),"上传没有完成"
            ready[path]=got
    for item,reason in ready.values():
        if reason:lost.append(item.name+"（"+reason+"）")
        else:(images if item.inline else files).append(item)
    text=text or ("结果见附件。" if images or files else "本次没有可以显示的结果。")
    if lost:text="未能附上 "+"、".join(lost)+"。\n\n"+text
    sheets=cards.sheets(text,keys)
    if len(sheets)>cards.MOST:
        name="完整回答.md"
        try:
            files.append(Item(name,False,await upload(adapter,name,text.encode(),False)))
            tail="回答太长，完整内容见随附的「"+name+"」。"
        except ValueError:tail="回答太长，后面的部分没有显示。可以让我分几次发。"
        sheets=[*sheets[:cards.MOST-1],[{"tag":"markdown","content":tail}]]
    if images:
        if len(sheets[-1])+len(images)>100:sheets.append([])
        sheets[-1]+=[cards.picture(i.key,i.name) for i in images]
    result=None;failed=[]
    if not m.disabled:
        result=await settled(lambda:show(adapter,m,cards.card(sheets[0],cards.brief(text))))
        if not result.success:
            log.warning("Feishu does not take this answer as it is formatted: %s",result.error)
            sheets=[[*cards.bare(text),*(cards.picture(i.key,i.name) for i in images)]]
            result=await settled(lambda:show(adapter,m,cards.card(sheets[0],cards.brief(text))))
        if result.success:
            for n,sheet in enumerate(sheets[1:],2):
                more=await settled(lambda:create_card(adapter,m,cards.card(sheet),f"card{n}"))
                said="\n\n".join(e["content"] for e in sheet if e["tag"]=="markdown")
                if not more.success and said:more=await settled(lambda:plainly(adapter,m,said))
                if not more.success:failed.append(f"回答的第 {n} 部分")
    if result is None or not result.success:
        # Without a card. The progress card must not go on saying that the robot is at it.
        files=[*images,*files]
        result=await settled(lambda:plainly(adapter,m,text))
        if m.card_id:
            try:await patch_card(adapter,m,cards.card(cards.bare("回答见下方。" if result.success else "回答没有发出，请重发一次。")))
            except Exception:pass
    for n,item in enumerate(files):
        await settled(lambda:send_key(adapter,m,item,n))
        if not item.sent:failed.append(item.name)
    if failed:await settled(lambda:plainly(adapter,m,"这些没有发出："+"、".join(failed)))
    return result


async def finish(adapter,event,outcome,expected=None):
    from . import inbox,live
    key=(event.source.chat_id,event.message_id)
    down=inbox.stopping(adapter)
    with GUARD:
        if expected is not None and TURNS.get(key) is not expected:return
        turn=TURNS.pop(key,None)
        if not turn:return
        turn.cancelled|=outcome=="CANCELLED" and not down
        turn.finishing=True
        # What came too late for the model, what its last answer left out, and what Hermes has dropped.
        left=[] if turn.cancelled else [m for m in turn.open() if down or turn.answered or not m.seen or outcome=="DROPPED" and m.asked<3]
        if down:turn.added=[m for m in turn.added if m not in left]
    if not down:hand_in(turn,left)
    try:await asyncio.to_thread(live.close,turn,down)
    except Exception:log.warning("Work of a finished turn may still run")
    await asyncio.gather(*(asyncio.wrap_future(f) for f in turn.sending),return_exceptions=True)
    detail={"CANCELLED":"任务已取消。","FAILURE":"处理未完成，请重试。","DROPPED":"这条没有开始处理，请重发一次。"}.get(outcome,"本轮处理已结束。")
    async def shut(m):
        if m.finishing:return  # Its answer is out, or in the inbox.
        m.finishing=True
        for f in m.files.values():f.cancel()
        if m.card_id:await render(adapter,m,detail,[])
        elif inbox.BOX:inbox.BOX.close(m.mid,failed=outcome=="FAILURE" and not m.quiet)
    async def pause(m):
        """The inbox asks again after the next start, in the same card. leave() tells it."""
        inbox.BOX.rest(m.mid)
        PAUSED.append(m)
    await asyncio.gather(*(pause(m) if down and m in left else shut(m) for m in {id(m):m for m in (*turn.all(),*(left if down else ()))}.values() if down or m not in left),return_exceptions=True)


async def leave(adapter):
    """The robot goes down, and the open cards say so if there is time. Nothing depends on it:
    the inbox goes on with every message after the next start, also when the power was cut."""
    from . import cards,feishu_link,inbox,live
    with GUARD:
        for turn in TURNS.values():
            PAUSED.extend(m for m in turn.open() if not m.finishing)
            turn.finishing=True
        left={id(m):m for m in PAUSED if m.card_id}.values()
        PAUSED.clear()
    async def tell(m):
        m.finishing=True  # No progress after this.
        text=inbox.CUT if live.command(m.text) else "机器人停机了，恢复后会接着做这条。"
        try:
            async with m.lock:
                if m.result is None:
                    with feishu_link.brief():await patch_card(adapter,m,cards.card(cards.sheets(text)[0],text,open=True))
        except Exception:pass
    if left:await asyncio.wait([asyncio.create_task(tell(m)) for m in left],timeout=2)


def install(cls):
    if getattr(cls,"_labtwin_delivery",False):return
    disconnect=getattr(cls,"disconnect",None)
    from . import inbox
    ledger=cls.send_final_ledgered
    send=cls.send
    raw=getattr(cls,"_send_raw_message",None)

    async def send_final(self,event,session_key,text_content,metadata,*,reply_to,is_ephemeral_response=False):
        turn=find({"chat_id":event.source.chat_id,"message_id":event.message_id,"user_id":event.source.user_id})
        cookie=FINAL.set(turn)
        try:
            return await ledger(self,event,session_key,text_content,metadata,reply_to=reply_to,
                                is_ephemeral_response=is_ephemeral_response)
        finally:FINAL.reset(cookie)

    async def reply(self,chat_id,content,reply_to=None,metadata=None):
        from gateway.platforms.base import SendResult
        turn=FINAL.get()
        if turn and turn.chat==chat_id:
            result=await deliver(self,turn,content)
            if result is not None:return SendResult(success=True) if result is True else result
        if not reply_to:
            # Nobody asked for this: Hermes tells about itself. How a question stands is said in its card.
            log.info("Hermes notice, not sent: %s",str(content)[:300])
            return SendResult(success=True)
        return await send(self,chat_id,opened(content)[0],reply_to=reply_to,metadata=metadata)

    async def once(self,*,chat_id,reply_to,uuid_value=None,**kw):
        """The same thing under the same name, also after a restart. Hermes makes up a new name for every attempt.
        Several robots can answer the same message, each in a card of its own. A plain text can go out in several parts."""
        if name:=ONCE.get():
            part=kw.get("payload") if name.endswith("#text") else ""
            uuid_value=hashlib.sha256(f"{self._app_id}|{name}|{reply_to}{part}".encode()).hexdigest()[:40]
        said=BELOW.get()
        if said and said[0] and not reply_to:return said[0]
        response=await raw(self,chat_id=chat_id,reply_to=reply_to,uuid_value=uuid_value,**kw)
        if said:said[0]=response
        return response

    async def down(self):
        if inbox.stopping(self):
            try:await leave(self)
            except Exception:log.warning("The open cards could not be told about the stop")
        await disconnect(self)

    cls.send_final_ledgered=send_final
    if disconnect:cls.disconnect=down
    cls.send=reply
    if raw:cls._send_raw_message=once
    cls._labtwin_delivery=True
