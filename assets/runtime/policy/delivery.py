"""Feishu reply delivery for the pinned adapter.

An answer names its files and the messages it deals with. Only this decides what goes out and what is asked again.
The final answer still traverses Hermes's delivery ledger. A progress update and the final render share a lock and
a single Feishu card ID per message.
"""
from __future__ import annotations

import asyncio
import contextvars
from dataclasses import dataclass, field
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
GUARD = threading.RLock()
# Same process as the adapter; the provider and work container have no handle.
TURNS: dict[tuple[str, str], "Turn"] = {}
ORDER = itertools.count(1)
MOVED = "回答已移到下方。"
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


@dataclass
class Added:
    """What the person wrote while the answer was under way."""
    n: int
    event: Any
    text: str
    seen: bool = False


@dataclass
class Turn:
    chat: str
    mid: str
    actor: str
    metadata: dict
    text: str = ""  # The message itself, with the blocks about its files.
    person: str = ""
    channel: str = ""
    read: Any = None  # Reads a file of this conversation.
    waits: bool = False  # Hermes has it in its queue.
    began: bool = False  # The agent works on it.
    started: float = field(default_factory=time.monotonic)
    order: int = field(default_factory=lambda:next(ORDER))
    session: str = ""
    token: str = field(default_factory=lambda:secrets.token_hex(16))
    agent: Any = None
    loop: Any = None
    adapter: Any = None
    cancelled: bool = False
    finishing: bool = False
    result: Any = None
    checks: str = ""
    noted: bool = False
    # What was added to it.
    added: list[Added] = field(default_factory=list)
    left: list[Added] = field(default_factory=list)  # Asked again on its own.
    reacts: bool = False  # The next thing the model says is its reply to them.
    said: int = 0
    told: str = ""  # Already shown above the card.
    # Its files. They are uploaded while the last words of the answer are written.
    files: dict[str, Any] = field(default_factory=dict)
    # Its card.
    lock: asyncio.Lock = field(default_factory=asyncio.Lock)
    card_id: str = ""
    shown: str = ""
    stage: str = ""
    at: str = ""  # The message the card replies to, if that is a later one.
    buried: bool = False  # The person has said something below the card.
    disabled: bool = False
    failures: int = 0
    retry_at: float = 0.0

    def whole(self,covers=None):
        """Everything the person wrote for this answer."""
        return "\n".join([self.text,*(m.text for m in self.added if covers is None or m.n in covers)])


# An answer carries what the gateway needs to deliver it. Hermes stores it like this, so the model can see later which
# files went out. The person never sees this line.
_SEAL=re.compile(r"\s*<delivery>(.*?)</delivery>\s*",re.S)
_CODE=re.compile(r"(?s)(\x60{3}.*?\x60{3}|\x60[^\x60\n]*\x60)")
_LOCAL=re.compile(r"(?im)^[ \t]*MEDIA[ \t]*[:：].*$\n?|!\[[^\]\n]*\]\((?!https?://)[^)\n]*\)")


def sealed(text,files,covers):
    """A path in the text is not a delivery. Hermes and Feishu would both try to act on one."""
    text=_SEAL.sub("\n",str(text)).replace("<delivery>","")
    text="".join(part if i%2 else _LOCAL.sub("",part).replace("MEDIA:","MEDIA：") for i,part in enumerate(_CODE.split(text)))
    note=json.dumps({"files":[str(f).removeprefix("/workspace/") for f in files],"covers":list(covers)},
                    ensure_ascii=False,separators=(",",":"))
    return text.strip()+"\n\n<delivery>"+note.replace("<","\\u003c")+"</delivery>"


def opened(content):
    """The words of an answer, its files and the numbers of the added messages it deals with. None: not an answer of the model."""
    text=str(content or "")
    seals=_SEAL.findall(text)
    if not seals:return text,[],None
    try:note=json.loads(seals[-1])
    except ValueError:note={}
    return _SEAL.sub("\n",text).strip(),note.get("files") or [],note.get("covers") or []


def begin(event):
    from . import feishu_actions as office
    src=event.source
    thread=getattr(src,"thread_id",None)
    kind=getattr(src,"chat_type","") or ""
    ctx={"platform":"feishu","user_id":src.user_id,"chat_id":src.chat_id,"chat_type":kind,"thread_id":thread or "","message_id":event.message_id}
    turn=Turn(src.chat_id,event.message_id,src.user_id,
        {"thread_id":thread,"reply_to_message_id":event.message_id} if thread else {},
        text=str(getattr(event,"text","") or ""),person=str(getattr(src,"user_name","") or ""),
        channel="dm" if kind in ("dm","p2p") else "group",waits=bool(getattr(event,"_labtwin_waits",False)),
        read=lambda path:office.work_file(path,ctx=ctx))
    with GUARD:
        return TURNS.setdefault((turn.chat,turn.mid),turn)


def find(ctx):
    with GUARD:
        turn=TURNS.get((ctx.get("chat_id"),ctx.get("message_id")))
        return turn if turn and turn.actor==ctx.get("user_id") else None


def stage(ctx,detail):
    with GUARD:
        turn=find(ctx)
        if turn and not turn.finishing:
            if not turn.cancelled:start(turn)
            turn.stage=detail


def start(turn):
    """Only the agent at work reports a stage or asks the model. Until then a message waits its turn."""
    if not turn.began:
        turn.began=True
        turn.started=time.monotonic()


def ahead(turn):
    """How many answers of the same conversation come first."""
    with GUARD:
        return sum(t.session==turn.session and t.order<turn.order and not (t.finishing or t.result) for t in TURNS.values())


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
    """Read and upload one file of an answer. Gives the item, or the reason why it stays behind."""
    name=PurePosixPath(str(path)).name[:80] or "文件"
    try:
        async with UPLOADS:
            name,data,image=await asyncio.to_thread(prepare,path,read)
            if image:
                try:return Item(name,True,await upload(adapter,name,image,True)),""
                except Exception:pass  # Too long for a picture, for example. It still goes out as a file.
            return Item(name,False,await upload(adapter,name,data,False)),""
    except Exception as exc:
        # A ValueError here and an office.Problem carry fixed sentences.
        known=type(exc).__name__ in ("ValueError","Problem")
        return Item(name,False,""),str(exc).partition("。")[0] if known else "读取或上传没有完成"


def load(adapter,turn,paths):
    """The answer can still be under way. Its files are ready, or nearly, when its last word is written."""
    for path in paths[:MAX_COUNT]:
        if path not in turn.files:turn.files[path]=asyncio.create_task(carry(adapter,turn.read,path))


def background_target(ctx):
    """Capture the adapter, not a live turn. Its progress card belongs to the caller."""
    turn=find(ctx)
    if not turn or not turn.loop or not turn.adapter:return None
    return turn.loop,turn.adapter,turn.chat,turn.mid,turn.actor,dict(turn.metadata)


def send_background(target,text,paths,read,still_authorized):
    """Deliver once on the original event loop, even after the caller's turn closed."""
    loop,adapter,chat,mid,actor,meta=target
    if not loop.is_running():return False
    async def post():
        if not still_authorized():return False
        turn=Turn(chat,mid,actor,meta,read=read)
        async def normal(content):
            return await adapter.send(chat,content,reply_to=mid,metadata=meta or None)
        result=await deliver(adapter,turn,sealed(text,paths,[]),normal)
        return bool(getattr(result,"success",False))
    return asyncio.run_coroutine_threadsafe(post(),loop).result(timeout=300)


def card(text,images=(),plain=False):
    body=[]
    if text:
        if plain:
            body.append({"tag":"div","text":{"tag":"plain_text","content":text}})
        else:body.append({"tag":"markdown","content":text})
    for image in images:
        body.append({"tag":"img","img_key":image.key,"alt":{"tag":"plain_text","content":image.name},
                     "mode":"fit_horizontal","preview":True})
    return {"config":{"wide_screen_mode":True,"update_multi":True},"elements":body}


# Scientific display blocks are rendered locally. MathText has no TeX shell,
# filesystem includes, or user-defined code. Preserve unrenderable input.
_BLOCK=re.compile(r"(?s)\x60{3}.*?\x60{3}|\x60[^\x60\n]*\x60|(?<!\\)\$\$(.{1,900}?)\$\$|\\\[(.{1,900}?)\\\]")
_MATH_LOCK=threading.Lock()

def formula_png(expr):
    import sys
    from PIL import Image
    with _MATH_LOCK:
        if "/opt/labtwin/science" not in sys.path:sys.path.append("/opt/labtwin/science")
        from matplotlib import mathtext
        from matplotlib.font_manager import FontProperties
        expr=re.sub(r"\s+"," ",expr.strip()).replace(r"\tfrac",r"\frac").replace(r"\dfrac",r"\frac")
        expr=re.sub(r"\\(ket|bra)\{([^{}]+)\}",lambda m:
            (r"|" + m[2] + r"\rangle" if m[1]=="ket" else r"\langle " + m[2] + "|"),expr)
        if not expr or not expr.isascii() or "$" in expr or expr.count("{")>65:raise ValueError()
        style=FontProperties(size=17,math_fontfamily="cm")
        buf=io.BytesIO()
        mathtext.math_to_image("$"+expr+"$",buf,prop=style,dpi=192,format="png",color="#145F5F")
        buf.seek(0)
        with Image.open(buf) as picture:
            w,h=picture.size
            if w>3000 or h>560:raise ValueError()
            paper=Image.new("RGB",(max(950,w+60),h+42),"white")
            picture=picture.convert("RGBA")
            paper.paste(picture,((paper.width-w)//2,21),picture)
            result=io.BytesIO()
            paper.save(result,"PNG")
            return result.getvalue()

async def composite(adapter,text,images):
    if len(text.encode())>22000:return None
    parts=[];cursor=0;count=0
    for found in _BLOCK.finditer(text):
        expr=found[1] or found[2]
        if not expr:continue
        if count>=6:break
        count+=1
        try:
            data=await asyncio.to_thread(formula_png,expr)
            name=f"equation-{count}.png"
            item=Item(name,True,await upload(adapter,name,data,True))
        except Exception:continue
        before=text[cursor:found.start()].strip()
        if before:parts.append({"tag":"markdown","content":before})
        parts.extend(card("",[item])["elements"])
        cursor=found.end()
    if not cursor:return None
    result=card(text[cursor:].strip(),images)
    result["elements"]=parts+result["elements"]
    return result

async def create_card(adapter,turn,payload):
    to=turn.at or turn.mid
    meta={**turn.metadata,**({"reply_to_message_id":to} if "reply_to_message_id" in turn.metadata else {})}
    raw=await adapter._feishu_send_with_retry(chat_id=turn.chat,msg_type="interactive",
        payload=json.dumps(payload,ensure_ascii=False),reply_to=to,metadata=meta or None)
    return adapter._finalize_send_result(raw,"card send failed")


async def patch_card(adapter,turn,payload,mid=""):
    from lark_oapi.api.im.v1 import PatchMessageRequest,PatchMessageRequestBody
    body=PatchMessageRequestBody.builder().content(json.dumps(payload,ensure_ascii=False)).build()
    req=PatchMessageRequest.builder().message_id(mid or turn.card_id).request_body(body).build()
    raw=await adapter._run_blocking(adapter._client.im.v1.message.patch,req)
    result=adapter._finalize_send_result(raw,"card update failed")
    if result.success:result.message_id=mid or turn.card_id
    return result


async def move(adapter,turn,text):
    """Go on below the newest message. A card that changes further up looks like no reply at all."""
    async with turn.lock:
        if turn.finishing:return
        old=turn.card_id
        try:result=await create_card(adapter,turn,card(text))
        except Exception:result=None
        # Without an answer from Feishu the card further up stays in use. The final answer tries again.
        if not result or not result.success or not result.message_id:return
        turn.card_id,turn.shown,turn.buried,turn.disabled,turn.failures=result.message_id,text,False,False,0
        try:await patch_card(adapter,turn,card(MOVED),old)
        except Exception:log.warning("An earlier Feishu card still shows its old text")


async def react(adapter,turn,text):
    """The card that took the new words in becomes the reply to them. The work goes on in a new card below it."""
    async with turn.lock:
        turn.reacts=False
        if turn.finishing or not text or not turn.card_id:return
        try:result=await patch_card(adapter,turn,card(text))
        except Exception:return
        if result.success:turn.card_id,turn.shown,turn.told="","",text


async def status(adapter,turn,text):
    async with turn.lock:
        if turn.finishing or turn.disabled or turn.shown==text or time.monotonic()<turn.retry_at:return
        try:
            payload=card(text)
            if turn.card_id:result=await patch_card(adapter,turn,payload)
            else:result=await create_card(adapter,turn,payload)
            if result.success and result.message_id:
                if not turn.card_id:turn.buried=False
                turn.card_id=result.message_id
                turn.shown=text
                turn.failures=0
                return
        except Exception:pass
        # A first card that timed out may exist, so it is never sent again. An update
        # is idempotent: wait 2 to 30 seconds and give up after about two minutes.
        turn.failures+=1
        turn.retry_at=time.monotonic()+min(30,2**turn.failures)
        if not turn.card_id or turn.failures>=8:turn.disabled=True


async def tick(adapter,turn,done,pause=.9):
    """Keep the card up to date until the answer is there."""
    from . import live
    turn.loop,turn.adapter=asyncio.get_running_loop(),adapter
    idle=0.0
    while not done.done() and not turn.finishing:
        await asyncio.wait([done],timeout=pause)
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
        load(adapter,turn,(state.get("step") or {}).get("files") or [])
        if turn.reacts and state.get("said",0)>turn.said:await react(adapter,turn,live.preview(state.get("say")))
        await (move if turn.buried and turn.card_id else status)(adapter,turn,live.view(turn,state))


async def upload(adapter,name,data,inline):
    stream=io.BytesIO(data)
    stream.name=name
    if inline:
        body=adapter._build_image_upload_body(image_type="message",image=stream)
        req=adapter._build_image_upload_request(body)
        raw=await adapter._run_blocking(adapter._client.im.v1.image.create,req)
        key="image_key"
    else:
        ft,_=adapter._resolve_outbound_file_routing(file_path=name,requested_message_type="file")
        body=adapter._build_file_upload_body(file_type=ft,file_name=name,file=stream,duration=0)
        req=adapter._build_file_upload_request(body)
        raw=await adapter._run_blocking(adapter._client.im.v1.file.create,req)
        key="file_key"
    found=adapter._extract_response_field(raw,key) if adapter._response_succeeded(raw) else ""
    if not found:raise ValueError("飞书没有接收，请核对应用的资源权限")
    return found


async def send_key(adapter,turn,item):
    raw=await adapter._send_uploaded_key(chat_id=turn.chat,reply_to=turn.mid,
        metadata=turn.metadata or None,caption=None,
        key_msg_type="image" if item.inline else "file",
        key_payload={"image_key" if item.inline else "file_key":item.key},
        media_tag={"tag":"img" if item.inline else "media"})
    result=adapter._finalize_send_result(raw,"附件发送失败")
    item.sent=bool(result.success)
    return result


# Feishu's card Markdown renders pipe tables as literal separators. Preserve
# headers and cell associations as lines even on narrow or plain-text clients.
_CELL_SEPARATOR=re.compile(r"^:?-{3,}:?$")
_FENCE=re.compile(r"^\s{0,3}(\x60{3,}|~{3,})")
def _cells(line):
    row=line.strip()
    if "|" not in row:return []
    if row.startswith("|"):row=row[1:]
    if row.endswith("|") and not row.endswith(r"\|"):row=row[:-1]
    parts=[]; buf=[]; code=0; i=0
    while i<len(row):
        c=row[i]
        if c=="\\" and i+1<len(row):
            if row[i+1]=="|" and not code:buf.append("|")
            else:buf.append(row[i:i+2])
            i+=2;continue
        if c==chr(96):
            j=i+1
            while j<len(row) and row[j]==c:j+=1
            if not code:code=j-i
            elif code==j-i:code=0
            buf.append(row[i:j]);i=j;continue
        if c=="|" and not code:
            parts.append("".join(buf).strip());buf=[]
        else:buf.append(c)
        i+=1
    parts.append("".join(buf).strip())
    return parts if not code and len(parts)>=2 else []

def readable_tables(text):
    if "|" not in text or "---" not in text:return text
    rows=text.split("\n"); out=[]; i=0; fence=""
    while i<len(rows):
        line=rows[i]
        delim=_FENCE.match(line)
        if fence or delim:
            if not fence:fence=delim[1]
            elif delim and delim[1].startswith(fence):fence=""
            out.append(line);i+=1;continue
        if i+2>=len(rows) or "---" not in rows[i+1] or line.startswith(("    ","\t")):
            out.append(line);i+=1;continue
        head=_cells(line)
        rules=_cells(rows[i+1])
        if not head or len(head)!=len(rules) or not all(_CELL_SEPARATOR.fullmatch(v) for v in rules):
            out.append(line);i+=1;continue
        table=[];j=i+2
        while j<len(rows) and not _FENCE.match(rows[j]):
            cells=_cells(rows[j])
            if not cells or len(cells)!=len(head):break
            table.append(cells);j+=1
        if not table:
            out.append(line);i+=1;continue
        if out and out[-1].strip():out.append("")
        if len(head)==2:
            # The heads once on top, then a line for each row.
            if any(head):out.append("　".join(h.strip("* ") or "—" for h in head))
            for label,value in table:out.append("• "+(label or "—")+"　"+(value or "—"))
        else:
            # Keep units and column labels, including comparison tables where
            # the first column identifies one of several experimental cases.
            for row in table:
                pairs=[(h+" " if h else "")+(v or "—") for h,v in zip(head,row)]
                out.append("• "+"，".join(pairs))
        if j<len(rows) and rows[j].strip():out.append("")
        i=j
    return "\n".join(out)


def settle(turn,covers):
    """The answer is written. What it does not deal with is asked again on its own. A stop drops it.
    A failure is said once, for everything the model had been shown."""
    with GUARD:
        if not turn.finishing:
            turn.finishing=True
            turn.left=[] if turn.cancelled else [m for m in turn.added if not m.seen or covers is not None and m.n not in covers]


def hand_in(adapter,turn):
    """Every message gets an answer, in the order in which they were written."""
    with GUARD:left,turn.left=turn.left,[]
    if not left:return
    from . import live
    async def again():
        for m in left:await adapter._handle_message_with_guards(m.event)
    live.spawn(again())


async def deliver(adapter,turn,content,normal):
    text,paths,covers=opened(content)
    if turn.cancelled:
        text,paths="已停止。已经完成的操作不会自动撤销。" if turn.began else "已取消，没有执行。",[]
    settle(turn,covers)
    try:return await render(adapter,turn,text,list(dict.fromkeys(paths)),normal)
    finally:hand_in(adapter,turn)


async def render(adapter,turn,text,paths,normal):
    async with turn.lock:
        if turn.result is not None:return turn.result
        # Something was said below the card. The answer comes below that, where it is seen.
        old=turn.card_id if turn.buried else ""
        if old:turn.card_id=""
        async def show(payload):
            result=await (patch_card if turn.card_id else create_card)(adapter,turn,payload)
            if result.success and result.message_id:turn.card_id=result.message_id
            return result
        text=readable_tables(text)
        load(adapter,turn,paths)
        going=[turn.files[p] for p in paths[:MAX_COUNT]]
        if (turn.card_id or old) and not turn.disabled and not all(f.done() for f in going):
            # Nobody should wait for a picture to read the words.
            words=text if len(text.encode())<=22000 else text[:3500]
            try:await show(card((words+"\n\n正在上传图片和附件…").strip()))
            except Exception:pass
        images=[];files=[];lost=[PurePosixPath(p).name[:80]+f"（一次最多 {MAX_COUNT} 份）" for p in paths[MAX_COUNT:]]
        for item,reason in await asyncio.gather(*going):
            if reason:lost.append(item.name+"（"+reason+"）")
            else:(images if item.inline else files).append(item)
        text=text or ("结果见附件。" if images or files else "本次没有可以显示的结果。")
        if lost:text="未能附上 "+"、".join(lost)+"。\n\n"+text
        fallback=[]
        # Give the same card a final body. Ordinary short text retains native
        # post formatting when no progress or visual output was needed.
        formatted=await composite(adapter,text,images) if turn.card_id or old or not turn.disabled else None
        if turn.card_id or old or ((images or formatted) and not turn.disabled):
            brief=text
            try:
                if len(text.encode())>22000:
                    brief=text[:3500]+"\n\n完整回答见随附文件。"
                    try:files.append(Item("完整回答.md",False,await upload(adapter,"完整回答.md",text.encode(),False)))
                    except Exception:
                        brief=text[:3500]+"\n\n回答过长，完整文件未能上传。"
                result=await show(formatted or card(brief,images))
                if not result.success:
                    result=await show(card(brief,images,plain=True))
                if result.success:
                    turn.result=result
                    for im in images:im.sent=True
            except Exception:pass
            if turn.result is None and (turn.card_id or old):
                # PATCH is idempotent. Retry only against the known message.
                turn.card_id=turn.card_id or old
                try:
                    result=await patch_card(adapter,turn,card(brief,images,plain=True))
                    if result.success:
                        turn.result=result
                        for im in images:im.sent=True
                except Exception:pass
        if turn.result is None:
            fallback=images
            if turn.card_id:
                # An explicit update refusal may require a new reply. Do not
                # publish a second final if updating the plain card works.
                try:
                    bare=await patch_card(adapter,turn,card(text,plain=True))
                    if bare.success:turn.result=bare
                except Exception:pass
        if turn.result is not None and old and old!=turn.card_id:
            try:await patch_card(adapter,turn,card(MOVED),old)
            except Exception:log.warning("An earlier Feishu card still shows its old text")
        failures=[]
        for item in [*fallback,*files]:
            if item.sent:continue
            try:await send_key(adapter,turn,item)
            except Exception:pass
            if not item.sent:failures.append(item.name)
        if failures:text+="\n\n以下文件未能送达。"+", ".join(failures)
        if turn.result is None:
            result=await normal(text)
            if result.success:
                turn.result=result
                if turn.card_id:
                    # A final card may be rejected because of unsupported text.
                    # Never leave a known progress card claiming to be busy.
                    try:await patch_card(adapter,turn,card("处理已完成，完整答复见下方。",plain=True))
                    except Exception:pass
            return result
        if failures:
            if not turn.card_id:turn.card_id=turn.result.message_id
            try:await patch_card(adapter,turn,card(text,images if not fallback else ()))
            except Exception:log.warning("Feishu attachment status update failed")
        return turn.result


async def finish(adapter,event,outcome,expected=None):
    from . import live
    key=(event.source.chat_id,event.message_id)
    with GUARD:
        if expected is not None and TURNS.get(key) is not expected:return
        turn=TURNS.pop(key,None)
    if not turn:return
    turn.cancelled|=outcome=="CANCELLED"
    settle(turn,None)
    hand_in(adapter,turn)
    try:await asyncio.to_thread(live.close,turn)
    except Exception:log.warning("Work of a finished turn may still run")
    async with turn.lock:
        if turn.card_id and not turn.result:
            detail={"CANCELLED":"任务已取消。","FAILURE":"处理未完成，请重试。","DROPPED":"这条没有开始处理，请重发一次。"}.get(outcome,"本轮处理已结束。")
            try:await patch_card(adapter,turn,card(detail))
            except Exception:log.warning("Feishu progress card could not be closed")
        for upload_task in turn.files.values():upload_task.cancel()
        turn.files.clear()
        turn.agent=None


def install(cls):
    if getattr(cls,"_labtwin_delivery",False):return
    ledger=cls.send_final_ledgered
    send=cls.send

    async def send_final(self,event,session_key,text_content,metadata,*,reply_to,is_ephemeral_response=False):
        turn=find({"chat_id":event.source.chat_id,"message_id":event.message_id,"user_id":event.source.user_id})
        cookie=FINAL.set(turn)
        try:
            return await ledger(self,event,session_key,text_content,metadata,reply_to=reply_to,
                                is_ephemeral_response=is_ephemeral_response)
        finally:FINAL.reset(cookie)

    async def reply(self,chat_id,content,reply_to=None,metadata=None):
        turn=FINAL.get()
        async def normal(text):
            return await send(self,chat_id,text,reply_to=reply_to,metadata=metadata)
        answer,_,covers=opened(content)
        if not turn or turn.chat!=chat_id:return await normal(answer)
        result=await deliver(self,turn,content,normal)
        if getattr(result,"success",False) and not turn.cancelled and not turn.noted:
            turn.noted=True
            try:
                from . import attachments,learning
                question=attachments.words(turn.whole(covers))
                if question:learning.enqueue(turn.mid,turn.actor,turn.channel,question,answer,turn.checks,turn.person)
            except Exception:log.warning("Twin review unavailable for this turn")
        return result

    cls.send_final_ledgered=send_final
    cls.send=reply
    cls._labtwin_delivery=True
