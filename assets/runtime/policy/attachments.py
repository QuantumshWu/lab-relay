"""What a message holds, in words, and its files.

One rule for every kind: the original goes as it is into `inbox/` of the folder of the conversation, and the brain opens it there
with its own programs. Pictures it also sees at once. It cannot hear, so what is said in a recording is written down for it.
"""
import asyncio
import base64
from dataclasses import dataclass
from datetime import datetime,timezone
import hashlib
import io
import json
import logging
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile
import threading
import wave
from zoneinfo import ZoneInfo
import cards
from feishu import Refused

log=logging.getLogger(__name__)
SOCKET="/run/lab-work/command.sock"
PART=16*1024*1024
MANY=20  # Files of one message.
SEEN=8  # So many of its pictures are shown at once. The others can be opened.
PIXELS=60_000_000  # More would not fit into the memory of the robot.
DRAWING=threading.Lock()
SOUNDS=(".opus",".ogg",".mp3",".wav",".m4a",".aac",".amr",".flac")
LONG=600  # Seconds of a recording that are written down,
PIECE=150  # and so many at once. More does not fit into one line to the desktop program.
HEAR="把录音里说的话逐字写下来，用原来的语言，不翻译，不解释。只返回这些话。听不到有人说话，就返回空白。"
DEAF="当前的 Claude 助手听不了语音"
DOWNLOADS=asyncio.Semaphore(6)
KINDS={"image":"图片","file":"文件","media":"视频","audio":"语音","sticker":"表情","merge_forward":"转发的聊天记录"}
WHY={234037:"超过飞书 100 MB 的下载上限",234038:"所在会话开启了防泄密，机器人不能下载",234009:"外部群的文件不能下载",
     234004:"机器人不在这个会话里",234003:"飞书没有提供这个附件",234043:"飞书不支持下载这类消息的附件",
     99991672:"机器人没有下载附件的权限，请在飞书后台开通 im:resource 并发布"}
SAID={"size":"文件超过 30 MB","missing":"文件夹里没有这个文件","exists":"已经有同名文件","full":"共享的文件太多，请等旧的过期"}
TAGS="message|quoted|files|mentioned|room|labtwin|bash-input|bash-stdout"  # What the robot itself writes to the brain.


class Problem(Exception):
    """A short sentence for a person, or for the brain."""


async def work(**task):
    """A question to worker.py, which alone reaches the folders."""
    reader,writer=await asyncio.open_unix_connection(SOCKET,limit=4*PART)
    try:
        writer.write((json.dumps(task)+"\n").encode())
        await writer.drain()
        answer=json.loads(await reader.readline())
    finally:writer.close()
    if "error" in answer:raise Problem(SAID.get(answer["error"],"文件路径无效"))
    return answer


async def read(path,**where):
    """`where`: scope= the folder of a conversation, or person= the one about a person."""
    return base64.b64decode((await work(file=path,**where))["data"])


async def write(path,data,more=False,**where):
    """A new file, or `more` of one that is there."""
    for at in range(0,len(data) or 1,PART):
        await work(file=path,put=base64.b64encode(data[at:at+PART]).decode(),more=more or at>0,**where)


async def save(scope,name,data):
    """Another file with this name keeps it. The same one, for example quoted once more, is not stored twice."""
    for file in ("inbox/"+name,f"inbox/{Path(name).stem}-{secrets.token_hex(3)}{Path(name).suffix}"):
        try:
            await write(file,data,scope=scope)
            return file
        except Problem as e:
            if str(e)!=SAID["exists"]:raise
            if len(data)<=PART and await read(file,scope=scope)==data:return file
    raise Problem("没有存入文件夹")


# --- What a message says ---

def local(at):
    """A time in the zone of the computer that runs LabTwin (compose.yaml)."""
    try:zone=ZoneInfo(os.getenv("LABTWIN_ZONE",""))
    except (ValueError,OSError,LookupError):zone=timezone.utc
    return datetime.fromtimestamp(at,zone)


def stamp(at):
    """With the day of the week, people say "on Friday"."""
    at=local(at)
    return f"{at:%Y-%m-%d} 周{'一二三四五六日'[at.weekday()]} {at:%H:%M}"


def plain(text):
    """What comes from outside. Nobody can write a line that looks like one of the robot."""
    return re.sub(rf"<(?=/?(?:{TAGS})\b)","＜",text,flags=re.I)


def filled(text,people):
    """The places of the people in it, all at once: @_user_1 is also the beginning of @_user_10."""
    return re.sub("|".join(map(re.escape,sorted(people,key=len,reverse=True))),lambda m:people[m[0]],text) if people else text


def words(kind,content,mentions,mid):
    """In the form in which it is read, wherever it stands: in the talk of a group, quoted, or as a question."""
    try:d=json.loads(content or "{}")
    except ValueError:return ""
    if kind=="text":text=str(d.get("text") or "")
    elif kind=="interactive":text=short(cards.said(d.get("card") if isinstance(d.get("card"),dict) else d).strip(),6000)
    elif kind=="post":text=(str(d.get("title") or "")+"\n"+re.sub(r"\[(图片|视频)\]",lambda m:f"[{m[1]} {mid}]",cards.said(d.get("content")))).strip()
    else:text="["+" ".join(x for x in (KINDS.get(kind,kind),str(d.get("file_name") or ""),mid) if x)+"]"
    return plain(filled(text,{x["key"]:"@"+(x.get("name") or "某人") for x in mentions or [] if x.get("key")}).replace("@_all","@所有人").strip())


def short(text,most):return text if len(text)<=most else text[:most]+f"…（后面还有 {len(text)-most} 字）"


def resources(kind,content):
    """(key, download type, file name) of every picture or file in one message."""
    try:data=json.loads(content or "{}")
    except ValueError:return
    if kind=="image" and data.get("image_key"):yield data["image_key"],"image",""
    elif kind in ("file","audio","media") and data.get("file_key"):
        yield data["file_key"],"file",data.get("file_name") or {"audio":"语音.opus","media":"视频.mp4"}.get(kind,"")
    elif kind in ("post","interactive"):
        def walk(v):
            if isinstance(v,dict):
                key=v.get("image_key") or v.get("img_key")
                if isinstance(v.get("file_key"),str) and v["file_key"]:yield v["file_key"],"file",v.get("file_name") or "视频.mp4"  # Its picture is only the cover.
                elif isinstance(key,str) and key:yield key,"image",""
                for x in v.values():yield from walk(x)
            elif isinstance(v,list):
                for x in v:yield from walk(x)
        yield from walk(data)


# --- Its files ---

@dataclass
class File:
    name:str
    path:str=""  # In the folder. Empty: it could not be had, note says why.
    note:str=""
    see:str=""  # The picture that the brain is shown.
    said:str=""  # The words of a recording.

    @property
    def sound(self):return bool(self.path) and Path(self.path).suffix.lower() in SOUNDS

    def __str__(self):return (self.path or self.name)+(f"（{self.note}）" if self.note else "")+("\n录音里说："+self.said if self.said else "")


def simple(name,fallback="附件"):
    name=re.sub(r"[^\w.()-]+","_",Path(str(name or "").replace("\\","/")).name).strip("._")
    stem,dot,ext=name.rpartition(".")
    return (stem[:90]+dot+ext[:12] if dot else name[:90]) or fallback


def named(name,data):
    """A usable file name. A picture has none in Feishu. It gets one by what it shows, so the same one is known again (save)."""
    if name and Path(name).suffix:return simple(name)
    kinds=((b"\x89PNG",".png"),(b"\xff\xd8",".jpg"),(b"GIF8",".gif"),(b"BM",".bmp"),(b"II*\0",".tif"),(b"MM\0*",".tif"),(b"OggS",".opus"),(b"%PDF",".pdf"))
    ext=next((e for k,e in kinds if data.startswith(k)),".webp" if data[8:12]==b"WEBP" else ".heic" if data[4:8]==b"ftyp" and data[8:11] in (b"hei",b"mif",b"hev") else "")
    return simple((name or "picture-"+hashlib.sha256(data).hexdigest()[:8])+ext)


def size(n):return f"{n/1048576:.1f} MB" if n>=1048576 else f"{max(1,round(n/1024))} KB"


def opened(data):
    """A picture that somebody sent. Only known formats, and never more than the robot can hold."""
    from PIL import Image
    from pillow_heif import register_heif_opener
    register_heif_opener()
    Image.MAX_IMAGE_PIXELS=None;Image.init()
    im=Image.open(io.BytesIO(data),formats=[k for k in ("PNG","JPEG","MPO","WEBP","GIF","BMP","TIFF","HEIF","AVIF") if k in Image.OPEN])
    if im.format in ("JPEG","MPO") and im.width*im.height>PIXELS:im.draft("RGB",(im.width//2,im.height//2))
    if im.width*im.height>PIXELS:raise ValueError("too large")
    return im


def visible(data):
    """What a model can be shown of a picture, and the ending for its name. Nothing if it can have the original."""
    from PIL import Image,ImageOps
    with DRAWING,opened(data) as im:
        kind,turned=im.format,im.getexif().get(274,1)!=1
        if turned:im=ImageOps.exif_transpose(im)
        scale=min(1,6000/max(im.size),1600/min(im.size))
        if kind in ("PNG","JPEG","WEBP","GIF") and scale==1 and not turned and len(data)<=3_500_000 and not im.mode.startswith(("I","F")):return None
        if im.mode.startswith(("I","F")):  # A camera frame. Stretch it, or it shows as black.
            low,high=im.getextrema()
            im=im.convert("F").point(lambda v:v*(255/((high-low) or 1))-low*(255/((high-low) or 1))).convert("L")
        im=im.convert("RGBA" if im.mode in ("RGBA","LA","PA","P") else "RGB")
        if scale<1:im=im.resize([max(1,round(v*scale)) for v in im.size],Image.LANCZOS)
        if im.mode=="RGBA":
            paper=Image.new("RGBA",im.size,"white")
            paper.alpha_composite(im)
            im=paper.convert("RGB")
        for kind,ending,more in (("PNG",".png",{}),("JPEG",".jpg",{"quality":90})):
            buf=io.BytesIO()
            im.save(buf,kind,**more)
            if buf.tell()<=2_500_000:break
        return buf.getvalue(),ending


async def fetch(feishu,scope,mid,key,kind,name):
    """One file of a message, from Feishu into the folder."""
    known=simple(name,"图片" if kind=="image" else "附件")
    async with DOWNLOADS:
        try:data,given=await feishu.download(mid,key,kind)
        except Refused as e:return File(known,note="没有取到："+WHY.get(e.code,"飞书没有给出它"))
        except OSError:return File(known,note="没有取到：下载没有完成")
        name=named(name or ("" if kind=="image" else given),data)
        try:file=File(name,await save(scope,name,data),size(len(data)))
        except (OSError,Problem):return File(name,note="没有存入文件夹")
        if Path(name).suffix.lower() in (".png",".jpg",".jpeg",".gif",".webp",".bmp",".tif",".tiff",".heic",".heif",".avif"):
            try:
                view=await asyncio.to_thread(visible,data)
                file.see=await save(scope,Path(name).stem+".view"+view[1],view[0]) if view else file.path
            except Exception:file.note+="，打不开，可能已损坏"
        return file


async def files(feishu,scope,mid,items):
    """Those of a message, side by side. `items`: with the messages of a forwarded record. Feishu gives their files only under the id of the record."""
    wanted=list(dict.fromkeys(r for x in items for r in resources(x.get("msg_type"),(x.get("body") or {}).get("content"))))
    found=await asyncio.gather(*(fetch(feishu,scope,mid,*r) for r in wanted[:MANY]))
    for file in [f for f in found if f.see][SEEN:]:file.see=""
    return [*found,*([File(f"另有 {len(wanted)-MANY} 个附件",note="没有取")] if len(wanted)>MANY else [])]


def recordings(data):
    """Sound as pieces of WAV."""
    with tempfile.NamedTemporaryFile() as file:
        file.write(data)
        file.flush()
        sound=subprocess.run(["ffmpeg","-v","error","-protocol_whitelist","file,pipe","-i",file.name,"-t",str(LONG),"-vn","-ac","1","-ar","16000","-f","s16le","pipe:1"],
            stdin=subprocess.DEVNULL,capture_output=True,timeout=120).stdout
    out=[]
    for at in range(0,len(sound),2*16000*PIECE):
        buf=io.BytesIO()
        with wave.open(buf,"wb") as w:
            w.setnchannels(1);w.setsampwidth(2);w.setframerate(16000)
            w.writeframes(sound[at:at+2*16000*PIECE])
        out.append(("audio/wav",buf.getvalue()))
    return out


async def hear(program,scope,file):
    """Writes down what is said in it. Raises Refusal and Broken like every question to the model."""
    try:pieces=await asyncio.to_thread(recordings,await read(file.path,scope=scope))
    except (Problem,subprocess.SubprocessError):pieces=[]
    if not pieces:file.note+="，打不开，可能已损坏"
    file.said=plain("\n".join(await asyncio.gather(*(program.think(HEAR,"",[p]) for p in pieces))).strip())
    if len(pieces)*PIECE>=LONG:file.note+=f"，只写下了前 {LONG//60} 分钟"
    if pieces and not file.said:file.note+="，没有听到有人说话"
