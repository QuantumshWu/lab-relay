"""The way out. Every message has one card, and in it its answer.

An answer is written down before it is sent and crossed out when Feishu has it. Whatever is sent has a name, and Feishu takes the
same name only once an hour. So everything can safely be sent again when nobody knows whether it has arrived.
"""
import asyncio
import io
import itertools
import json
import logging
from pathlib import PurePosixPath
import time
import attachments
import cards
from feishu import Refused
from inbox import CUT,DONE,FAILED,KEPT,either,spawn

log=logging.getLogger(__name__)
MANY=8  # Files of one answer.
PICTURE=9*1024*1024
AT_ONCE=.3  # So long the words wait for pictures and files. After that they are shown before them.
DOWN="机器人停机了，恢复后会接着做这条。"
UPLOADS=asyncio.Semaphore(3)  # Files that are in memory at the same time.


def picture(data):
    """What Feishu can show at full size. Everything else goes out as a file."""
    from PIL import Image
    try:
        with Image.open(io.BytesIO(data)) as im:
            kind=im.format
            if kind not in ("PNG","JPEG","WEBP","GIF") or im.width*im.height>48_000_000:return None
            im.verify()
        if len(data)>PICTURE or kind=="WEBP":
            with Image.open(io.BytesIO(data)) as im:
                buf=io.BytesIO()
                im.convert("RGB").save(buf,"JPEG",quality=91)
                data=buf.getvalue()
        return data if len(data)<=PICTURE else None
    except Exception:return None


def name_of(path):return PurePosixPath(path).name[:80] or "文件"


def now(line):
    """With the time. A card that is not written on any more says since when."""
    return f"{line} · {attachments.local(time.time()):%H:%M}" if line else ""


class Delivery:
    def __init__(self,feishu,inbox,paper):
        """`paper` makes pictures of formulas and a PDF of a long answer (research.py)."""
        self.feishu,self.inbox,self.paper=feishu,inbox,paper

    # --- The card ---

    async def send(self,m,kind,content,part,alone=True):
        """Below its message. `alone`: if that is gone, loosely into the chat."""
        def name(to):return f"{m.key}#{part}|{to}"+(json.dumps(content,ensure_ascii=False) if part=="text" else "")
        if not m.gone:
            try:return await self.feishu.send(m.chat,kind,content,reply_to=m.mid,in_thread=bool(m.thread),once=name(m.mid))
            except Refused as e:
                if not e.gone:raise
                m.gone=True
        if not alone:raise Refused("the message is gone")
        return await self.feishu.send(m.chat,kind,content,once=name(""))

    async def show(self,m,payload,alone=False):
        """Into the card of this message, which is made when it is needed first."""
        if not m.card:
            asked=m.asked
            if not asked:await self.inbox.keep(m,asked=1)
            self.inbox.keep(m,card=await self.send(m,"interactive",payload,"card",alone))
            # Under its name Feishu gives back a card that was made before, with what it said then.
            if not asked:
                m.last=payload
                return
        try:await self.feishu.patch(m.card,payload)
        except OSError:
            m.late=True
            raise
        m.last=payload

    async def status(self,m,words,doing,plain=""):
        """What the card says until the answer is there: the words so far, and below them what the robot is at. `plain` stands in
        for both if Feishu does not take the words."""
        async with m.lock:
            if m.quiet or m.answer and not (m.above or m.stands) or m.key not in self.inbox.open or m.gone and not m.card or m.shown==(words,doing) or m.refused>2 or time.monotonic()<m.pause:return
            if m.above:
                if m.above.key in self.inbox.open:
                    m.wants=doing
                    return
                await self.joins(m)
            known=True
            for said,at in dict.fromkeys(((words,doing),("",plain or doing))):
                try:await self.show(m,cards.card(cards.sheets(said,m.pictures,m.stands)[0],cards.brief(said or at.rpartition("\n")[2]),at))
                except Refused:continue
                except OSError:
                    known=False
                    break
                m.shown,m.failures,m.refused=(words,doing),0,0
                return
            # Later again. Only a card that Feishu itself refuses is given up.
            m.failures+=1
            m.pause=time.monotonic()+min(30,2**m.failures)
            m.refused+=known

    def takes(self,m):
        """It goes on in the card of what was said before it. What is to be written down of that."""
        above,m.above=m.above,None
        if not above.last:return {}  # That went out without a card.
        card,m.last=above.end or (above.card,above.last)
        if card==above.card:m.late,above.late=above.late,False
        m.stands=[e for e in m.last["body"]["elements"] if e.get("element_id") not in (cards.OPENED,cards.NOTES,cards.ENDED)]  # More comes below it.
        return {"card":card,"answer":{**m.answer,"stands":m.stands}}

    async def joins(self,m):
        """It goes on in the card of what was said before it. What stands there is written down with it first. So whatever becomes of it,
        also in the next run, no card is left saying that something is under way."""
        if values:=self.takes(m):await self.inbox.keep(m,**values)

    def below(self,m):
        """What waits to go on in the card of this one."""
        return next((x for x in self.inbox.open.values() if x.above is m),None)

    async def forget(self,m,notes=(),ended=None):
        """Nothing more is said in that card. What stands there stays, and below it how it has ended."""
        await self.inbox.keep(m,answer={**m.answer,"text":None,"notes":list(notes),"ended":DONE if ended is None else ended})
        await self.deliver(m)

    async def leave(self):
        """The robot goes down, and the open cards say so if there is time. Nothing depends on it: the next run goes on with every
        message, also when the power was cut."""
        async def tell(m):
            # What went on after an answer is taken up by the next run, like a message without one.
            text=m.answer["text"] if m.answer and not m.answer.get("goes_on") else CUT if m.typed else ""
            m.refused=9  # No progress after this.
            async with m.lock:
                if m.key in self.inbox.open:await self.feishu.patch(m.card,cards.card(cards.sheets(text,None,m.stands)[0],text or DOWN,"" if text else "🟠 "+DOWN))
        left=[asyncio.create_task(tell(m)) for m in self.inbox.open.values() if m.card and (not m.answer or m.stands and m.answer["text"])]
        if left:
            await asyncio.wait(left,timeout=4)
            for t in left:t.done() and t.exception()

    # --- The reaction that shows that the robot is at it ---

    async def reactions(self,m):
        """Those of this robot, as Feishu knows them."""
        page=await self.feishu.call("GET",f"im/v1/messages/{m.mid}/reactions",params={"reaction_type":"Typing","page_size":50})
        return [x["reaction_id"] for x in page.get("items") or [] if (x.get("operator") or {}).get("operator_id")==self.feishu.app_id]

    def mark(self,m):
        if not m.quiet and not m.marking and m.reaction in ("","?"):m.marking=spawn(self.marked(m))

    async def marked(self,m):
        """Written down before it is made. The answer with its id can get lost."""
        try:
            old=await self.reactions(m) if m.reaction else []
            if not old:await self.inbox.keep(m,reaction="?")
            self.inbox.keep(m,reaction=old[0] if old else await self.feishu.react(m.mid,"Typing"))
        except (OSError,Refused):log.debug("Whether a reaction is there is not known")

    async def unmark(self,m,failed=False):
        try:
            if m.marking:await m.marking
            for i in [m.reaction] if m.reaction not in ("","?") else await self.reactions(m) if m.reaction else []:await self.feishu.unreact(m.mid,i)
            if m.reaction:self.inbox.keep(m,reaction="")
            if failed:await self.feishu.react(m.mid,"CrossMark")
        except Refused:self.inbox.keep(m,reaction="")
        except OSError:self.inbox.marked.append(m)  # After the next connection.

    def tidy(self):
        """Reactions that the last run or the last connection has left."""
        left,self.inbox.marked=self.inbox.marked,[]
        for m in left:spawn(self.unmark(m))

    # --- The answer ---

    def close(self,m,failed=False):
        """Nothing more is to be said to it."""
        self.inbox.close(m)
        for x in (m,*m.also):spawn(self.unmark(x,failed and x is m))

    async def answer(self,m,text,files=(),failed=False,notes=(),ended=None):
        """From now on a break can only delay it. `notes`: what there is to know besides. `ended`: the line below it, none if the
        card is going to be written on."""
        await self.inbox.keep(m,answer={"text":text,"files":list(dict.fromkeys(files)),"also":[x.key for x in m.also],"typed":m.typed,"stands":m.stands,
            "notes":[*m.planned,*notes],"ended":(FAILED if failed else DONE) if ended is None else ended})
        spawn(self.deliver(m,failed))

    async def deliver(self,m,failed=False):
        """Until Feishu has it."""
        while m.above and m.above.key in self.inbox.open:await asyncio.sleep(.2)
        if m.above:await self.joins(m)
        pause=5
        for n in itertools.count():
            linked=self.inbox.linked_up
            async with m.lock:
                try:
                    await self.out(m,strict=n<4)
                    over=True
                except OSError as e:
                    log.warning("An answer waits for the connection to Feishu: %s",type(e).__name__)
                    over=time.time()-m.created/1000>KEPT
                except Exception:
                    log.exception("An answer could not be shown")
                    over=True
                # With its card still in hand: nothing else writes into it between its answer and its end.
                if over:
                    await self.ends(m,failed)
                    break
            await either(pause,linked)
            pause=5 if linked.is_set() else min(60,pause*2)
        if m.late and m.last:spawn(self.last_word(m))

    async def ends(self,m,failed=False):
        """Nothing more is to be said to it. What goes on in its card takes the card over in the same moment, in the file too. So a
        card that says that something is under way belongs to exactly one thing that the next run finds."""
        more=self.below(m)
        if not (more and m.last):return self.close(m,failed)  # Nothing goes on, or the answer went out without a card: then that makes its own.
        async with more.lock:await self.inbox.passes(m,more,self.takes(more) if more.above is m else {})
        for x in (m,*m.also):spawn(self.unmark(x,failed and x is m))
        # The last of several cards was made as a finished one. What still goes on there says so at once, now that the card is its own.
        if more.answer.get("goes_on") and more.answer.get("text") and more.last and cards.finished(more.last):spawn(self.status(more,"",more.wants))

    async def last_word(self,m):
        """Feishu takes the changes of a card in the order in which they arrive, and one that was given up can still arrive after
        the answer, as long as something on the way goes on sending it. TCP waits two minutes at most between two attempts. After
        that the answer is put in once more, and nothing older can follow."""
        for _ in range(10):
            await asyncio.sleep(130)
            if not m.late:return  # Something else goes on in this card.
            try:return await self.feishu.patch(m.card,m.last)
            except (OSError,Refused):pass

    async def carry(self,scope,path,shown=False):
        """Reads and uploads a file: its kind and its key. `shown`: it stands in the text, as a picture or not at all. A Problem
        says why it stays behind."""
        async with UPLOADS:
            try:data=await attachments.read(path,scope=scope)
            except attachments.Problem as e:raise attachments.Problem(f"{name_of(path)}：{e}") from e
            if not data:raise attachments.Problem(name_of(path)+"：文件是空的")
            image=await asyncio.to_thread(picture,data)
            if image:
                try:return "image",await self.feishu.upload(name_of(path),image,"image")
                except Refused:pass  # For example because it is too long.
            if shown:raise attachments.Problem(name_of(path)+"：飞书不能显示这张图")
            try:return "file",await self.feishu.upload(name_of(path),data,"file")
            except Refused as e:raise attachments.Problem(f"{name_of(path)}：飞书没有接收，{e.text}") from e

    async def drawn(self,m,text):
        """The pictures in the text: its formulas and the files that it shows. What cannot be had stays as it was written."""
        async def formulas():
            new=[f for f in cards.formulas(text) if f not in m.pictures]
            found=await self.paper.formulas(new) if new else {}
            async def give(f):m.pictures[f]=await self.feishu.upload("formula.png",found[f],"image")
            await asyncio.gather(*map(give,found),return_exceptions=True)
        async def file(path):
            if path not in m.pictures:m.pictures[path]=(await self.carry(m.scope,path,True))[1]
        for e in await asyncio.gather(formulas(),*map(file,cards.pictures(text)[:3*MANY]),return_exceptions=True):
            if isinstance(e,(OSError,attachments.Problem)):log.info("A picture of an answer is missing: %s",type(e).__name__)
            elif isinstance(e,Exception):log.warning("A picture of an answer is missing",exc_info=e)

    async def out(self,m,strict=True):
        """Everything an answer consists of. Raises OSError when it is not known whether it has arrived. `strict`: also when a file
        could not be brought up."""
        text=m.answer["text"]
        notes,end=cards.noted(m.answer.get("notes") or []),now(m.answer.get("ended",DONE))
        if text is None:return m.card and await self.show(m,cards.card([*m.stands,*notes],cards.brief(cards.said(m.stands)),ended=end))
        shown=cards.pictures(text)
        paths=[p for p in m.answer["files"] if p not in shown]
        async def carry(path):
            if path not in m.parts:m.parts[path]=await self.carry(m.scope,path)
        going={p:asyncio.create_task(carry(p)) for p in paths[:MANY]}
        pictures=asyncio.create_task(self.drawn(m,text))
        await asyncio.wait([pictures,*going.values()],timeout=AT_ONCE)
        if m.refused<3 and not all(t.done() for t in (pictures,*going.values())):
            # Nobody should wait for a picture to read the words.
            try:await self.show(m,cards.card(cards.sheets(text,m.pictures,m.stands)[0],cards.brief(text),"🟢 正在准备图片和附件…"))
            except (OSError,Refused):pass
        await asyncio.wait([pictures],timeout=60)  # They are worth a wait, but not for ever.
        images,files=[],[]
        lost=[name_of(p)+f"：一次最多 {MANY} 份" for p in paths[MANY:]]
        for path,task in going.items():
            try:await task
            except attachments.Problem as e:lost.append(str(e))
            except OSError:
                if strict:raise
                lost.append(name_of(path)+"：上传没有完成")
            else:(images if m.parts[path][0]=="image" else files).append((name_of(path),*m.parts[path]))
        text=text or ("结果见附件。" if images or files else "本次没有可以显示的结果。")
        if lost:text="未能附上："+"；".join(lost)+"。\n\n"+text
        sheets=cards.sheets(text,m.pictures,m.stands)
        long=len(sheets)>cards.MOST
        pdf=long or len(sheets)>1 and cards.formulas(text) and not any(name.endswith(".pdf") for name,*_ in files)
        paper=asyncio.create_task(self.whole(text,m,long)) if pdf else None
        if long:sheets=[*sheets[:cards.MOST-1],cards.sheets("回答太长，完整内容见随后的文件。")[0]]
        if images:
            if len(sheets[-1])+len(images)>100:sheets.append([])
            sheets[-1]+=[cards.picture(key,name) for name,_,key in images]
        if notes and len(sheets[-1])>=100:sheets.append([])
        sheets[-1]+=notes
        failed=[]
        # Something goes on in this card. Then it is never a finished one on the way: the answer stands there with what that is at.
        # That is so for the card of the message, which this answer writes again if a break comes. A card that follows it is made
        # once, and is never made as one that is being written on.
        going="" if end else getattr(self.below(m),"wants","")
        try:await self.lay(m,text,sheets,images,failed,end,going)
        except Refused as e:
            # Not as a card. That of the progress must not go on saying that the robot is at it.
            log.warning("Feishu does not take this answer as a card: %s",e.code)
            files=[*images,*files]
            try:await self.send(m,"text",{"text":text[:30000]},"text")
            except Refused:failed.append("回答")
            if m.card:
                try:await self.show(m,cards.card([*m.stands,*cards.bare("回答没有发出，请重发一次。" if failed else "回答见下方。")],doing=going,ended=end))
                except Refused:pass
        if paper and (made:=await paper):files.append(made)
        for n,(name,kind,key) in enumerate(files):
            try:await self.send(m,kind,{kind+"_key":key},f"file{n}#{name}")
            except Refused:failed.append(name)
        if failed:
            try:await self.send(m,"text",{"text":"这些没有发出："+"、".join(failed)},"text")
            except Refused:log.warning("Feishu takes nothing for this message")

    async def lay(self,m,text,sheets,images,failed,end="",going=""):
        """The first sheet is the card of the message, the others follow it. Below the last one stands how it has ended. `going`:
        what the work is at that goes on in it, if it is one card."""
        m.end=None  # An earlier attempt may have needed more cards than this one.
        try:await self.show(m,cards.card(sheets[0],cards.brief(text),going*(len(sheets)==1),end*(len(sheets)==1)),True)
        except Refused as e:
            log.warning("Feishu does not take this answer as it is formatted: %s",e.code)
            sheets=[[*m.stands,*cards.bare(text),*(cards.picture(key,name) for name,_,key in images)]]
            await self.show(m,cards.card(sheets[0],cards.brief(text),going,end),True)
        for n,sheet in enumerate(sheets[1:],2):
            payload=cards.card(sheet,ended=end*(n==len(sheets)))
            try:m.end=await self.send(m,"interactive",payload,f"card{n}"),payload
            except Refused:
                said="\n\n".join(e["content"] for e in sheet if e["tag"]=="markdown")
                try:await self.send(m,"text",{"text":said or " "},"text")
                except Refused:failed.append(f"回答的第 {n} 部分")

    async def whole(self,text,m,must):
        """All of a long answer as a file: as a PDF, or, if the cards do not show everything (`must`), as it was written."""
        try:name,data="完整回答.pdf",await self.paper.pdf(text)
        except Exception as e:
            log.info("A long answer is no PDF: %s",type(e).__name__)
            if not must:return None
            name,data="完整回答.md",text.encode()
        try:return name,"file",await self.feishu.upload(name,data,"file")
        except Refused:return None
