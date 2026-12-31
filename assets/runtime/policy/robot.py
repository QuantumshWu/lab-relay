"""The robot: Feishu on one side, the desks with their brains on the other. Everything runs in this one process and in one loop.

    feishu.py -> inbox.py -> room.py: is it for the robot? -> talk.py -> desks.py -> the desktop program -> the brain
    feishu.py <- delivery.py: cards and files            <- talk.py <- desks.py <-

`--check` says whether the robot can start with these settings.
"""
import asyncio
import hashlib
import json
import logging
import os
from pathlib import Path
import signal
import sys
import time

if __name__=="__main__":sys.path.insert(0,str(Path(__file__).parent))  # `python3 -I` leaves it out.
import audience
import office
from delivery import Delivery
from desks import Program
from feishu import Feishu,Refused
from inbox import OLD,Inbox,either,spawn
import knowledge
from research import Paper
from room import Rooms
from schedules import Schedules
from talk import GIVEN_UP,TRIES,Talks

log=logging.getLogger("robot")
ALIVE=Path("/run/labtwin/alive")
LATE="机器人停机太久，这条没有继续。需要的话请重发一次。"


class Robot:
    def __init__(self,feishu):
        self.feishu=feishu
        self.program=Program()
        self.inbox=Inbox(self.feishu,self.take)
        self.delivery=Delivery(self.feishu,self.inbox,Paper(self.program))
        self.rooms=Rooms(self)
        self.talks=Talks(self)
        self.schedules=Schedules(self)
        self.program.settle=lambda n,within:spawn(self.talks.settle(n,within))
        self.began=False

    # --- Who may do what ---

    def actor(self,who):
        """The name of a person for the desktop program and for the folders."""
        return hashlib.sha256(f"LabTwin-owner-v1\0{self.feishu.app_id}\0{who}".encode()).hexdigest()

    def chief(self,who):
        """At Owner level: the owner, and whom the owner has put there."""
        return self.actor(who)==os.getenv("LABTWIN_OWNER_KEY") or who in audience.policy().get("admins",[])

    def may(self,who,chat,group):
        """Still. The owner can change that at any time."""
        return audience.permitted(who,chat,"group" if group else "p2p")

    async def feishu_call(self,talk,args):
        """A call that the brain wants to make with lark-cli."""
        return await office.allow(self.feishu,{"open_id":talk.who,"chat_id":talk.chat},[str(a) for a in args.get("argv") or []],args.get("stdin"))

    # --- From Feishu ---

    def event(self,kind,data):
        """Feishu gets its receipt after this. If something goes wrong here, it brings the same again."""
        what=data.get("event") or {}
        if kind=="im.message.receive_v1":
            self.take(what)
            self.inbox.settled()

    def take(self,event):
        """A message, as it comes or from the history."""
        if self.rooms.welcome(event) and (m:=self.inbox.note(event)):
            if m.group:self.rooms.of(m).came(m)
            self.begin(m)

    def begin(self,m):
        """One that is under way already was decided about before."""
        if m.tries or m.asked or m.quiet or self.rooms.for_me(m):self.talks.take(m)
        else:spawn(self.overhear(m))

    async def overhear(self,m):
        """Something that is not said to the robot by name."""
        room=self.rooms.of(m)
        async for m in room.follow(m):
            how=await room.hear(m)
            if not how:
                self.inbox.close(m)
                continue
            if how=="join" or self.rooms.is_robot(m.who):self.inbox.keep(m,quiet=1)
            self.talks.take(m)

    def linked(self,on):
        if not on:return
        self.inbox.linked()
        self.delivery.tidy()
        if not self.began:
            self.began=True
            for m in list(self.inbox.open.values()):self.resume(m)
            spawn(self.talks.rest())

    def resume(self,m):
        """What the last run has left open."""
        if m.key not in self.inbox.open or any(m in x.also for x in self.inbox.open.values()):return
        if m.answer and m.answer.get("goes_on") and time.time()-m.created/1000<=OLD:
            self.rooms.welcome(m.event)
            self.talks.of(m).adopt(m)  # It went on after an answer. The brain is told, and goes on in its card.
        elif m.answer:spawn(self.delivery.deliver(m))
        elif m.tries>=TRIES:spawn(self.delivery.answer(m,GIVEN_UP,failed=True))
        elif time.time()-m.created/1000>OLD:spawn(self.delivery.answer(m,LATE,failed=True)) if m.asked else self.delivery.close(m)
        else:
            m.again=m.tries>0
            self.rooms.welcome(m.event)  # The organisation of its author is known again.
            self.begin(m)

    async def leave(self):
        """Everything is written down already. This only makes it look orderly, and Docker does not wait for long."""
        self.talks.down=True
        for m in self.inbox.open.values():
            if m.tries>1:self.inbox.keep(m,tries=1)  # It is not the fault of a message.
        await asyncio.wait([asyncio.ensure_future(self.delivery.leave()),asyncio.ensure_future(self.talks.leave())],timeout=14)
        try:await asyncio.wait_for(self.feishu.stop(),3)
        except TimeoutError:pass
        self.inbox.store.pool.shutdown()


async def alive():
    """The container counts as healthy as long as this loop turns (compose.yaml)."""
    while True:
        ALIVE.touch()
        await asyncio.sleep(5)


async def run(feishu):
    down=asyncio.Event()
    for s in (signal.SIGTERM,signal.SIGINT):asyncio.get_running_loop().add_signal_handler(s,down.set)
    robot=Robot(feishu)
    await knowledge.carry_over()
    server=await robot.program.listen()
    await robot.feishu.start(event=robot.event,linked=robot.linked)
    beat=asyncio.create_task(alive())
    await either(None,down)
    log.info("The robot goes down")
    await robot.leave()
    server.close()
    beat.cancel()


async def check(feishu):
    """Raises what is in the way."""
    bot=(await feishu._ask("GET","bot/v3/info"))[0].get("bot") or {}
    if not bot.get("open_id"):raise Refused("这个飞书应用没有开通机器人能力。请在飞书后台开通并发布。")


def failure(e):
    """For the person who has started it."""
    if isinstance(e,Refused):return "login",f"飞书不接受这台机器人的应用：{e.text}。请在窗口里核对飞书应用。" if e.code else str(e)
    if isinstance(e,OSError):return "network","现在连不上飞书，请检查这台电脑的网络。"
    return "other",f"机器人没有启动，程序出错了（{type(e).__name__}）。"


def main():
    logging.basicConfig(level=logging.INFO,stream=sys.stderr,format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    try:feishu=Feishu()
    except (OSError,KeyError):why,text="settings","还没有连接飞书应用，请先在窗口里连接。"
    else:
        try:return asyncio.run((check if "--check" in sys.argv else run)(feishu))
        except Exception as e:
            why,text=failure(e)
            if why=="other":log.exception("The robot cannot run")
    print(json.dumps({"on":"failed","why":why,"text":text},ensure_ascii=False),flush=True)
    sys.exit(1)


if __name__=="__main__":main()
