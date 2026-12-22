"""Feishu reply delivery for the pinned adapter.

Only the admitted turn may stage files. Its output directory lives in work.
The final answer still traverses Hermes's delivery ledger. A progress update
and the final render share a lock and a single Feishu card ID per message.
"""
from __future__ import annotations

import asyncio
import contextvars
from dataclasses import dataclass, field
import hashlib
import io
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
IMAGE = {".png", ".jpg", ".jpeg", ".webp", ".gif"}
FILES = IMAGE | {".csv", ".tsv", ".xls", ".xlsx", ".pdf", ".docx", ".pptx",
                 ".txt", ".md", ".json", ".tex", ".py", ".ipynb", ".zip", ".svg", ".npy", ".npz", ".mat", ".h5", ".hdf5",
                 ".tif", ".tiff", ".eps", ".dat", ".log", ".yaml", ".yml", ".m"}
MAX_TOTAL = 24 * 1024 * 1024
MAX_COUNT = 8
MAX_IMAGE = 9 * 1024 * 1024


@dataclass
class Item:
    name: str
    data: bytes
    sha: str
    inline: bool
    key: str = ""
    sent: bool = False


@dataclass
class Turn:
    chat: str
    mid: str
    actor: str
    task: str
    metadata: dict
    lock: asyncio.Lock = field(default_factory=asyncio.Lock)
    card_id: str = ""
    shown: str = ""
    stage: str = ""
    stage_at: float = field(default_factory=time.monotonic)
    last_command: str = ""
    last_failure: str = ""
    commands: int = 0
    command_at: float = 0.0
    stage_owner: str = ""
    items: dict[str, Item] = field(default_factory=dict)
    errors: dict[str, str] = field(default_factory=dict)
    finishing: bool = False
    disabled: bool = False
    failures: int = 0
    retry_at: float = 0.0
    result: Any = None
    loop: Any = None
    adapter: Any = None
    question: str = ""
    person: str = ""
    channel: str = ""
    checks: str = ""
    token: str = field(default_factory=lambda:secrets.token_hex(16))
    started: float = field(default_factory=time.monotonic)
    session: str = ""
    followups: set[str] = field(default_factory=set)
    note: str = ""
    installation: str = ""
    installing: bool = False
    cancelled: bool = False
    side: bool = False
    bare: bool = False  # Only attachments so far, no words.
    behind: bool = False  # A file waits for this answer to end. So does the question about it.
    full: str = ""
    revision: int = 0


def summary(text):
    s=(text or "").lower()
    if re.search(r"pdf|latex|lab_report|排版|报告|讲义",s):
        return "正在整理报告所需的资料和计算条件…"
    if re.search(r"画|作图|绘制|给我看|曲线|plot|可视化|振荡|光谱|直方图",s):
        return "正在计算并准备图表…"
    if re.search(r"文档|docx|wiki|报告",s):return "正在整理文档…"
    if re.search(r"计算|算一下|算一|simulate|模拟|仿真|拟合|!run",s):return "正在计算并核对结果…"
    return "正在查阅资料并整理回答…"


def begin(event):
    src=event.source
    chat, mid, uid=src.chat_id,event.message_id,src.user_id
    thread=getattr(src,"thread_id",None)
    meta={"thread_id":thread,"reply_to_message_id":mid} if thread else {}
    if __package__:from . import attachments
    else:import attachments
    turn=Turn(chat,mid,uid,summary(attachments.words(getattr(event,"text",""))),meta)
    turn.full=str(getattr(event,"text","") or "")
    turn.question=attachments.words(turn.full)
    turn.bare=getattr(event,"_labtwin_files",0)==2
    turn.person=str(getattr(src,"user_name","") or "")
    turn.channel="dm" if getattr(src,"chat_type","") in ("dm","p2p") else "group"
    with GUARD:
        return TURNS.setdefault((chat,mid),turn)


def find(ctx):
    with GUARD:
        turn=TURNS.get((ctx.get("chat_id"),ctx.get("message_id")))
        return turn if turn and turn.actor==ctx.get("user_id") else None


def stage(ctx,detail):
    with GUARD:
        turn=find(ctx)
        if turn and not turn.finishing:
            turn.stage=detail
            turn.stage_at=time.monotonic()


def _asks(noun):
    # Both word orders: 给我代码 and 代码发我.
    return (r"(?:给|发|附|提供|下载|返回|保留|想要|需要|(?:^|我|也|还|只)要(?!改|跑|运行|调|检查)|导出|传(?:我|给|一)|写[一个段份]|生成).{0,16}(?:"+noun+
            r")|(?:"+noun+r")(?:.{0,8}(?:发(?:我|给|到|送|群|一|来|过来|出来|下)|给我|给一|传(?:我|给)|附|也给|(?:我|也)要|要一份|下载)|呢$)")
_CODE=re.compile(_asks("代码|脚本|程序|notebook")+r"|\.(?:py|ipynb|m)(?![a-z0-9_])|(?:send|give|attach|include|provide|export|write|want|need).{0,22}\b(?:code|script|notebook)\b|\bcode only\b")
_DATA=re.compile(_asks("数据|结果文件")+r"|(?:send|give|attach|include|provide|export|want|need).{0,22}\bdata\b")


def requested_files(text):
    """Only explicit deliverables, never inferred from the generated filename."""
    text=str(text or "")
    if text.lstrip().startswith(("!run ","!bg ","!get ")):return {"code","tex","zip"}
    out=set()
    for clause in re.split(r"[，。；！？\n,;!?]",text.lower()):
        if re.search(r"不要|不需要|不用|不必|别发|别给|无需|免附|不附|去掉|排除|只要\s*pdf|\b(?:no|without|omit|exclude|not|don't|skip)\b",clause):continue
        if re.search(r"源码|源代码|源文件|可编辑(?:版|的文稿|的源)|\bsource(?:s|\s+code|\s+files?)?\b",clause):
            if not re.search(r"(?:python|仿真|计算|脚本)\s*(?:的)?源",clause):out.add("tex")
            out.add("code")
        if re.search(r"\.tex(?![a-z0-9_])|(?:latex|tex)\s*(?:原文|源|文件)",clause):out.add("tex")
        if _CODE.search(clause):out.add("code")
        if _DATA.search(clause):out.add("data")
        if re.search(r"(?<![a-z0-9_])zip(?![a-z0-9_])|压缩包|打包",clause):out.add("zip")
    return out


def requested_path(path,wanted):
    ext=PurePosixPath(path).suffix.lower()
    if ext==".zip":return bool(wanted&{"zip","tex","code","data"})
    if ext in (".py",".ipynb",".m"):return "code" in wanted
    if ext==".tex":return "tex" in wanted
    return True


def accept_file(path):
    if not isinstance(path,str) or len(path)>450 or any(c in path for c in ("\x00","\\","\r","\n")):
        raise ValueError("工作文件路径无效")
    p=PurePosixPath(path)
    if not p.is_absolute():p=PurePosixPath("/workspace")/p
    if (p.parts[:2]!=("/","workspace") or any(part.startswith(".") for part in p.parts[2:])
        or len(p.name)>160):
        raise ValueError("不是工作区内的公开文件")
    if p.suffix.lower() not in FILES:raise ValueError("文件类型不支持")
    return p


def prepare_file(path,read):
    p=accept_file(path)
    data=read(str(p))
    if not isinstance(data,bytes) or not data:raise ValueError("文件为空")
    if len(data)>16*1024*1024:raise ValueError("文件超过 16 MB")
    inline=p.suffix.lower() in IMAGE
    if inline:
        from PIL import Image
        try:
            with Image.open(io.BytesIO(data)) as image:
                if image.format not in ("PNG","JPEG","WEBP","GIF") or image.width*image.height>48_000_000:
                    raise ValueError("size")
                image.verify()
        except Exception as exc:
            raise ValueError("图片损坏、格式不支持或像素过大") from exc
        if len(data)>MAX_IMAGE or p.suffix.lower()==".webp":
            with Image.open(io.BytesIO(data)) as im:
                im.thumbnail((3000,3000))
                buf=io.BytesIO()
                im.convert("RGB").save(buf,"JPEG",quality=91)
                data=buf.getvalue()
                p=p.with_suffix(".jpg")
            if len(data)>MAX_IMAGE:raise ValueError("图片过大，请降低分辨率")
    return Item(p.name,data,hashlib.sha256(data).hexdigest(),inline)


def why(exc):
    # A ValueError here and an office.Problem carry fixed sentences.
    return str(exc).partition("。")[0] if type(exc).__name__ in ("ValueError","Problem") else "无法读取"


def attach(ctx,files,read):
    turn=find(ctx)
    if not turn or turn.finishing:return {"error":"原提问已结束或身份不符，未发送任何文件。"}
    if not isinstance(files,list) or not 1<=len(files)<=MAX_COUNT:
        return {"error":"每次请提供 1 至 8 份结果文件。"}
    ok=[];errors=[];omitted=[]
    wanted=requested_files(turn.question)
    for raw in files:
        name=PurePosixPath(str(raw)).name[:80]
        try:p=str(accept_file(raw))
        except ValueError as exc:
            errors.append(name+"（"+why(exc)+"）");continue
        if not requested_path(p,wanted):
            omitted.append(name);continue
        try:
            item=prepare_file(p,read)
            with GUARD:
                if turn.finishing or find(ctx) is not turn:raise ValueError("会话已结束")
                others=[v for k,v in turn.items.items() if k!=p]
                if len(others)>=MAX_COUNT or sum(len(v.data) for v in others)+len(item.data)>MAX_TOTAL:
                    raise ValueError("本次附件合计超过 8 件或 24 MB")
                turn.errors.pop(p,None)
                if not any(v.sha==item.sha for v in others):
                    turn.items[p]=item
                ok.append(item.name)
                turn.stage="图表和附件已准备，正在核对结论…" if item.inline else "已准备结果文件，正在核对结论…"
        except Exception as exc:
            errors.append(name+"（"+why(exc)+"）")
            with GUARD:turn.errors[p]=why(exc)
    note="已暂存的文件将随本条回复自动交付。请直接给出结论，不要贴路径或再次发送。" if ok else "本次没有暂存新文件。"
    if omitted:note+="未附上 "+"、".join(omitted)+"，这类文件（源码、压缩包）只在本人要求时发送。本人若已要求，请其回复「把源码发我」或「把压缩包发我」。"
    if errors:note+="未能附上 "+"、".join(errors)+"，请把文件名和原因告诉本人。"
    return {"staged":ok,"errors":errors,"note":note}


def attach_bytes(ctx, files):
    """Stage in-memory reports using the same turn ownership, size and image checks."""
    if not isinstance(files,dict) or not files or any(
            not isinstance(name,str) or PurePosixPath(name).name!=name for name in files):
        return {"error":"请提供文件名和附件内容。"}
    return attach(ctx,list(files),lambda path:files[PurePosixPath(path).name])


def background_target(ctx):
    """Capture the adapter, not a live turn. Its progress card belongs to the caller."""
    turn=find(ctx)
    if not turn or not turn.loop or not turn.adapter:return None
    return turn.loop,turn.adapter,turn.chat,turn.mid,turn.actor,dict(turn.metadata),requested_files(turn.question)


def send_background(target,text,paths,read,still_authorized):
    """Deliver once on the original event loop, even after the caller's turn closed."""
    loop,adapter,chat,mid,actor,meta,wanted=target
    if not loop.is_running():return False
    files={};left=[]
    for path in paths[:MAX_COUNT]:
        try:
            if not requested_path(path,wanted):raise ValueError("源码或压缩包，提交任务时没有要求")
            item=prepare_file(path,read)
            if sum(len(v.data) for v in files.values())+len(item.data)>MAX_TOTAL:
                raise ValueError("附件合计超过 24 MB")
            files[path]=item
        except Exception as exc:left.append(PurePosixPath(path).name+"（"+why(exc)+"）")
    if left:text+="\n未附上 "+"、".join(left)+"。文件仍在本会话的工作目录里。"
    async def post():
        if not still_authorized():return False
        turn=Turn(chat,mid,actor,"后台任务",meta,items=files)
        async def normal(content):
            return await adapter.send(chat,content,reply_to=mid,metadata=meta or None)
        result=await deliver(adapter,turn,text,normal)
        return bool(getattr(result,"success",False))
    return asyncio.run_coroutine_threadsafe(post(),loop).result(timeout=120)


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
            item=Item(f"equation-{count}.png",data,hashlib.sha256(data).hexdigest(),True)
            await upload(adapter,item)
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
    raw=await adapter._feishu_send_with_retry(chat_id=turn.chat,msg_type="interactive",
        payload=json.dumps(payload,ensure_ascii=False),reply_to=turn.mid,metadata=turn.metadata or None)
    return adapter._finalize_send_result(raw,"card send failed")


async def patch_card(adapter,turn,payload):
    from lark_oapi.api.im.v1 import PatchMessageRequest,PatchMessageRequestBody
    body=PatchMessageRequestBody.builder().content(json.dumps(payload,ensure_ascii=False)).build()
    req=PatchMessageRequest.builder().message_id(turn.card_id).request_body(body).build()
    raw=await adapter._run_blocking(adapter._client.im.v1.message.patch,req)
    result=adapter._finalize_send_result(raw,"card update failed")
    if result.success:result.message_id=turn.card_id
    return result


async def status(adapter,turn,text):
    async with turn.lock:
        if turn.finishing or turn.disabled or turn.shown==text or time.monotonic()<turn.retry_at:return
        try:
            payload=card(text)
            if turn.card_id:result=await patch_card(adapter,turn,payload)
            else:result=await create_card(adapter,turn,payload)
            if result.success and result.message_id:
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


async def tick(adapter,turn,done,delay=10,interval=900):
    loop=asyncio.get_running_loop()
    turn.loop,turn.adapter=loop,adapter
    start=loop.time()
    live_enabled=bool(__package__ and (turn.session or turn.side))
    heartbeat=start+(min(delay,0.8) if live_enabled else delay)
    while not done.done() and not turn.finishing:
        await asyncio.wait([done],timeout=max(0,heartbeat-loop.time()))
        if done.done() or turn.finishing:return
        elapsed=loop.time()-start
        msg=turn.stage or turn.task
        body=""
        if live_enabled and not turn.cancelled:
            from . import live
            try:
                update=await asyncio.to_thread(live.control,turn)
                if update.get("rev")==turn.revision:
                    body=live.preview(update.get("preview"))
                    if turn.revision and update.get("accepted",0)>=turn.revision:
                        turn.note=""
            except Exception:pass
            if done.done() or turn.finishing:return
        if body:msg=body+"\n\n…"
        elif live_enabled and elapsed>=12:msg=live.snapshot(turn,period=12)
        elif elapsed>=60:msg+=f"（已用时 {int(elapsed//60)} 分钟）"
        if turn.note:msg=turn.note+("\n\n"+msg if not turn.cancelled else "")
        if live_enabled and elapsed<delay and not body and not turn.note and not turn.stage:
            heartbeat=loop.time()+.8
            continue
        await status(adapter,turn,msg)
        # Keep long tasks alive; never create a separate periodic message.
        heartbeat=loop.time()+min(interval,.9 if live_enabled else 4 if turn.card_id else interval)


async def upload(adapter,item):
    stream=io.BytesIO(item.data)
    stream.name=item.name
    if item.inline:
        body=adapter._build_image_upload_body(image_type="message",image=stream)
        req=adapter._build_image_upload_request(body)
        raw=await adapter._run_blocking(adapter._client.im.v1.image.create,req)
        key="image_key"
    else:
        ft,_=adapter._resolve_outbound_file_routing(file_path=item.name,requested_message_type="file")
        body=adapter._build_file_upload_body(file_type=ft,file_name=item.name,file=stream,duration=0)
        req=adapter._build_file_upload_request(body)
        raw=await adapter._run_blocking(adapter._client.im.v1.file.create,req)
        key="file_key"
    if not adapter._response_succeeded(raw):raise ValueError("upload refused")
    item.key=adapter._extract_response_field(raw,key)
    if not item.key:raise ValueError("upload did not return a key")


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
        simple=len(head)==2 and head[1].strip("* ") in ("值","结果","数值","计算结果","模拟结果","说明","Value","Result")
        if simple:
            for label,value in table:out.append("• "+(label or head[0])+"　"+(value or "—"))
        else:
            # Keep units and column labels, including comparison tables where
            # the first column identifies one of several experimental cases.
            for row in table:
                pairs=[(h+" " if h else "")+(v or "—") for h,v in zip(head,row)]
                out.append("• "+"，".join(pairs))
        if j<len(rows) and rows[j].strip():out.append("")
        i=j
    return "\n".join(out)


def visible_text(text,items):
    # Paths have no meaning to the recipient. Leave formulas and code intact.
    for item in items:
        text=text.replace(item,"").replace("![]()","")
    return re.sub(r"(?im)^\s*MEDIA\s*[:：].*$","",text).strip()


async def deliver(adapter,turn,content,normal):
    if turn.cancelled:
        turn.items.clear();turn.errors.clear()
        content="本轮已停止，不再执行后续步骤。已完成的操作不会自动撤销。"
    if turn.card_id and not turn.disabled and any(x.name.lower().endswith(".pdf") for x in turn.items.values()):
        await status(adapter,turn,"正在上传 PDF 和附件…")
    with GUARD:turn.finishing=True
    async with turn.lock:
        if turn.result is not None:return turn.result
        images=[];files=[];problems=[]
        for item in turn.items.values():
            if not item.key:
                try:await upload(adapter,item)
                except Exception:
                    problems.append("图片" if item.inline else "附件")
                    continue
            (images if item.inline else files).append(item)
        text=readable_tables(visible_text(content,turn.items))
        if not text:text="计算结果如下。" if images or files else ""
        if problems:
            text="、".join(dict.fromkeys(problems))+"上传失败，未能交付。请检查文件及飞书资源权限。\n\n"+text
        if turn.errors:
            text=("未能附上 "+"、".join(PurePosixPath(p).name+"（"+reason+"）" for p,reason in turn.errors.items())+"。\n\n"+text).strip()
        if not text:text="本次未能取得结果文件。"
        fallback=[]
        # Give the same card a final body. Ordinary short text retains native
        # post formatting when no progress or visual output was needed.
        formatted=await composite(adapter,text,images) if turn.card_id or not turn.disabled else None
        if turn.card_id or ((images or formatted) and not turn.disabled):
            try:
                brief=text
                if len(text.encode())>22000:
                    brief=text[:3500]+"\n\n完整回答见随附文件。"
                    full=Item("完整回答.md",text.encode(),"",False)
                    try:
                        await upload(adapter,full)
                        files.append(full)
                    except Exception:
                        brief=text[:3500]+"\n\n回答过长，完整文件未能上传。"
                fn=patch_card if turn.card_id else create_card
                result=await fn(adapter,turn,formatted or card(brief,images))
                if not result.success:
                    result=await fn(adapter,turn,card(brief,images,plain=True))
                if result.success:
                    turn.result=result
                    for im in images:im.sent=True
            except Exception:
                # PATCH is idempotent. Retry only against the known message.
                if turn.card_id:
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
    key=(event.source.chat_id,event.message_id)
    with GUARD:
        if expected is not None and TURNS.get(key) is not expected:return
        turn=TURNS.pop(key,None)
    if not turn:return
    turn.finishing=True
    if __package__ and (turn.session or turn.side):
        from . import live
        try:await asyncio.to_thread(live.control,turn,"close")
        except Exception:pass
    async with turn.lock:
        if turn.card_id and not turn.result:
            detail={"CANCELLED":"任务已取消。","FAILURE":"处理未完成，请重试。"}.get(outcome,"本轮处理已结束。")
            try:await patch_card(adapter,turn,card(detail))
            except Exception:log.warning("Feishu progress card could not be closed")
        turn.items.clear()
        turn.errors.clear()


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
        if not turn or turn.chat!=chat_id:return await normal(content)
        result=await deliver(self,turn,content,normal)
        if __package__ and getattr(result,"success",False) and turn.question and not turn.cancelled:
            try:
                from . import learning
                learning.enqueue(turn.mid,turn.actor,turn.channel,turn.question,
                                 str(content or ""),turn.checks,turn.person)
                turn.question=""
            except Exception:log.warning("Twin review unavailable for this turn")
        return result

    cls.send_final_ledgered=send_final
    cls.send=reply
    cls._labtwin_delivery=True
