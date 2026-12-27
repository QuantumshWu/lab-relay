"""What people have written and what has no answer yet. The same rules hold for a stop, a crash and a lost connection.

1. A message is written down as Feishu sent it before anything else happens to it, later with its card, its reaction and
   its finished answer.
2. It is crossed out when its answer is in its card, when its author stops it, or when its card says why there is none.
3. What is not crossed out is taken up again after a start. A finished answer is only sent. Anything else is asked again,
   in the card it already has.
4. After every new connection the robot asks Feishu for what was written while it was away. That goes the same way. A
   conversation counts as complete only up to where this has succeeded.

The messages of one person go in one after the other. Their files are fetched side by side. In a group room.py says which
ones are for the robot.
"""
import asyncio
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
import contextvars
from dataclasses import dataclass, field
import importlib
import itertools
import json
import logging
import os
from pathlib import Path
import sqlite3
import sys
import time
from . import attachments,delivery,feishu_link,learning,live,room

log=logging.getLogger(__name__)
FILE=Path("/opt/data/labtwin-inbox.sqlite3")
HERE=contextvars.ContextVar("labtwin_place",default=None)  # The message that this task lets in.
LOOSE={"image","file","media"}  # Kinds that cannot carry words.
GO=2.5  # What somebody writes within this time after such a message belongs to it.
OLD=3*86400  # An older question is not taken up again.
KEPT=7*86400  # Feishu can send a message again for hours. Its id is known for longer.
TRIES=2  # A message that was under way at two crashes in a row may be the reason for them.
PAGES=20
BOX=STORE=None


class Deleted(ValueError):
    """Feishu does not have this message any more."""


class Store:
    """One file and one thread that writes it, in the order of the calls. Without it messages are still answered."""
    def __init__(self,path):
        self.pool=ThreadPoolExecutor(1,thread_name_prefix="labtwin-inbox")
        self.db=None
        self.pool.submit(self.start,Path(path)).result()

    def start(self,path):
        for old in (False,True):
            try:
                if old:os.replace(path,path.with_suffix(".broken"))
                self.db=sqlite3.connect(path,check_same_thread=False,timeout=10)
                self.db.execute("pragma synchronous=full")
                with self.db:
                    self.db.execute("create table if not exists messages(mid text primary key,chat text not null,created integer not null,"
                        "event text not null,asked integer not null default 0,card text not null default '',reaction text not null default '',answer text not null default '',"
                        "tries integer not null default 0,open integer not null default 1,seen real not null)")
                    if not any(c[1]=="quiet" for c in self.db.execute("pragma table_info(messages)")):  # Before 1.7.7.
                        self.db.execute("alter table messages add column quiet integer not null default 0")
                    self.db.execute("create table if not exists talks(id text primary key,kind text not null,chat text not null,"
                        "type text not null,first integer not null,newest integer not null)")
                    self.db.execute("create table if not exists marks(name text primary key,at integer not null)")
                    self.db.execute("create table if not exists facts(key text primary key,value text not null,seen real not null)")
                    self.db.execute("create table if not exists tasks(id text primary key,note text not null)")  # On the PC.
                    self.db.execute("delete from messages where open=0 and seen<?",(time.time()-KEPT,))
                return
            except Exception:
                self.db=None
                log.exception("The inbox could not be opened")

    def run(self,sql,args):
        try:
            with self.db:return self.db.execute(sql,args).fetchall()
        except Exception:
            log.exception("The inbox could not be used")
            return []

    def do(self,sql,*args):
        return self.pool.submit(self.run,sql,args)


def store():
    global STORE
    if STORE is None:STORE=Store(FILE)
    return STORE


@dataclass(eq=False)
class Row:
    """A message that has no answer yet."""
    mid:str
    chat:str=""
    created:int=0  # Milliseconds, as Feishu counts them.
    event:str=""  # As Feishu has it, first as it came. Empty: taken over from an older version.
    asked:int=0  # Feishu has been asked for a card. It may be there although its id is not known.
    card:str=""
    reaction:str=""
    answer:str=""  # It is finished, and not known to be out.
    tries:int=0
    quiet:int=0  # No person waits for it. Nothing is seen of it before it is finished.
    rounds:int=0  # Attempts to send its answer.
    marking:object=None
    message:object=None  # Its card and answer, as delivery.py keeps them.
    also:list=field(default_factory=list)  # Files that came just before it. They share its answer.
    told:set=field(default_factory=set)  # What the model knows that was said after it.
    looks:int=0
    calls:tuple=()  # The names in it.
    said:str=""
    files:list=field(default_factory=list)  # What came with it, as attachments.block() wants it.
    around:tuple=("","","")  # What the robot puts before all of it, before its words and behind it. A command has nothing.
    meant:bool=False  # It is for the robot, also if it does not name it.
    stale:bool=False  # It stands otherwise than the model has read it,
    unread:bool=False  # and Hermes has not read it either.
    typed:bool=False  # A command. It is never repeated by itself, however its words stand by then.
    watch:object=None  # What sees to it that Hermes does not forget it.

    @property
    def gone(self):return bool(self.message and self.message.gone)  # Its author has taken it back.

    @property
    def had(self):return bool(self.tries or self.asked or self.message and self.message.asked)  # Hermes has been given it before.


@dataclass(eq=False)
class Place:
    """A message on its way in. A line holds what one person has written in one conversation."""
    row:Row
    kind:str
    words:str
    line:list
    again:bool
    thread:str=""
    only:list=None  # It is only read, into this list, and goes nowhere.
    arrived:float=field(default_factory=time.monotonic)
    given:bool=False  # It is for the robot.
    whole:asyncio.Event=field(default_factory=asyncio.Event)  # Hermes has read it, and there is something in it.
    news:object=None  # What was said in the group before it.
    inside:bool=False  # Its turn has come. Nothing gets in before it any more.
    halt:asyncio.Event=field(default_factory=asyncio.Event)  # Its author has stopped it.
    more:asyncio.Event=field(default_factory=asyncio.Event)  # Something follows it.
    gone:asyncio.Event=field(default_factory=asyncio.Event)  # It is in, or away.


# What the next run says in the place of a command that was under way when the robot broke down.
CUT="机器人中途停机，这条指令可能没有执行完，也不会自动重做。请先核对已有的结果，需要的话再发一次。"


async def either(limit,*events):
    """Until one of them is set, or the time is up."""
    tasks=[asyncio.ensure_future(e.wait()) for e in events]
    try:await asyncio.wait(tasks,timeout=limit,return_when=asyncio.FIRST_COMPLETED)
    finally:
        for t in tasks:t.cancel()


def stopping(adapter):
    return bool(getattr(getattr(adapter,"gateway_runner",None),"_draining",False))


def quoted(event):
    """The message that this one answers belongs to its words, whichever way they take to the model. Hermes would only put it to
    the first message of a round."""
    text,event.reply_to_text=getattr(event,"reply_to_text",None),None
    mid=getattr(event,"reply_to_message_id",None) or ""
    return f'<quoted note="这条消息回复的是它。用飞书操作 attachment 能再打开它" message_id="{mid}">\n{attachments.plain(text or "（没有取到内容）")}\n</quoted>\n' if text or mid else ""


def reads(row):
    """A message as the model reads it. Of one that was taken back it reads only that. What others said before it stays."""
    before,head,behind=row.around
    files=[x for r in (*row.also,row) for x in r.files]
    return "\n\n".join(x for x in (before,live.by_gateway(live.BACK) if row.gone else head+attachments.put(row.said,files),behind) if x)


def arrived(event):
    """In the form in which it comes from the connection."""
    import lark_oapi
    from lark_oapi.api.im.v1 import P2ImMessageReceiveV1
    return lark_oapi.JSON.unmarshal(json.dumps(event),P2ImMessageReceiveV1)


def calls(item):
    """The people whom a message of the history names, in the form of one that comes in."""
    return [{"key":x.get("key"),"name":x.get("name"),"id":{"open_id":x.get("id")}} for x in item.get("mentions") or []]


class Box:
    def __init__(self,adapter):
        self.adapter=adapter
        self.open={};self.closed={};self.talks={}
        self.asking={}
        self.back=None
        self.voices=OrderedDict()  # Which robot has sent a message.
        self.records=OrderedDict()  # Forwarded records in words. They never change.
        self.gates={};self.judged={}  # When it was decided last who is to speak in a group.
        self.lines={}
        self.sending=set()
        self.posting=None
        self.linked_up=asyncio.Event()
        self.store=store()
        read=lambda sql:self.store.do(sql).result()
        self.closed=dict(read("select mid,seen from messages where open=0"))
        self.talks={r[0]:list(r[1:]) for r in read("select id,kind,chat,type,first,newest from talks order by newest desc limit 200")}
        self.facts={k:[json.loads(v),seen] for k,v,seen in read("select key,value,seen from facts")}
        self.latest={}  # The newest message of a conversation in this run.
        self.looking={}  # Conversations that are being looked up.
        self.up=dict(read("select name,at from marks")).get("up",0)  # The robot has certainly been connected at this time.
        self.away=0
        # They wait for the first connection.
        self.left=[Row(*r) for r in read("select mid,chat,created,event,asked,card,reaction,answer,tries,quiet from messages where open=1 order by created,rowid")]
        self.open={r.mid:r for r in self.left}
        for r in self.left:
            note,r.unread=json.loads(r.answer or "{}"),True
            r.typed,r.also=note.get("typed",False),[self.open[mid] for mid in note.get("also",()) if mid in self.open]
        joined={x.mid for r in self.left for x in r.also}
        self.left=[r for r in self.left if r.mid not in joined]
        self.marked=[Row(m,reaction=r) for m,r in read("select mid,reaction from messages where open=0 and reaction<>''")]
        self.tasks=[json.loads(r[0]) for r in read("select note from tasks order by rowid")]

    # --- What is written down ---

    async def save(self,sql,*args):
        await asyncio.wrap_future(self.store.do(sql,*args))

    def note(self,data):
        import lark_oapi
        m,s=data.event.message,data.event.sender
        row=Row(m.message_id,getattr(m,"chat_id",None) or "",int(getattr(m,"create_time",None) or time.time()*1000),lark_oapi.JSON.marshal(data))
        self.open[row.mid]=row
        self.meet(getattr(s,"sender_id",None))
        for ident,kind in ((row.chat,"chat"),(getattr(m,"thread_id",None),"thread")):
            if not ident:continue
            self.latest[ident]=max(self.latest.get(ident,0),row.created)
            if ident not in self.talks:
                # Nothing is known of it. It may have begun while the robot was away.
                start=min(self.away or row.created,row.created)
                self.talks[ident]=[kind,row.chat,getattr(m,"chat_type",None) or "p2p",start,start]
                self.keep(ident)
                if self.away:self.search([ident])
            self.reached(ident)
        return row

    def keep(self,ident):
        self.store.do("insert into talks values(?,?,?,?,?,?) on conflict(id) do update set newest=excluded.newest",ident,*self.talks[ident])

    def reached(self,ident):
        """Up to here nothing is missing in this conversation."""
        talk=self.talks[ident]
        if ident not in self.looking and self.latest.get(ident,0)>talk[4]:
            talk[4]=self.latest[ident]
            self.keep(ident)

    def fact(self,key,value):
        self.facts[key]=[value,time.time()]
        self.store.do("insert or replace into facts values(?,?,?)",key,json.dumps(value,ensure_ascii=False),time.time())

    def meet(self,ids):
        """The history of a chat names people by one id only. Hermes needs the other one to find their conversation."""
        who,union=getattr(ids,"open_id",None) or "",getattr(ids,"union_id",None) or ""
        if who and union and self.other(who)!=union:self.fact("union "+who,union)

    def robot(self,who):return bool((self.facts.get("robot "+who) or [0])[0])

    def other(self,who):return self.facts.get("union "+who,[""])[0]

    async def lasting(self,key,ask):
        """The name of a chat or a person. The model is told it at the beginning of a conversation, so it must not come and go
        with a lost answer of Feishu. Known once, it is used at once, and looked up again now and then while nobody waits."""
        value,seen=self.facts.get(key,(None,0))
        if time.time()-seen<(86400 if value else 3600):return value
        async def look():
            found=None
            for pause in (0,.5,2):
                await asyncio.sleep(pause)
                found=await ask()
                if found:break
            if found or not value:self.fact(key,found)
            return found
        task=self.asking.get(key)
        if task is None:
            task=self.asking[key]=live.spawn(look())
            task.add_done_callback(lambda _:self.asking.pop(key,None))
        if value:
            self.facts[key][1]=time.time()
            return value
        await asyncio.wait({task},timeout=8)
        return task.result() if task.done() and not task.cancelled() and not task.exception() else None

    async def models(self):
        """Until the computer with the models is there. Everybody waits together, with one thread."""
        if self.back is None or self.back.done():self.back=live.spawn(asyncio.to_thread(live.await_models))
        await asyncio.shield(self.back)

    async def ask_card(self,row):
        """Written down before it is made. True: there may be one already."""
        if row.asked:return True
        row.asked=1
        await self.save("update messages set asked=1 where mid=?",row.mid)
        return False

    def carded(self,mid,card):
        row=self.open.get(mid)
        if row and row.card!=card:
            row.card=card
            self.store.do("update messages set card=? where mid=?",card,mid)

    async def finished(self,mid,text,files):
        """The answer is written. From now on a break can only delay it."""
        row=self.open.get(mid)
        if row:
            row.answer=json.dumps({"text":text,"files":list(files),"also":[r.mid for r in row.also],"typed":row.typed},ensure_ascii=False)
            self.sending.add(mid)
            await self.save("update messages set answer=? where mid=?",row.answer,mid)

    def waits(self,mid):
        """Nobody knows whether it has arrived."""
        self.sending.discard(mid)
        self.later()

    def once(self,row):
        """A command is never repeated by itself. If the robot breaks down over it, the next run finds this answer to it."""
        row.typed=True
        self.store.do("update messages set answer=? where mid=?",json.dumps({"text":CUT,"files":[],"typed":True},ensure_ascii=False),row.mid)

    def rest(self,mid):
        """A stop of the robot is not the fault of a message."""
        row=self.open.get(mid)
        if row and row.tries:
            row.tries=0
            self.store.do("update messages set tries=0 where mid=?",mid)

    def close(self,mid,failed=False):
        row=self.open.get(mid)
        for r in (row,*row.also) if row else ():
            self.open.pop(r.mid,None)
            self.sending.discard(r.mid)
            self.closed[r.mid]=time.time()
            self.store.do("update messages set open=0,event='',answer='' where mid=?",r.mid)
            live.spawn(self.unmark(r,failed))
            live.let_go(r.mid)

    # --- The reaction that shows that the robot is at it ---

    async def reactions(self,mid):
        """Those of this robot, as Feishu knows them."""
        page=await self.ask("messages/"+mid+"/reactions",reaction_type="Typing",page_size=50)
        return [x["reaction_id"] for x in page.get("items") or [] if (x.get("operator") or {}).get("operator_id")==self.adapter._app_id]

    async def mark(self,row):
        """Written down before it is made. The answer with its id can get lost."""
        try:
            if not row.reaction:
                row.reaction="?"
                await self.save("update messages set reaction='?' where mid=?",row.mid)
            else:
                old=await self.reactions(row.mid)
                if old:return self.marks(row,old[0])
            self.marks(row,await self.adapter._add_reaction(row.mid,"Typing") or "?")
        except Exception:log.debug("Whether a Feishu reaction is there is not known")

    def marks(self,row,reaction):
        row.reaction=reaction
        self.store.do("update messages set reaction=? where mid=?",reaction,row.mid)

    async def unmark(self,row,failed=False):
        try:
            if row.marking:await row.marking
            for pause in (0,2,10,None):
                if not row.reaction:break
                if pause is None:
                    self.marked.append(row)  # After the next connection.
                    break
                await asyncio.sleep(pause)
                try:ids=[row.reaction] if row.reaction!="?" else await self.reactions(row.mid)
                except ValueError:ids=[]  # It may not look.
                except Exception:continue
                if all([await self.adapter._remove_reaction(row.mid,i) for i in ids]):
                    self.marks(row,"")
                    continue
                row.reaction="?"  # It may be gone all the same. Feishu knows.
            if failed:await self.adapter._add_reaction(row.mid,"CrossMark")
        except Exception:log.debug("A Feishu reaction stays as it is")

    # --- The way in ---

    def line_up(self,row,event,again=False):
        """A place behind everything the same person wrote before in this conversation. Nothing here waits, so the order of
        the calls counts."""
        m,s=event.message,event.sender
        key=(row.chat,getattr(getattr(s,"sender_id",None),"open_id",None) or "",getattr(m,"thread_id",None) or "")
        try:words=json.loads(getattr(m,"content",None) or "{}").get("text") or ""
        except (ValueError,AttributeError):words=""
        line=self.lines.setdefault(key,[])
        place=Place(row,getattr(m,"message_type",None) or "",str(words),line,again,key[2])
        at=next((i for i,p in enumerate(line) if not p.inside and p.row.created>row.created),len(line))
        line.insert(at,place)
        for p in line[:at]:p.more.set()
        if line[at+1:]:place.more.set()
        return place

    async def enter(self,data,entry):
        """A message that has just come."""
        mid=data.event.message.message_id
        if mid in self.open or mid in self.closed:return
        row,here=self.note(data),room.of(self,data.event)
        if here and not self.robot(room.author(data.event)):here.later(len(getattr(data.event.message,"content",None) or ""))  # What robots say is read with it.
        row.meant=here is None or here.called(data)
        place=self.line_up(row,data.event) if row.meant else None
        await self.save("insert or ignore into messages(mid,chat,created,event,seen) values(?,?,?,?,?)",row.mid,row.chat,row.created,row.event,time.time())
        await (self.let_in(place,entry) if place else self.overhear(here,row,data,entry))

    async def overhear(self,here,row,data,entry,again=False):
        """Said in a group without a name. It may be for the robot all the same, or the robot has something to say about it."""
        how=await here.hear(data)
        if not how:return self.close(row.mid)
        row.meant=True
        row.quiet=int(how=="join" or self.robot(room.author(data.event)))
        self.store.do("update messages set quiet=? where mid=?",row.quiet,row.mid)
        if again:self.again(row)
        await self.let_in(self.line_up(row,data.event,again),entry)

    def again(self,row):
        """It was on its way to Hermes when the robot stopped. What only waited for a decision was not."""
        row.tries+=1
        self.store.do("update messages set tries=? where mid=?",row.tries,row.mid)

    async def let_in(self,place,entry):
        row=place.row
        HERE.set(place)
        whole=False
        try:
            for pause in (0,3,10,None):
                if pause is None or place.given:
                    place.given=True
                    await self.tell(row,"这条消息没有完整收到，请重发一次。")
                    break
                await asyncio.sleep(pause)
                try:
                    if place.again:
                        await self.look_at(row)
                        if row.gone and not row.asked:break  # Nobody has seen that the robot had it, and nothing was begun for it.
                    await entry(self.adapter,self.copy(row))
                    break
                except Exception:
                    log.exception("A Feishu message could not be taken in")
                    place.again=True  # The adapter has its id by now.
            whole=True
        finally:
            if whole and not place.given:self.close(row.mid)  # Not for the robot, or nothing in it.
            place.line.remove(place)
            place.gone.set()
            for key in [k for k,v in self.lines.items() if v is place.line and not v]:self.lines.pop(key)

    # --- A message counts as it stands in Feishu ---

    async def stands(self,row):
        """Nobody tells the robot when somebody changes a message or takes it back. None: it was taken back. False: nothing has
        changed. Else the event as which it would come now."""
        try:
            with feishu_link.brief():item=(await self.ask("messages/"+row.mid))["items"][0]
        except Deleted:return None
        except (ValueError,LookupError):return False  # The robot may not look. So it counts as it came.
        if item.get("deleted"):return None
        event=json.loads(row.event)
        known=event["event"]["message"]
        if "content" not in known:return await self.rebuild(item,self.talks.get(row.chat,["","","p2p"])[2])  # An older version has left no more than its id.
        # A card is not changed by a person, but by its program, for as long as that runs. It was read when it was finished.
        if not item.get("updated") or item.get("msg_type")=="interactive" or known.get("update_time") and known["update_time"]==item.get("update_time"):return False
        new={"message_type":item.get("msg_type"),"content":(item.get("body") or {}).get("content"),"mentions":calls(item),"update_time":item.get("update_time")}
        def form(m):return room.words(m.get("message_type"),m.get("content"),m.get("mentions") or [],row.mid),list(attachments.resources(m.get("message_type"),m.get("content")))
        if form(new)==form(known):return False
        known.update(new)
        return event

    async def look_at(self,row):
        """How a message stands now, with the files that came just before it. What has changed is written down here. True: the model has
        not read it like that. None: Feishu has not answered about all of it. Then the rest counts as it came."""
        def differs(row):
            m=row.message
            row.stale,m.changed=True,not m.gone and (m.changed or m.seen)
        ours=(row,*row.also)
        now,*files=found=await asyncio.gather(*(asyncio.wait_for(self.stands(r),4) for r in ours),return_exceptions=True)
        m,news=delivery.recall(row),False
        for r in [r for r,x in zip(ours[1:],files) if x is None]:
            row.also.remove(r)
            self.close(r.mid)
            news=True
        if now is None and not m.gone:
            m.gone=news=True
            # What came before it belongs to the words that follow. If there are none yet, it waits for them like at first.
            (left,row.also),heir=(row.also,[]),self.heir(row)
            if left and heir:
                heir.also=[*left,*heir.also]
                differs(heir)
            else:
                for r in left:self.once_more(r)
        elif isinstance(now,dict):
            row.event,row.unread,news=json.dumps(now,ensure_ascii=False),True,True
            await self.save("update messages set event=? where mid=?",row.event,row.mid)
        if news:differs(row)
        return row.stale or (None if any(isinstance(x,BaseException) for x in found) else False)

    def heir(self,row):
        """The next words of the same person here that Hermes has and that have no answer yet."""
        def line(r):return r.chat,r.message.ctx["user_id"],r.message.ctx["thread_id"]
        after=[r for r in self.open.values() if r.created>row.created and r.around[1] and r.message and not r.gone and not r.message.finishing and line(r)==line(row)]
        return min(after,key=lambda r:r.created,default=None)

    async def renew(self,messages):
        """What has changed about the messages of a round is a new word of their author. They are read anew, with their files, and
        take their own places there."""
        rows=[r for r in (self.open.get(m.mid) for m in messages) if r and r.around[1] and (r.stale or not r.gone)]
        async def each(step,rows):
            for x in await asyncio.gather(*map(step,rows),return_exceptions=True):
                if isinstance(x,Exception):log.error("A message could not be read anew",exc_info=x)
        async def anew(row):
            m=row.message
            for r in (*row.also,row):
                if r.unread and not r.gone:await self.read(r)
            m.text=m.event.text=reads(row)  # Also if it is asked once more.
            row.stale=m.seen=False
        await each(self.look_at,rows)
        await each(anew,[r for r in rows if r.stale])

    def copy(self,row):
        """For Hermes, which writes into what it is given. Of a message that was taken back it gets no word."""
        event=json.loads(row.event)
        m=event["event"]["message"]
        if "content" not in m:raise ValueError("No more than the id of this message is known")
        if row.gone:m.update(message_type="text",content=json.dumps({"text":live.BACK}),mentions=[],parent_id=None,root_id=None)
        data=arrived(event)
        data.event.message._labtwin_meant=row.meant
        return data

    async def read(self,row):
        """As Hermes reads it. It goes nowhere from there."""
        place=Place(row,"","",[],True,only=[])
        async def enter():
            HERE.set(place)
            await type(self.adapter)._labtwin_entry(self.adapter,self.copy(row))
        await asyncio.create_task(enter())
        row.said,row.files,row.unread="",[],False
        for event in place.only:row.said,row.files=attachments.plain(event.text or "").strip(),await attachments.take_in(self.adapter,event)

    def meant(self,place,m,sender,is_bot):
        """It is for the robot. What only needs Feishu starts now, all at the same time."""
        if getattr(m,"chat_type","")=="group" and not self.adapter._mentions_self(m):return
        row=place.row
        attachments.fetch_ahead(self.adapter,m)
        if place.only is not None:return
        if row.reaction in ("","?") and not row.marking and not row.quiet:row.marking=live.spawn(self.mark(row))
        live.spawn(self.adapter.get_chat_info(row.chat))
        if getattr(m,"chat_type","")=="group":
            place.news=live.spawn(room.at(self,row.chat,place.thread).news(getattr(sender,"open_id",None) or "",row))
        live.spawn(self.adapter._resolve_sender_profile(sender,is_bot=is_bot))

    async def front(self,place):
        """Until Hermes is ready, what came before is known, and all of it has gone in."""
        await self.ready()
        for looked in [self.looking[i] for i in {place.row.chat,place.thread} if i in self.looking]:await either(10,looked,place.halt)
        while place.line[0] is not place and not place.halt.is_set():await either(None,place.line[0].gone,place.halt)
        place.inside=True

    async def follower(self,place):
        """The message that takes the files of this one with it. What comes next can turn out to be empty, such as a sticker,
        not arrive at all, or be taken back by now. Only one that is whole can take them."""
        while not place.halt.is_set():
            after=next((p for p in place.line[1:] if not p.row.gone),None)
            if after:
                await either(None,place.halt,after.whole,after.gone)
                if after.whole.is_set() and not after.row.gone:return None if place.halt.is_set() or live.command(after.words) else after
                continue
            left=GO-(time.monotonic()-place.arrived)
            if left<=0:return None
            place.more.clear()
            await either(left,place.halt,place.more)

    async def hand(self,place,event):
        """It is complete. Its files go to the workspace at once, the message itself follows the ones before it."""
        row,line,adapter,told=place.row,place.line,self.adapter,None
        if place.only is not None:return place.only.append(event)
        place.given=row.meant=True
        event._labtwin_row=row
        event.text=attachments.plain(event.text or "").strip()
        # Another robot asks like any member, but it does not steer the program and approves nothing.
        if live.command(event.text) and self.robot(getattr(event.source,"user_id",None) or ""):return self.close(row.mid)
        place.whole.set()
        stop=not event.media_urls and live.stops(event.text)
        if stop:
            before=line[:line.index(place)]
            for p in before:p.halt.set()
            await self.ready()
            goes_on=live.mine(adapter,event) or live.addressed(adapter,event) and live.at_work(delivery.message(event).ctx)
            if before and not goes_on:return await self.tell(row,"已取消，前面的没有执行。")
            # Nothing is left here that could be ended. What it has begun elsewhere may go on, such as the scan of an instrument.
            # That is for the model, like any other word.
            if not goes_on:stop,event.text=False,"stop"
        if not stop:
            row.said,row.files,row.stale,row.unread=event.text,await attachments.take_in(adapter,event),False,False
            await self.front(place)
            # In a group the next one may be meant for others. What has a card already gets its answer there.
            if place.kind in LOOSE and getattr(event.source,"chat_type","")=="dm" and not row.asked:
                after=await self.follower(place)
                if after:
                    after.row.also,row.also=[*after.row.also,*row.also,row],[]
                    return
            if place.halt.is_set():return await self.tell(row,"已取消，没有执行。")
            if not live.command(event.text):
                # A conversation goes on for weeks. Without it nobody knows which day "tomorrow" is.
                head=f"<sent>当地时间 {learning.stamp(row.created/1000)}（UTC{learning.local(row.created/1000):%z}）</sent>\n"+quoted(event)
                before,behind="",await room.at(self,row.chat,place.thread).own(row) if row.quiet else ""
                if place.news:
                    try:
                        said,told=await place.news
                        before=said()
                    except Exception:log.warning("What was said in the group before is missing")
                row.around=before,head,behind
            event.text=reads(row)
        if live.command(event.text):self.once(row)
        HERE.set(None)
        await self.go(event)
        if told:told()

    async def go(self,event):
        """Hermes answers an id only once. What is asked again gets a new name there."""
        row=self.open.get(event.message_id)
        if row and row.had or getattr(event,"_labtwin_asked",False):event.edit_revision=f"again-{time.time_ns()}"
        event._labtwin_asked=True
        await live.go_in(self.adapter,event)
        if row:
            if row.watch:row.watch.cancel()
            row.watch=live.spawn(self.watching(row))

    async def ready(self):
        """While Hermes starts or stops, it only puts messages aside."""
        while True:
            runner=getattr(self.adapter,"gateway_runner",None)
            if not (getattr(runner,"_startup_restore_in_progress",False) or getattr(runner,"_draining",False)):return
            await asyncio.sleep(.2)

    async def watching(self,row):
        """Hermes can put a message aside without a word, and it answers a command without a turn."""
        idle=0
        while row.mid in self.open and idle<2:
            await asyncio.sleep(8)
            if stopping(self.adapter):return
            idle=0 if row.answer or delivery.holds(row.mid) or delivery.busy(row.chat) else idle+1
        if row.mid in self.open:log.info("Hermes has ended a Feishu message without an answer of the model")
        self.close(row.mid)

    async def tell(self,row,text):
        if row.quiet:return self.close(row.mid)  # Nobody waits for it.
        await delivery.render(self.adapter,delivery.recall(row),text,[])

    # --- After a break ---

    def linked(self):
        """At every new connection, before the first event that comes through it."""
        self.away=max([self.up,*(talk[4] for talk in self.talks.values())])
        self.search(self.talks)
        self.up=int(time.time()*1000)
        self.store.do("insert or replace into marks values('up',?)",self.up)
        tasks,self.tasks=self.tasks,[]
        for note in tasks:live.recover(self,note)
        left,self.left=self.left,[]
        if left:log.info("Feishu inbox: %d messages have no answer yet",len(left))
        for row in left:self.resume(row)
        marked,self.marked=self.marked,[]
        for row in marked:live.spawn(self.unmark(row))
        self.linked_up.set()
        self.later()
        for ident,(kind,chat,sort,_,newest) in list(self.talks.items()):
            if sort=="group" and newest/1000>(self.facts.get("learned "+ident) or [0])[0]:room.at(self,chat,ident if kind=="thread" else "").later()

    def resume(self,row):
        if row.mid not in self.open or row.answer:return
        if row.tries>=TRIES:return live.spawn(self.tell(row,"处理这条消息时，机器人多次意外中断，所以没有继续。可以把任务拆小，再发一次。"))
        if time.time()-row.created/1000>OLD:
            return live.spawn(self.tell(row,"机器人停机太久，这条没有继续。需要的话请重发一次。")) if row.asked else self.close(row.mid)
        self.once_more(row,True)

    def once_more(self,row,broken=False):
        """It goes in again as it stands then, in the card that it has. What has got one is for the robot."""
        if row.watch:row.watch.cancel()  # Hermes does not have it any more.
        entry,row.meant=type(self.adapter)._labtwin_entry,row.meant or bool(row.asked)
        try:data=arrived(json.loads(row.event))
        except Exception:
            log.exception("A stored Feishu message could not be read")
            return self.close(row.mid)
        here=room.of(self,data.event) if getattr(data.event.message,"content",None) is not None else None
        row.meant=row.meant or here is None or here.called(data)
        if not row.meant:return live.spawn(self.overhear(here,row,data,entry,True))
        if broken:self.again(row)
        live.spawn(self.let_in(self.line_up(row,data.event,True),entry))

    async def ask(self,uri,**queries):
        """A question to Feishu with the rights of the robot."""
        content=await self.adapter._tenant_get_raw("/open-apis/im/v1/"+uri,queries=[(k,str(v)) for k,v in queries.items() if v])
        answer=json.loads(content or b"{}")
        code=answer.get("code")
        if code in (None,99991400,230020):raise ConnectionError("Feishu is busy")
        if code:raise (Deleted if code==230110 else ValueError)(f"Feishu answered {code}")
        return answer.get("data") or {}

    async def says(self,mid):
        """The words of one message, wherever it is asked for."""
        return await room.told(self,(await self.ask("messages/"+mid,card_msg_content_type="user_card_content"))["items"])

    async def record(self,mid):
        """The words of a forwarded record. The talk of a group is read again and again."""
        if mid not in self.records:
            try:self.records[mid]=await self.says(mid)
            except Exception as exc:
                log.warning("A forwarded record cannot be read: %s",type(exc).__name__)
                return f"[{room.KINDS['merge_forward']} {mid}]"
            while len(self.records)>64:self.records.popitem(last=False)
        return self.records[mid]

    async def rebuild(self,item,kind):
        """The event as which a message of the history would have come."""
        who=(item.get("sender") or {}).get("id") or ""
        if not self.other(who):
            try:
                from lark_oapi.api.contact.v3 import GetUserRequest
                r=await self.adapter._run_blocking(self.adapter._client.contact.v3.user.get,GetUserRequest.builder().user_id(who).user_id_type("open_id").build())
                self.meet(r.data.user)
            except Exception:log.warning("The author of an earlier Feishu message is only known by one id")
        return {"schema":"2.0","header":{"event_type":"im.message.receive_v1","create_time":item.get("create_time")},"event":{
            "sender":{"sender_type":"user","tenant_key":(item.get("sender") or {}).get("tenant_key") or "",
                      "sender_id":{"open_id":who,"union_id":self.other(who) or None}},
            "message":{"message_id":item.get("message_id"),"root_id":item.get("root_id"),"parent_id":item.get("parent_id"),
                       "thread_id":item.get("thread_id"),"create_time":item.get("create_time"),"update_time":item.get("update_time"),
                       "chat_id":item.get("chat_id"),"chat_type":kind,"message_type":item.get("msg_type"),
                       "content":(item.get("body") or {}).get("content") or "{}","mentions":calls(item)}}}

    def search(self,idents):
        """What Feishu has of the time without a connection. Messages that are known are passed over."""
        places=asyncio.Semaphore(4)
        for ident in list(idents):
            if ident in self.looking:self.looking[ident].set()
            self.looking[ident]=done=asyncio.Event()
            live.spawn(self.look(ident,list(self.talks[ident]),done,places))

    async def look(self,ident,talk,done,places):
        kind,_,sort,first,newest=talk
        begin=int(max(first,newest-60_000,(time.time()-OLD)*1000))
        for pause in itertools.chain((0,1,3,10,30),itertools.repeat(60)):
            await asyncio.sleep(pause)
            if self.looking.get(ident) is not done:return  # There has been another break. It looks from the same point.
            try:
                async with places:found=await self.history(kind,ident,begin)
                break
            except ValueError as e:
                log.warning("Feishu inbox: a conversation cannot be looked up: %s",e)
                found=[]
                break
            except Exception as e:
                if not pause:log.info("Feishu inbox: a conversation is looked up again, %s",type(e).__name__)
        missed=[x for x in reversed(found) if int(x.get("create_time") or 0)>=begin and not x.get("deleted")
                and (x.get("sender") or {}).get("sender_type")=="user" and x.get("message_id") not in self.open and x.get("message_id") not in self.closed]
        entry=type(self.adapter)._labtwin_entry
        for x in missed:
            try:live.spawn(self.enter(arrived(await self.rebuild(x,sort)),entry))
            except Exception:log.exception("An earlier Feishu message could not be read")
        await asyncio.sleep(0)  # They are in line now.
        if missed:log.info("Feishu inbox: %d messages came while there was no connection",len(missed))
        if self.looking.get(ident) is done:
            self.looking.pop(ident)
            self.reached(ident)
        done.set()

    async def history(self,kind,ident,begin,pages=PAGES,before=0,**more):
        """What Feishu has since then, the newest first. `before`: 40 messages older than that are enough."""
        found=[];token=""
        for _ in range(pages):
            page=await self.ask("messages",container_id_type=kind,container_id=ident,sort_type="ByCreateTimeDesc",page_size=50,page_token=token,
                start_time=begin//1000 if kind=="chat" else "",**more)  # Feishu refuses a time for a thread.
            rows=page.get("items") or []
            found+=rows
            token=page.get("page_token") or ""
            if not rows or not page.get("has_more") or not token or int(rows[-1].get("create_time") or 0)<begin or \
                    before and sum(int(x.get("create_time") or 0)<before for x in found)>=room.LINES:break
        return found

    def later(self):
        """Finished answers that are not out yet, for want of a connection, are sent as soon as there is one."""
        if (self.posting is None or self.posting.done()) and any(r.answer and r.mid not in self.sending for r in self.open.values()):
            self.posting=live.spawn(self.post())

    async def post(self):
        pause=5
        while not stopping(self.adapter):
            self.linked_up.clear()
            waiting=[r for r in self.open.values() if r.answer and r.mid not in self.sending]
            if not waiting:return
            for row in waiting:
                if time.time()-row.created/1000>KEPT:self.close(row.mid);continue
                note=json.loads(row.answer)
                if row.quiet and delivery.holds(row.mid):continue  # Its turn is still at something else.
                if not row.message:self.prove(row)
                m,row.looks=delivery.recall(row),0
                changed=not row.typed and await self.look_at(row)
                said=None if changed is None or changed and delivery.holds(row.mid) else changed or await delivery.anew(m,note["text"],note["files"])
                if said is None:continue  # Feishu cannot be reached, or its turn is not over yet.
                if said:
                    # It stands otherwise now, or nobody waits for it and others have spoken since. The model has another look at all of it.
                    row.answer="";row.told.clear();m.again=True
                    await self.save("update messages set answer='' where mid=?",row.mid)
                    also,row.also=row.also,[]
                    for r in (*also,row):self.once_more(r)
                    continue
                await delivery.render(self.adapter,m,note["text"],note["files"])
                if row.mid not in self.open:pause=5
            await either(pause,self.linked_up)
            pause=5 if self.linked_up.is_set() else min(60,pause*2)

    def prove(self,row):
        """Who may do what is only known from a message. The files of an answer are read with the rights of its author."""
        try:
            event=self.copy(row).event
            self.adapter._admit(event.sender,event.message)
        except Exception:log.warning("The author of a waiting answer could not be checked")


def box(adapter=None):
    """There is one robot in this process. After a long break Hermes builds its adapter anew."""
    global BOX
    if adapter is not None:
        if BOX is None:BOX=Box(adapter)
        BOX.adapter=adapter
    return BOX


def release(records):
    """Work of a person that the last run left. Hermes would lock the conversation and ask for a command. The inbox asks the
    question again instead, also one that an older version has left."""
    for r in records:
        native=(r.get("payload") or {}).get("native_text_v1") or {}
        src=native.get("source") or {}
        mid,chat=str((native.get("event") or {}).get("message_id") or ""),str(src.get("chat_id") or "")
        if src.get("platform")!="feishu" or not mid.startswith("om_") or not chat:continue
        now=int(time.time()*1000)
        stub={"event":{"sender":{"sender_id":{"open_id":src.get("user_id")}},"message":{"message_id":mid,"chat_id":chat,"thread_id":src.get("thread_id")}}}
        store().do("insert or ignore into talks values(?,?,?,?,?,?)",chat,"chat",chat,"p2p" if src.get("chat_type") in ("dm","p2p","") else "group",now,now)
        store().do("insert or ignore into messages(mid,chat,created,event,seen) values(?,?,?,?,?)",mid,chat,now,json.dumps(stub),time.time()).result()


def unlock():
    """The last run has marked the conversations it was at. Only one Hermes works on this folder, so nobody holds these marks
    any more. After a restart of the PC Hermes cannot tell, and would wait five minutes for each."""
    for table in ("session_turn_leases","compression_locks"):
        try:
            db=sqlite3.connect(FILE.with_name("state.db"),timeout=10)
            try:
                with db:db.execute("delete from "+table)
            finally:db.close()
        except sqlite3.Error:log.warning("Marks of the last run stay in %s",table)


def install_recovery():
    """Hermes has rules of its own for work that a restart cuts off: it locks the conversation, lets the model go on without
    a question, or tells people to send everything again. Here only the inbox decides."""
    from agent import turn_failure_copy
    from gateway import session_authority,session_ingress,session_settlement_recovery,session_unattended_unknown as lost
    from gateway.run_startup import GatewayStartupMixin as start
    original=lost.settle_recovered_unattended
    if getattr(original,"_labtwin",False):return
    text="机器人停机，这一轮在这里中断，没有做完。"
    turn_failure_copy.AUTOMATION_INTERRUPTED_NOTICE=text
    session_settlement_recovery.RESTART_INTERRUPT_NOTICE=session_settlement_recovery.SHUTDOWN_INTERRUPT_NOTICE=text
    lost.is_unattended=lambda row:True
    session_ingress.pause_notice=lambda authority,ref,reason:None  # The card of a message says how it stands.
    def settle(persistence,epoch):
        unlock()
        try:
            work=persistence.admissions
            waiting=[r for sid in work.pending_targets(statuses=frozenset({"queued"})) for r in work.list(session_id=sid) if r.status=="queued"]
            release([session_authority.admission_row(r) for r in (*work.list_unknown(),*waiting)])
            for r in waiting:work.cancel(epoch=epoch,admission_id=r.admission_id)
        except Exception:log.exception("Unfinished work of the last run could not be handed over")
        return original(persistence,epoch)
    settle._labtwin=True
    lost.settle_recovered_unattended=settle
    start._schedule_resume_pending_sessions=lambda self,platform=None:0
    finish=start._finish_startup_restore
    async def ready(self):
        # The mark of a restart would put a note before the next question. The inbox has one of its own.
        try:
            for key,entry in list(self.session_store._entries.items()):
                if getattr(entry,"resume_pending",False):self.session_store.clear_resume_pending(key)
        except Exception:log.warning("The marks of the last restart stay")
        await finish(self)
    start._finish_startup_restore=ready


def install(cls):
    if getattr(cls,"_labtwin_entry",None):return
    entry=cls._handle_message_event_data
    duplicate,process,dispatch,up=cls._is_duplicate,cls._process_inbound_message,cls._dispatch_inbound_event,cls._ws_link_up
    info,lookup=cls.get_chat_info,cls._lookup_sender_name

    # An emoji below an answer is no message. Hermes would make a question of it, and one more of taking it away.
    cls._on_reaction_event=lambda self,kind,data:None

    async def chat(self,chat_id):
        async def ask():
            self._chat_info_cache.pop(chat_id,None)
            found=await info(self,chat_id)
            return found if "raw_mode" in found else None  # Without an answer Hermes makes something up.
        return dict(await box(self).lasting("chat "+chat_id,ask) or {"chat_id":chat_id,"name":chat_id,"type":"dm"})

    async def name(self,who,*,is_bot=False):
        who=(who or "").strip()
        robot=is_bot or box(self).robot(who)
        async def ask():
            found=await lookup(self,who,is_bot=robot)
            return found+"（机器人）" if found and robot else found
        return await box(self).lasting("name "+who,ask) if who else None

    async def arrive(self,data):
        event=getattr(data,"event",None)
        if getattr(getattr(event,"message",None),"message_id",None) and getattr(event,"sender",None) and \
                room.welcome(box(self),event):await box(self).enter(data,entry)

    async def known(self,mid):
        place=HERE.get()
        return False if place and place.again else await duplicate(self,mid)

    async def take(self,**kw):
        place=HERE.get()
        room.bare(kw["message"])
        # A card changes while its answer is written. Hermes would go on taking the pictures it had when somebody quoted it first.
        for k in ("parent_id","upper_message_id","root_id"):self._parent_message_cache.pop(getattr(kw["message"],k,None),None)
        if place:
            place.row.calls=tuple(x.name for x in getattr(kw["message"],"mentions",None) or [] if getattr(x,"name",None))
            box(self).meant(place,kw["message"],kw["sender_id"],kw.get("is_bot",False))
        if getattr(kw["message"],"message_type","")=="interactive":
            # The event only has a summary of a card. By its id Feishu gives all of it.
            try:
                item=(await box(self).ask("messages/"+kw["message_id"],card_msg_content_type="user_card_content"))["items"][0]
                kw["message"].content=item["body"]["content"] or kw["message"].content
            except Exception:log.warning("A forwarded card is only known in short")
        await process(self,**kw)

    async def quote(self,mid):
        """What a message answers is read like everything else that was said, and as it stands now."""
        try:return await box(self).says(mid) or None
        except Exception as exc:
            log.warning("A quoted message cannot be read: %s",type(exc).__name__)
            return None

    async def on(self,event):
        place=HERE.get()
        await (box(self).hand(place,event) if place else dispatch(self,event))

    def link_up(self,client):
        up(self,client)
        if self._ws_client is client:box(self).linked()

    cls._labtwin_entry=staticmethod(entry)
    cls._mentions_self=lambda self,m:getattr(m,"_labtwin_meant",False) or room.named(self,m)
    cls._handle_message_event_data=arrive
    cls._is_duplicate=known
    cls._process_inbound_message=take
    cls._fetch_message_text=quote
    forwarded=getattr(sys.modules.get(cls.__module__),"__package__",None)
    if forwarded:importlib.import_module(".adapter_merge_forward",forwarded).fetch_merge_forward_text=lambda adapter,mid:box(adapter).record(mid)
    cls._dispatch_inbound_event=on
    cls._ws_link_up=link_up
    cls.get_chat_info=chat
    cls._lookup_sender_name=name
