"""What is to begin at a time. The brain sets it with its tool `schedule`, for the conversation in which it is.

1. When the time has come the brain gets its own words as a message of its own (inbox.due). From there on it goes the way of any
   message: it has its card, waits for a place or the model, and is taken up again after a break.
2. Only what has an exact form is read here: a time (RFC 3339) and a rule for repeating (RRULE, RFC 5545).
3. What was missed while the robot was away is made up for once. As long as the last run is not over there is no other one.
"""
import asyncio
from dataclasses import dataclass
from datetime import datetime
import json
import re
import time
from dateutil.rrule import rrulestr
from attachments import Problem,local,stamp
from feishu import Refused
from inbox import author

AT="at 要写成 RFC 3339 的时间，带时区，例如 2027-01-04T09:00:00+08:00"
REPEAT="repeat 要写成一条 RRULE（RFC 5545），例如 FREQ=WEEKLY;INTERVAL=2。里面不写 DTSTART，UNTIL 用 UTC，例如 UNTIL=20270131T000000Z"


@dataclass
class Schedule:
    """A line of the file (inbox.py)."""
    id:int
    event:dict  # The message below which its answers stand, without what was said there.
    text:str
    at:str  # The first time, as the clock shows it here.
    repeat:str
    next:int  # Seconds.

    def __str__(self):return f"{self.id} · 下一次 {stamp(self.next)} · {self.repeat or '一次'} · {self.text}"


def moment(at):
    """A time as the clock shows it here, in whole seconds."""
    try:
        at=datetime.fromisoformat(at)
        if at.tzinfo is None:raise ValueError
        return local(int(at.timestamp()))
    except (ValueError,OverflowError,OSError):raise Problem(AT) from None


def following(at,repeat,after):
    """The first time after this moment, in seconds, or None. What repeats keeps its hour here, whatever becomes of the zone."""
    if not repeat:return int(at.timestamp()) if at.timestamp()>after else None
    try:
        # With a second line, or another name before the colon, it is not one rule. An interval of nothing would never end.
        if len(repeat.split())!=1 or ":" in repeat.upper().removeprefix("RRULE:") or re.search(r"INTERVAL=(?!0*[1-9])",repeat.upper()):raise ValueError
        now=local(after)
        rule=rrulestr(repeat,dtstart=at.replace(tzinfo=now.tzinfo))
        found=rule.after(now)
        while found and found.timestamp()<=after:found=rule.after(found)  # The hour that comes twice when the clocks are put back.
        return found and int(found.timestamp())
    except (ValueError,TypeError,LookupError,OverflowError,OSError):raise Problem(REPEAT) from None


class Schedules:
    def __init__(self,robot):self.robot,self.store=robot,robot.inbox.store

    async def do(self,sql,*args):return await asyncio.wrap_future(self.store.do(sql,*args))

    async def those(self,where,*args):
        return [Schedule(n,json.loads(event),*rest) for n,event,*rest in await self.do(f"select id,event,text,at,repeat,next from schedules where {where} order by next,id",*args)]

    async def of(self,scope):
        """Those of one conversation."""
        return await self.those("scope=?",scope)

    # --- From the brain ---

    async def ask(self,scope,m,args):
        """What the brain wants with its tool, and what it learns about it. `m`: the message that it is answering."""
        do=args.get("action")
        if do=="set":return await self.set(scope,m,str(args.get("at") or ""),str(args.get("repeat") or "").strip(),str(args.get("text") or "").strip())
        if do=="list":return "\n".join(map(str,await self.of(scope))) or "这个对话里没有定时。"
        if do!="cancel":raise Problem("action 是 set、list 或 cancel")
        if not await self.do("delete from schedules where id=? and scope=? returning id",str(args.get("id")),scope):raise Problem("这个对话里没有这个编号的定时")
        return "已取消。"

    async def set(self,scope,m,at,repeat,text):
        if not text:raise Problem("没有写 text")
        if not m:raise Problem("没有可以接在下面的消息")
        at,now=moment(at),time.time()
        if not (then:=await asyncio.to_thread(following,at,repeat,now)):raise Problem(f"没有设定：现在是 {stamp(now)}，之后再没有到时间的时候")
        event={**m.event,"message":{**{k:m.raw.get(k) for k in ("message_id","root_id","thread_id","chat_id","chat_type")},"message_type":"due","content":text}}
        [[n]]=await self.do("insert into schedules(scope,event,text,at,repeat,next) values(?,?,?,?,?,?) returning id",scope,json.dumps(event,ensure_ascii=False),text,at.isoformat(),repeat,then)
        return f"已设定，编号 {n}，下一次 {stamp(then)}。"

    # --- When the time has come ---

    async def look(self):
        """Begins what is due."""
        for s in await self.those("next<=?",int(time.time())):
            if self.robot.talks.down:return
            over=("delete from schedules where id=?",(s.id,))
            raw,who=s.event["message"],author(s.event)
            welcome=self.robot.rooms.welcome(s.event)
            if raw["chat_type"]!="p2p" and not self.robot.rooms.is_robot(who):  # The members that Feishu names are people.
                try:there=await self.robot.feishu.belongs(raw["chat_id"],who)
                except (OSError,Refused):continue  # Nobody knows. It is asked again.
                if not there:
                    await self.do(over[0],*over[1])
                    continue
            then=await asyncio.to_thread(following,datetime.fromisoformat(s.at),s.repeat,time.time())
            step=("update schedules set next=? where id=?",(then,s.id)) if then else over
            if welcome and not self.runs(s.id):
                self.robot.talks.take(await self.robot.inbox.due({**s.event,"message":{**raw,"due":{"id":s.id,"at":s.next,"repeat":s.repeat}}},step))
            else:await self.do(step[0],*step[1])

    def runs(self,n):
        """Whether the last run is not over yet."""
        return any(m.due and m.due["id"]==n for m in self.robot.inbox.open.values())
