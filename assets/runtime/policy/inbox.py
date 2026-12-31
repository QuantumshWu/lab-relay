"""What people have written and what has no answer yet. The same rules hold for a stop, a crash and a lost connection.

1. A message is written down as Feishu sent it before anything else happens to it, later with its card, its reaction and
   its finished answer.
2. It is crossed out when its answer is in its card, when its author stops it, or when its card says why there is none.
3. What is not crossed out is taken up again after a start. A finished answer is only sent. Anything else is asked again,
   in the card it already has.
4. After every new connection the robot asks Feishu for what was written while it was away. That goes the same way. A
   conversation counts as complete only up to where this has succeeded.
"""
import asyncio
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass,field
import hashlib
import itertools
import json
import logging
import os
from pathlib import Path
import sqlite3
import time
from feishu import Refused

log=logging.getLogger(__name__)
FILE=Path("/opt/data/labtwin-inbox.sqlite3")
OLD=3*86400  # An older question is not taken up again.
KEPT=7*86400  # Feishu can send a message again for hours. Its id is known for longer.
PAGES=20
TASKS=set()
# What the next run says in the place of a command that was under way when the robot broke down.
CUT="机器人中途停机，这条指令可能没有执行完，也不会自动重做。请先核对已有的结果，需要的话再发一次。"
# The line below a finished card (cards.py): it has its answer, or it has none.
DONE="⚪ 已结束"
FAILED="🔴 没有完成"


def spawn(coro):
    """It goes on for itself."""
    task=asyncio.get_running_loop().create_task(coro)
    TASKS.add(task)
    def over(task):
        TASKS.discard(task)
        if not task.cancelled() and task.exception():log.error("Something in the background did not finish",exc_info=task.exception())
    task.add_done_callback(over)
    return task


async def either(limit,*events):
    """Until one of them is set, or the time is up."""
    tasks=[asyncio.ensure_future(e.wait()) for e in events]
    try:await asyncio.wait(tasks,timeout=limit,return_when=asyncio.FIRST_COMPLETED)
    finally:
        for t in tasks:t.cancel()


def database(path,tables):
    """The robot has to answer whatever is wrong with its files. A broken one is put aside, and a new one begun. If it cannot be
    used for another reason, such as a full disk, it stays as it is, and this run keeps in memory what is new."""
    for where in (path,path,":memory:"):
        db=None
        try:
            db=sqlite3.connect(where,check_same_thread=False,timeout=10)
            db.execute("pragma synchronous=full")
            broken=db.execute("pragma quick_check(1)").fetchone()[0]!="ok"
            if not broken:
                with db:tables(db)
                return db
        except sqlite3.Error as e:
            broken=getattr(e,"sqlite_errorcode",0)&255 in (sqlite3.SQLITE_CORRUPT,sqlite3.SQLITE_NOTADB)
            log.error("%s cannot be used: %s",path.name,e)
        if db:db.close()
        if broken:
            log.error("%s is broken. A new one is begun",path.name)
            os.replace(path,path.with_suffix(".broken"))


class Store:
    """One file and one thread that writes it, in the order of the calls."""
    def __init__(self,path):
        self.pool=ThreadPoolExecutor(1,thread_name_prefix="labtwin-inbox")
        self.db=self.pool.submit(database,Path(path),self.tables).result()

    def tables(self,db):
        db.execute("create table if not exists messages(mid text primary key,chat text not null,created integer not null,"
            "event text not null,asked integer not null default 0,card text not null default '',reaction text not null default '',answer text not null default '',"
            "tries integer not null default 0,open integer not null default 1,seen real not null,quiet integer not null default 0)")
        there={c[1] for c in db.execute("pragma table_info(messages)")}
        for new in {"quiet","n"}-there:db.execute(f"alter table messages add column {new} integer not null default 0")  # Before 1.7.7, before 2.0.
        db.execute("drop table if exists tasks")
        db.execute("create table if not exists talks(id text primary key,kind text not null,chat text not null,"
            "type text not null,first integer not null,newest integer not null)")
        db.execute("create table if not exists marks(name text primary key,at integer not null)")
        db.execute("create table if not exists facts(key text primary key,value text not null,seen real not null)")
        # With autoincrement a number is never given again. The run of one that is over may still be under way.
        db.execute("create table if not exists schedules(id integer primary key autoincrement,scope text not null,event text not null,text text not null,"
            "at text not null,repeat text not null,next integer not null)")
        db.execute("delete from messages where open=0 and seen<?",(time.time()-KEPT,))

    def run(self,sql,args):
        try:
            with self.db:return self.db.execute(sql,args).fetchall()
        except Exception:
            log.exception("The inbox could not be used")
            return []

    def do(self,sql,*args):
        return self.pool.submit(self.run,sql,args)

    def all(self,steps):
        """Several changes, each a line and what it is given. They are in the file together or not at all."""
        def run():
            try:
                with self.db:
                    for sql,args in steps:self.db.execute(sql,args)
            except Exception:log.exception("The inbox could not be used")
        return self.pool.submit(run)


@dataclass(eq=False)
class Message:
    """What somebody wrote, and what becomes of it."""
    key:str  # Its id in Feishu. What the robot says to it besides its answer has a line of its own, with something behind a #.
    chat:str=""
    created:int=0  # Milliseconds, as Feishu counts them.
    event:dict=field(default_factory=dict)  # As Feishu has it, sender and message.
    n:int=0  # The number by which the brain knows it.
    asked:int=0  # Feishu has been asked for a card. It may be there although its id is not known.
    card:str=""
    reaction:str=""
    answer:dict|None=None  # It is finished, and not known to be out.
    tries:int=0  # So often it was given to the brain and has no answer because something broke down.
    quiet:int=0  # No person waits for it. Nothing is seen of it before there is something to say.
    # Not written down. What it says (talk.py):
    typed:bool=False  # A command. It is never repeated by itself.
    also:list=field(default_factory=list)  # Files and other things without words that came just before it. They share its answer.
    ready:object=None  # The task that reads it.
    name:str=""  # Of its author.
    said:str=""  # Its words,
    quote:str=""  # the message that it answers,
    calls:str=""  # the people whom it names,
    own:list=field(default_factory=list)  # and what came with it.
    files:list=field(default_factory=list)  # The same, with what came with the message that it answers.
    lines:list|None=None  # The talk in the group as it stood when this was read (room.py). What of it is new to the brain:
    before:str=""
    after:str=""
    now:dict|None=None  # The card of another robot, as Feishu had it when somebody looked last (room.py).
    seen:bool=False  # The brain has read it.
    again:bool=False  # It was under way when something broke down.
    told:bool=False  # Something was said to it already, besides its answer.
    aside:str=""  # What the brain wrote about it in the middle of a turn that began with another one.
    gone:bool=False  # It is not there any more, so nothing can stand below it.
    # Its card (delivery.py):
    started:float=field(default_factory=time.monotonic)
    lock:asyncio.Lock=field(default_factory=asyncio.Lock)
    marking:object=None
    shown:tuple=()
    last:dict|None=None  # What Feishu has taken last for it.
    end:tuple|None=None  # The last card, if the answer needs several: its id and what it shows.
    late:bool=False  # A change was given up, and nobody knows whether it still arrives.
    above:object=None  # It goes on in the card of this one, as soon as that is out.
    heir:object=None  # What was made last to go on in its card. That has the card, or gets it, with all that has come to stand in it.
    wants:str=""  # What it has to say there about how things stand. That one's answer goes out with it, so the card is never without it.
    stands:list=field(default_factory=list)  # What stands in that card, and stays.
    refused:int=0
    failures:int=0
    pause:float=0
    pictures:dict=field(default_factory=dict)  # The keys of what is shown in it,
    parts:dict=field(default_factory=dict)  # and of the files that go with it.

    @property
    def mid(self):return self.key.partition("#")[0]
    @property
    def raw(self):return self.event["message"]
    @property
    def thread(self):return self.raw.get("thread_id") or ""
    @property
    def group(self):return self.raw.get("chat_type")!="p2p"
    @property
    def who(self):return author(self.event)
    @property
    def due(self):
        """The schedule by which it has come (schedules.py): its number, the time that was meant, its rule."""
        return self.raw.get("due")
    @property
    def planned(self):
        """The same for its card, in a line."""
        return [f"定时 {self.due['id']}：{self.due['repeat'] or '一次'}"] if self.due and self.answer is None else []
    @property
    def scope(self):
        """The folder of its conversation: one for every person, chat and topic. The empty last field keeps the folders of
        earlier versions."""
        return hashlib.sha256(json.dumps([self.who,self.chat,self.thread,""],ensure_ascii=False,separators=(",",":")).encode()).hexdigest()


def author(event):return ((event.get("sender") or {}).get("sender_id") or {}).get("open_id") or ""


class Inbox:
    def __init__(self,feishu,take,path=FILE):
        """`take` gets every message that is found in the history."""
        self.feishu,self.take=feishu,take
        self.store=Store(path)
        read=lambda sql:self.store.do(sql).result()
        self.closed=dict(read("select mid,seen from messages where open=0"))
        self.talks={r[0]:list(r[1:]) for r in read("select id,kind,chat,type,first,newest from talks order by newest desc limit 200")}
        self.facts={k:json.loads(v) for k,v in read("select key,value from facts")}
        marks=dict(read("select name,at from marks"))
        self.up=marks.get("up",0)  # The robot has certainly been connected at this time.
        self.n=marks.get("n",0)
        self.away=0
        self.latest={}  # The newest message of a conversation in this run.
        self.looking={}  # Conversations that are being looked up.
        self.linked_up=asyncio.Event()
        self.open={}
        for *row,event,answer in read("select mid,chat,created,n,asked,card,reaction,tries,quiet,event,answer from messages where open=1 order by created,rowid"):
            try:
                event=json.loads(event)
                m=Message(*row[:3],event.get("event",event),*row[3:7],json.loads(answer or "null"),*row[7:])
                m.typed,m.stands=bool((m.answer or {}).get("typed")),(m.answer or {}).get("stands") or []
                m.raw["message_id"],m.who
            except (ValueError,LookupError,TypeError,AttributeError):
                self.store.do("update messages set open=0,event='',answer='' where mid=?",row[0])
                continue
            m.n=m.n or self.number()
            self.open[m.key]=m
        for m in list(self.open.values()):m.also=[self.open[k] for k in (m.answer or {}).get("also",()) if k in self.open]
        self.marked=[Message(k,reaction=r) for k,r in read("select mid,reaction from messages where open=0 and reaction<>''")]

    # --- What is written down ---

    def number(self):
        self.n+=1
        self.store.do("insert or replace into marks values('n',?)",self.n)
        return self.n

    def note(self,event):
        """A message that has just come. None: it is known."""
        raw=event["message"];key=raw["message_id"]
        if key in self.open or key in self.closed:return None
        m=self.open[key]=Message(key,raw.get("chat_id") or "",int(raw.get("create_time") or time.time()*1000),event,self.number())
        self.add(m)
        for ident,kind in ((m.chat,"chat"),(m.thread,"thread")):
            if not ident:continue
            self.latest[ident]=max(self.latest.get(ident,0),m.created)
            if ident not in self.talks:
                # Nothing is known of it. It may have begun while the robot was away.
                start=min(self.away or m.created,m.created)
                self.talks[ident]=[kind,m.chat,raw.get("chat_type") or "p2p",start,start]
                self.keep_talk(ident)
                if self.away:self.search([ident])
            self.reached(ident)
        return m

    def added(self,m):
        """What writes it into the file."""
        return ("insert or ignore into messages(mid,chat,created,event,n,answer,quiet,seen) values(?,?,?,?,?,?,?,?)",(m.key,m.chat,m.created,
            json.dumps(m.event,ensure_ascii=False),m.n,json.dumps(m.answer,ensure_ascii=False) if m.answer else "",m.quiet,time.time()))

    def add(self,m):
        sql,args=self.added(m)
        self.store.do(sql,*args)

    def besides(self,m,answer=None):
        """Something more that goes out below this message, or without an answer something more that has come to stand in it. It
        has a life of its own from here on."""
        more=Message(f"{m.mid}#{time.time_ns()//1000:x}",m.chat,int(time.time()*1000),m.event,m.n if answer else self.number(),answer=answer)
        self.open[more.key]=more
        self.add(more)
        return more

    async def due(self,event,step):
        """What was to begin now, as a message of its own. `step` is what becomes of its schedule. Both are in the file together or not
        at all, so a break at this moment neither loses the run nor makes it twice."""
        raw=event["message"]
        m=Message(f"{raw['message_id']}#{time.time_ns()//1000:x}",raw["chat_id"],int(time.time()*1000),event,self.number())
        self.open[m.key]=m
        await asyncio.wrap_future(self.store.all([self.added(m),step]))
        return m

    def change(self,m,values):
        """It is so from now on, here. What writes that into the file."""
        for k,v in values.items():setattr(m,k,v)
        return ("update messages set "+",".join(k+"=?" for k in values)+" where mid=?",
            (*(json.dumps(v,ensure_ascii=False) if isinstance(v,dict) else "" if v is None else v for v in values.values()),m.key))

    def keep(self,m,**values):
        """Changes it, here and in the file. Whoever awaits this knows that it is on the disk."""
        sql,args=self.change(m,values)
        return asyncio.wrap_future(self.store.do(sql,*args))

    def once(self,m):
        """A command is never repeated by itself. If the robot breaks down over it, the next run finds this answer to it."""
        m.typed=True
        self.store.do("update messages set answer=? where mid=?",json.dumps({"text":CUT,"files":[],"typed":True,"ended":FAILED},ensure_ascii=False),m.key)

    def settled(self):
        """Comes back when everything until now is on the disk."""
        self.store.do("select 1").result()

    def shut(self,m):
        """It has its answer, with everything that shares it: here. What writes that into the file."""
        for x in (m,*m.also):
            self.open.pop(x.key,None)
            self.closed[x.key]=time.time()
        return [("update messages set open=0,event='',answer='' where mid=?",(x.key,)) for x in (m,*m.also)]

    def close(self,m):
        """It has its answer, with everything that shares it."""
        for sql,args in self.shut(m):self.store.do(sql,*args)

    def passes(self,m,more,values):
        """`m` has its answer, and `more` goes on in its card: `values` is what is written down of that. Both are in the file
        together or not at all. So the next run never finds a card that belongs to both of them, nor one that says that something
        is under way and belongs to none. Whoever awaits this knows that it is on the disk."""
        return asyncio.wrap_future(self.store.all([*([self.change(more,values)] if values else []),*self.shut(m)]))

    def keep_talk(self,ident):
        self.store.do("insert into talks values(?,?,?,?,?,?) on conflict(id) do update set newest=excluded.newest",ident,*self.talks[ident])

    def reached(self,ident):
        """Up to here nothing is missing in this conversation."""
        talk=self.talks[ident]
        if ident not in self.looking and self.latest.get(ident,0)>talk[4]:
            talk[4]=self.latest[ident]
            self.keep_talk(ident)

    def fact(self,key,value):
        self.facts[key]=value
        self.store.do("insert or replace into facts values(?,?,?)",key,json.dumps(value,ensure_ascii=False),time.time())

    # --- What Feishu has ---

    async def ask(self,path,**params):return await self.feishu.call("GET","im/v1/"+path,params={k:v for k,v in params.items() if v})

    async def items(self,mid):
        """A message as it stands now, with those that a forwarded record consists of."""
        return (await self.ask("messages/"+mid,card_msg_content_type="user_card_content")).get("items") or []

    def linked(self):
        """At every new connection, before the first event that comes through it."""
        self.away=max([self.up,*(talk[4] for talk in self.talks.values())])
        self.search(self.talks)
        self.up=int(time.time()*1000)
        self.store.do("insert or replace into marks values('up',?)",self.up)
        self.linked_up.set()
        self.linked_up=asyncio.Event()  # Whoever waits for the next one gets the next one.

    def search(self,idents):
        """What Feishu has of the time without a connection. Messages that are known are passed over."""
        places=asyncio.Semaphore(4)
        for ident in list(idents):
            if ident in self.looking:self.looking[ident].set()
            self.looking[ident]=done=asyncio.Event()
            spawn(self.look(ident,list(self.talks[ident]),done,places))

    async def look(self,ident,talk,done,places):
        kind,_,sort,first,newest=talk
        begin=int(max(first,newest-60_000,(time.time()-OLD)*1000))
        for pause in itertools.chain((0,1,3,10,30),itertools.repeat(60)):
            await asyncio.sleep(pause)
            if self.looking.get(ident) is not done:return  # There has been another break. It looks from the same point.
            try:
                async with places:found=await self.history(kind,ident,begin)
                break
            except Refused as e:
                log.warning("A conversation cannot be looked up: %s",e.code)
                found=[]
                break
            except OSError as e:
                if not pause:log.info("A conversation is looked up again, %s",type(e).__name__)
        missed=[x for x in reversed(found) if int(x.get("create_time") or 0)>=begin and not x.get("deleted")
                and (x.get("sender") or {}).get("sender_type")=="user" and x.get("message_id") not in self.open and x.get("message_id") not in self.closed]
        for x in missed:self.take(event(x,sort))
        if missed:log.info("%d messages came while there was no connection",len(missed))
        if self.looking.get(ident) is done:
            self.looking.pop(ident)
            self.reached(ident)
        done.set()

    async def history(self,kind,ident,begin,pages=PAGES,enough=lambda found:False,**more):
        """What Feishu has since then, the newest first."""
        found=[];token=""
        for _ in range(pages):
            page=await self.ask("messages",container_id_type=kind,container_id=ident,sort_type="ByCreateTimeDesc",page_size=50,page_token=token,
                start_time=begin//1000 if kind=="chat" else "",**more)  # Feishu refuses a time for a thread.
            rows=page.get("items") or []
            found+=rows
            token=page.get("page_token") or ""
            if not rows or not page.get("has_more") or not token or int(rows[-1].get("create_time") or 0)<begin or enough(found):break
        return found


def called(item):
    """The people whom a message of the history names, in the form of one that comes in."""
    return [{"key":x.get("key"),"name":x.get("name"),"id":{"open_id":x.get("id")}} for x in item.get("mentions") or []]


def event(item,kind):
    """As which a message of the history would have come."""
    sender=item.get("sender") or {}
    return {"sender":{"sender_type":"user","tenant_key":sender.get("tenant_key") or "","sender_id":{"open_id":sender.get("id") or ""}},
        "message":{**{k:item.get(k) for k in ("message_id","root_id","parent_id","thread_id","create_time","update_time","chat_id")},"chat_type":kind,
                   "message_type":item.get("msg_type"),"content":(item.get("body") or {}).get("content") or "{}","mentions":called(item)}}
