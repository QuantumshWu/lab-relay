"""Conversations. One is one person in one chat or topic, with a folder and a desk of its own.

1. A message goes to the brain under its number as soon as it has been read. In the middle of its work it waits in the queue of
   Claude Code, which reads it after the step under way. What it means there is for the brain to judge.
2. Every message has its own card and its own answer. The last words of a turn answer the message that began it. What goes on after
   that in the background goes on in the same card, and what comes of it stands there. With `reply` the brain answers another one,
   says something in between, or adds files.
3. A break of any kind loses nothing. What has no answer yet is given to the brain again, and it is told that there was a break.
   So it is with what went on after an answer: the brain is told, and what it does about it stands in the same card.
4. Without the PC or without the model everything waits, and its card says for what. It goes on by itself.
5. Every card says at a glance how things stand: a sign and its colour, and the time at which that was true.
"""
import asyncio
import logging
from pathlib import Path
import re
import time
import attachments
from attachments import Problem,stamp
import cards
from desks import Broken,Desk,Refusal
from feishu import Refused
from inbox import FAILED,either,spawn
import knowledge

log=logging.getLogger(__name__)
MOST=10  # Desks at once.
REST=900  # Seconds after which a desk without anything to do is ended.
LONG=200_000  # Tokens. A longer conversation is summarized before that, as Claude Code does it by itself at a terminal.
GO=2.5  # What somebody writes within this time after a file or a forwarded record belongs to it.
FILES=("image","file","media")
OWN=("text","post","audio","sticker","due")  # Kinds with which somebody says something. All others only hand something over.
TRIES=3  # A message that was under way at so many breakdowns in a row may be the reason for them.
TYPED=("/new","/help","/whoami")
GOAL="/goal"  # A command of Claude Code itself. It gets it as it was typed.
AGAIN="again"  # The name of what the brain is told after a break, among the things that go on in its desk.
GREEN,ORANGE,RED,GREY="🟢","🟠","🔴","⚪"  # At work; stuck, and it goes on by itself; it takes a person; over.
SOURCES={"codex":"Codex","claude":"Claude Code"}
AWAY={"network":"现在连不上模型服务。请检查运行 LabTwin 的电脑的网络和代理，连上后会自动接着做","busy":"模型服务繁忙，稍后会自动接着做"}
OFF="运行 LabTwin 的电脑没有连上。在那台电脑上打开 LabTwin，会自动接着做"
DOING={"Bash":"正在运行命令","Read":"正在看文件","Glob":"正在找文件","Grep":"正在找文件","Edit":"正在改文件","Write":"正在写文件","NotebookEdit":"正在改文件",
       "WebSearch":"正在上网查","WebFetch":"正在看网页","Agent":"子 agent 正在工作","Task":"子 agent 正在工作","Skill":"正在看操作说明","mcp__labtwin__reply":"正在答复"}
STOPPED="已停止。已经完成的操作不会撤销。"
ELSEWHERE="已经在别的程序里开始的事，例如仪器正在做的扫描，可能还在继续，要停它请直接说。"
CUT_OFF="还在后台运行的任务中断了，没有做完。还需要的话请再说一次。"
MOVED="这里在后台做的事中断了。机器人已经得知，后面的进展见它最新的回答。"
BROKEN="刚才中断过：{what}消息 {n} 的卡片还在等结果，你现在写的接在它的答复下面。"
GONE="这个容器是重新打开的，当时在运行的命令和后台任务都已结束。"
AWAY_THEN="当时连不上模型，现在恢复了。"
MET=GREY+" 目标已达到"
CAPPED=RED+" 停了：连续 9 轮都没有达到目标。再说一句话，会接着做"
CROWDED="机器人的位置不够了，而这里很久没有动静，所以还在后台运行的任务已经结束。还需要的话请再说一次。"
ABOVE="已在上面的回答里一并答复。"
GIVEN_UP="处理这条消息时，机器人多次意外中断，所以没有继续。可以把任务拆小，再发一次。"
HELP="""直接说要做什么就行。做的过程中可以接着说，我做完手上这一步就看。要定时做、要运行命令、把文件给同事、看或改共享经验，也直接说。
- `/stop` 立即停止这个对话里正在做的一切，目标也一起取消
- `/goal 条件` 一直做到条件达到为止，`/goal clear` 取消
- `/new` 开始新的对话，文件夹里的文件都还在
- `/whoami` 查看自己和当前会话的编号，以及你在这里设的定时"""


class Turn:
    """What the brain is at, from its beginning to its last words."""
    def __init__(self,last=None,about=None):
        self.first=None  # Its last words answer this message.
        self.about=about  # Or, if it goes on by itself, the one for which that was begun.
        self.last=last  # The one that was answered last.
        self.fresh=None  # Came in the middle. What the brain writes next, before another step, is about this one.
        self.text=""  # The answer so far,
        self.said=""  # and what it said before the step it is at.
        self.steps={}
        self.stage=self.away=""
        self.light=ORANGE  # Of what it says while the model is away.
        self.kept=[]  # What it has kept for later in this turn, each in a line for the card.
        self.files=[]  # They go with the answer.
        self.parts={}


class Talk:
    def __init__(self,talks,m):
        self.talks,self.robot=talks,talks.robot
        self.who,self.chat,self.thread,self.scope,self.group=m.who,m.chat,m.thread,m.scope,m.group
        self.line=[]  # What the brain does not have yet, in the order in which it was written.
        self.open={}  # What it has and has not answered yet, by number.
        self.known={}  # The last ones it has been given. Something can still be said to them.
        self.untold=[]  # Facts for the next desk.
        self.quoted=set()  # What it was shown because somebody answered it. In a topic every message answers the first one.
        self.typed=[]  # Commands under way.
        self.size=0  # Tokens of the conversation after the last turn.
        self.tidied=None  # For whoever waits until compact() is over.
        self.desk=self.turn=self.last=self.leaving=None
        self.opening=asyncio.Lock()
        self.links=0  # The connection by which the desk was opened.
        self.tasks={}  # What goes on in the desk after the turn that has begun it, and for which message.
        self.outside=False  # It has used an MCP server of the PC. What that has begun in another program goes on without the desk.
        self.pledges={}  # For each of these messages: what comes in its card next. If the work is cut off, that is said there.
        self.owed=None  # The one of them whose work was broken off. The brain is told as soon as it can be. `gone`: the desk too.
        self.gone=False
        self.goal=""  # What the brain is set to reach (/goal of Claude Code), and how the run for it has ended: the kind, the goal, the reason.
        self.ending=None
        self.aimless=False  # A stop has come without a desk. The next one gives up the goal.
        self.list=[]  # What the brain has set out to do, as Claude Code keeps it: what and its state.
        self.failures=0
        self.trouble=""  # Why the desk cannot be opened.
        self.stopping=False
        self.halted=asyncio.Event()
        self.more=asyncio.Event()  # Something has changed for feed().
        self.feeder=self.ticker=None
        self.used=self.heard_at=time.monotonic()

    # --- To the brain ---

    def take(self,m):
        self.used=time.monotonic()
        self.robot.delivery.mark(m)
        word=self.robot.rooms.word(m).lower()
        if word=="/stop":spawn(self.stop(m))
        elif word in TYPED:
            if self.robot.rooms.is_robot(m.who):return self.robot.delivery.close(m)  # Another robot asks like any member, but it gives no commands.
            spawn(self.carry_out(m,word))
        else:self.enter(m)

    def enter(self,m):
        if m.ready:m.ready.cancel()
        m.ready=spawn(self.reads(m))
        self.queue(m)
        self.wake()
        if not self.there and not self.opening.locked():spawn(self.at_desk())  # It takes seconds. The message is read meanwhile.

    def queue(self,m):self.line.insert(next((i for i,x in enumerate(self.line) if x.created>m.created),len(self.line)),m)

    def unqueue(self,m):
        if m in self.line:self.line.remove(m)

    def wake(self):
        self.more.set()
        if self.talks.down:return
        if (self.line or self.owed) and (not self.feeder or self.feeder.done()):self.feeder=spawn(self.feed())
        if (self.line or self.open or self.typed or self.pledges) and (not self.ticker or self.ticker.done()):self.ticker=spawn(self.tick())

    async def reads(self,m):
        """What was missed before it goes first (inbox.look)."""
        inbox=self.robot.inbox
        await asyncio.gather(*(either(10,inbox.looking[i]) for i in (m.chat,m.thread) if i in inbox.looking))
        try:
            while True:
                linked=inbox.linked_up
                try:
                    await self.read(m)
                    break
                except OSError:await either(10,linked)
        except Exception:
            log.exception("A message could not be read")
            self.unqueue(m)
            await self.tell(m,"这条消息没有完整收到，请重发一次。",True)
        self.more.set()

    async def read(self,m):
        """What it says, its files, what it answers and what was said before it, all at the same time."""
        robot,raw,rooms=self.robot,m.raw,self.robot.rooms
        kind,items=raw.get("message_type"),[{"msg_type":raw.get("message_type"),"body":{"content":raw.get("content")},"mentions":raw.get("mentions")}]
        # The event has a card only in short, and nothing of a forwarded record.
        if kind in ("interactive","merge_forward") or not raw.get("content"):items=await robot.inbox.items(m.mid) or items
        async def quoted(mid):
            if not mid:return "",[]
            try:up=await robot.inbox.items(mid)
            except Refused:up=[]
            if not up:return f'<quoted id="{mid}">\n（没有取到内容）\n</quoted>\n',[]
            again=mid in self.quoted
            files=[] if again else await self.files(mid,up)
            l=await rooms.line(up[0],await rooms.told(up))
            self.quoted.add(mid)
            return f'<quoted id="{mid}" from="{plain(l.name)}" at="{stamp(l.at)}">\n{attachments.short(l.text,300 if again else 4000 if l.me else 50_000)}{listed(files)}\n</quoted>\n',files
        async def words():
            if kind in ("text","post"):return rooms.strip(m) or "（只 @ 了你，没有写别的）"*m.group
            if kind in ("interactive","merge_forward"):return await rooms.told(items)
            if kind in FILES:return ""
            if kind=="due":return attachments.plain(raw["content"])
            if kind in ("audio","sticker"):return f"[{attachments.KINDS[kind]}]"
            return f"[{attachments.KINDS.get(kind,kind)}] {attachments.plain(str(raw.get('content') or ''))[:2000]}"
        (m.quote,theirs),m.own,m.said,m.name,m.lines=await asyncio.gather(quoted(raw.get("parent_id")),self.files(m.mid,items),words(),rooms.name(m.who),
            rooms.of(m).catch_up(m.who,m.created/1000) if m.group else nothing())
        m.files=[*theirs,*m.own]
        if kind=="audio" and m.own and m.own[0].said:m.said,m.own[0].said="[语音] "+m.own[0].said,""
        others=[x for x in raw.get("mentions") or [] if (i:=(x.get("id") or {}).get("open_id")) and i!=robot.feishu.open_id]
        m.calls="".join(f"\n<mentioned>@{plain(x.get('name') or '')} {x['id']['open_id']}</mentioned>" for x in others)

    async def files(self,mid,items):
        """With the words of a recording. The brain cannot hear."""
        found=await attachments.files(self.robot.feishu,self.scope,mid,items)
        for f in found:
            if f.sound:await self.listen(f)
        return found

    async def listen(self,file):
        await self.robot.program.up.wait()
        if self.robot.program.source!="codex":file.note+="，"+attachments.DEAF  # Only the model of Codex takes a recording.
        else:
            try:await attachments.hear(self.talks,self.scope,file)
            except Refusal:file.note+="，没有写下来"

    def text(self,m):
        """As the brain reads it."""
        if m.lines is not None:m.before,m.after=self.robot.rooms.of(m).news(m)
        facts=["刚才中断过。这条消息还没有得到回答，"+("用 reply 发出的对方已经收到，别的没有收到。" if m.told else "之前为它写的内容对方没有收到。")]*m.again
        if m.due:facts.insert(0,f"到时间了。这是你自己设的定时 {m.due['id']}（{m.due['repeat'] or '一次'}），原定 {stamp(m.due['at'])}。下面的话是你当时写的，不是对方刚写的。")
        first=next((x for x in (self.writes,*self.open.values()) if x and not x.quiet),None)  # The brain's own words are on its card.
        if m.quiet:facts.append("这句话在群里，没有人在等你的回答。你最后写的话不会发出去，用 reply 发的才会。")
        elif first is not m:facts.append(f"消息 {first.n} 还没有答复完，你直接写的文字都显示在它的卡片上。这条消息有自己的卡片，上面只显示你用 reply（to={m.n}）发的内容。")
        room=lambda text:f"<room>\n{text}\n</room>\n" if text else ""
        along=self.along(m)
        return room(m.before)+f'<message n="{m.n}" from="{plain(m.name)}" at="{stamp(m.created/1000)}">\n'+"".join(f"<labtwin>{x}</labtwin>\n" for x in facts)+\
            "".join(x.quote+(x.said and x.said+"\n") for x in along)+m.quote+(m.said or "（只发了附件，没有写文字）")+m.calls+listed([f for x in along for f in x.own]+m.own)+"\n</message>\n"+room(m.after)

    def along(self,m):
        """What goes along with it. Feishu makes the note to something forwarded an answer to it, so that is in its quote already."""
        return [x for x in m.also if x.mid!=m.raw.get("parent_id")]

    async def feed(self):
        """One message after the other goes to the brain, each as soon as it has been read. What was broken off comes first."""
        while (self.line or self.owed) and not self.talks.down:
            self.more.clear()
            m,after=next(iter(self.line),None),next(iter(self.line[1:]),None)
            if self.owed and not (self.talks.trouble or self.stopping):
                p=self.pledges.get(self.owed)
                if self.there or not p or p.tries>=TRIES:self.again()  # Nothing is opened for what is given up.
                else:await self.at_desk()
            elif not m or not m.ready.done():await self.more.wait()
            elif self.loose(m) and (after or time.monotonic()-m.started<GO):
                # What comes without a word goes along with the next message. Often that says what to do with it.
                if after and after.ready.done():
                    self.line.remove(m)
                    after.also,m.also=[*m.also,m,*after.also],[]
                else:await either(None if after else GO-time.monotonic()+m.started,self.more)
            elif self.talks.trouble or self.stopping:await self.more.wait()
            elif not self.there:await self.at_desk()
            else:
                self.line.remove(m)
                self.open[m.n]=self.known[m.n]=m
                if len(self.known)>200:del self.known[next(iter(self.known))]
                m.seen=False
                await self.robot.inbox.keep(m,tries=m.tries+1)
                if self.open.get(m.n) is m:self.say(m)

    def say(self,m):
        typed=self.robot.rooms.word(m)
        if typed.split(None,1)[:1]==[GOAL] and not self.robot.rooms.is_robot(m.who):return self.desk.say(do="say",n=[m.n],text=typed,see=[],typed=True)
        self.desk.say(do="say",n=[m.n],text=self.text(m),see=[f.see for x in (*self.along(m),m) for f in x.files if f.see])

    def again(self):
        """What went on after an answer was broken off. The brain is told in this desk, and what it does about it stands in the card
        of the newest one."""
        m,self.owed=self.broken(self.owed),None
        p=self.pledges.get(m)
        if not p:return
        if p.tries>=TRIES:return spawn(self.robot.delivery.deliver(self.pledges.pop(m)))  # It may be the reason for the breaks.
        self.robot.inbox.keep(p,tries=p.tries+1)  # See owes().
        self.tasks[AGAIN]=m
        self.desk.say(do="say",n=[],text=f"<labtwin>{BROKEN.format(what=GONE if self.gone else AWAY_THEN,n=p.n)}</labtwin>",see=[],task=AGAIN)

    def broken(self,keep=None):
        """One card goes on, that of the newest answer after which something went on. The others say so."""
        keep=keep if keep in self.pledges else next(reversed(self.pledges),None)
        for m in [m for m in self.pledges if m is not keep]:spawn(self.tell(self.pledges.pop(m),MOVED))
        self.tasks={i:m for i,m in self.tasks.items() if m is keep}
        return keep

    def owes(self,m,gone,fault=False):
        """What went on below this answer was broken off, and the brain is to be told. `gone`: its desk is gone too. `fault`: maybe
        this work is the reason, as for a message (back)."""
        self.owed,self.gone=m,gone
        p=self.pledges.get(m)
        if p and not fault:self.robot.inbox.keep(p,tries=max(0,p.tries-1))

    def loose(self,m):return not self.group and not m.asked and m.raw.get("message_type") not in OWN

    def fact(self,text):
        """No question. The brain reads it with its next step, or else with the next message."""
        if self.there:self.desk.say(do="say",n=[],text=text,see=[])
        else:self.untold.append(text)

    # --- The desk ---

    @property
    def there(self):return bool(self.desk and self.desk.opened and not self.leaving)

    @property
    def busy(self):return bool(self.turn or self.open or self.typed)

    @property
    def rests(self):return self.there and not (self.busy or self.line or self.opening.locked())

    @property
    def background(self):return bool(self.tasks or self.owed)

    @property
    def writes(self):
        """In whose card the words of the turn stand: that of the message with which it began, or below the answer for which it goes on."""
        return self.turn and (self.turn.first or self.pledges.get(self.turn.about))

    @property
    def idle(self):return self.rests and not self.background

    async def at_desk(self):
        """Opens it. If that fails, the card says why, and the next attempt comes later, or with the next message."""
        async with self.opening:
            if self.leaving:await asyncio.wait([self.leaving])
            if self.there:return
            if self.failures:
                self.more.clear()
                await either(min(300,5*2**self.failures),self.more)
            await self.talks.place(self)
            self.desk=Desk(self.robot.program,self.heard,self.repeat,self.left)
            try:
                await self.robot.program.up.wait()
                await attachments.work(prepare=True,scope=self.scope,actor=self.robot.actor(self.who))
                self.links=self.robot.program.links
                await self.desk.open(scope=self.scope,actor=self.robot.actor(self.who),about=await self.about())
                if self.aimless:self.unaim()
                while self.untold:self.fact(self.untold.pop(0))
                self.trouble=""
            except Broken:return
            except (Refusal,OSError,Problem) as e:
                self.failures+=1
                if not isinstance(e,Refusal):log.warning("The folder of a conversation is not there: %s",type(e).__name__)
                if not isinstance(e,Refusal) or not self.talks.lost(e.why,str(e)):self.trouble=str(e) if isinstance(e,Refusal) else "工作文件夹暂时打不开，稍后会自动接着做"
            finally:
                if self.desk and not self.desk.opened:self.desk.over()

    def left(self,why):
        """The desk is gone, whatever the reason."""
        mine,self.open=list(self.open.values()),{}
        # What a break of the connection has ended, or the PC, is not the fault of a message.
        fault=own=self.robot.program.up.is_set() and self.robot.program.links==self.links
        if why and fault and mine and not any(m.seen for m in mine):  # It has ended before the brain could begin.
            self.failures+=1
            self.trouble,fault=why.rstrip("。")+"。稍后会自动再试",False
        self.cut_off(own)
        self.tidy_up()
        self.desk=self.turn=self.leaving=None
        self.talks.desks.discard(self)
        if self.talks.down:return
        if mine:log.warning("A desk has ended in the middle of its work")
        for m in mine:
            if self.stopping:spawn(self.tell(m,STOPPED))
            else:self.back(m,fault)
        self.halted.set()
        self.wake()

    def cut_off(self,fault=False):
        """The desk is gone, and with it what went on in the background. After a stop the cards say so, and so they do when the
        place was needed for somebody else. After anything else the brain is told in its next desk. When the robot goes down, the
        next run does that."""
        self.tasks,self.owed={},None
        for m,p in list(self.pledges.items()):
            if self.stopping:spawn(self.tell(self.pledges.pop(m),STOPPED))
            elif not p.answer.get("goes_on"):spawn(self.robot.delivery.deliver(self.pledges.pop(m)))
        if self.pledges and not self.talks.down:self.owes(self.broken(),True,fault)

    def adopt(self,p):
        """What went on after an answer when the robot went down. It stands for itself now: its message is answered."""
        self.pledges[p]=p
        self.owes(p,True,True)
        self.wake()

    def promise(self):
        """Work goes on after an answer. Its card shows that until what comes of it stands there. If it is cut off, by whatever, the
        card says so, from the next run if need be."""
        waits=[*self.line,*self.open.values()]  # They have no answer yet.
        at_work=[m for m in dict.fromkeys([*self.tasks.values(),self.owed]) if m and not m.quiet and m not in waits]
        for m in [m for m in self.pledges if m not in at_work]:spawn(self.robot.delivery.forget(self.pledges.pop(m)))
        for m in at_work:
            if m in self.pledges:continue
            p=self.pledges[m]=self.robot.inbox.besides(m,{"text":CUT_OFF,"files":[],"goes_on":True,"ended":FAILED})
            # Below what went on there last, not below the answer as it once stood: more may have come to stand in the card since.
            p.above,p.started,m.heir=m.heir or m,m.started,p
            p.wants=self.view(p)[1]
        self.wake()

    def back(self,m,fault=False):
        """It has to be given to the brain once more. `fault`: maybe it is the reason why that is so."""
        if not fault:self.robot.inbox.keep(m,tries=max(1,m.tries-1))
        elif m.tries>=TRIES:return spawn(self.tell(m,GIVEN_UP,True))
        m.again=True
        self.queue(m)

    def repeat(self):
        """After a break of the connection nobody knows whether the last words have reached the desk. What it had to say meanwhile
        comes first."""
        async def later(desk,mine):
            await asyncio.sleep(5)
            for m in mine:
                if desk is self.desk and self.open.get(m.n) is m and not m.seen:self.say(m)
        spawn(later(self.desk,list(self.open.values())))

    def compact(self):
        """The next question finds a short conversation. The desk stays until that is done. Nobody has asked for it, so nobody is told."""
        self.used,self.size,self.last=time.monotonic(),0,None
        self.desk.say(do="compact")

    async def tidy(self):
        """compact(), until that is over, the model does not answer, or the desk is gone."""
        if not self.idle:return  # Somebody has just spoken. It goes on as it is.
        self.tidied=asyncio.get_running_loop().create_future()
        self.compact()
        await self.tidied

    def tidy_up(self):
        if self.tidied and not self.tidied.done():self.tidied.set_result(None)

    async def leave(self):
        self.leaving=asyncio.current_task()
        for p in self.pledges.values():p.answer={**p.answer,"text":CROWDED,"goes_on":False}
        await self.desk.leave()

    async def about(self):
        """With whom the brain talks here, and what the lab has given to it. The desk itself says what else is there (claude.py)."""
        robot,rooms=self.robot,self.robot.rooms
        name,where=await asyncio.gather(rooms.name(self.who),rooms.place(self.chat) if self.group else nothing())
        chief="，是这台机器人的所有者或与所有者同级" if robot.chief(self.who) else ""
        lines=[f"你是飞书机器人「{robot.feishu.name or '机器人'}」。",
            f"和你说话的人：{name}（open_id {self.who}）{chief}。",
            (f"你们在群{where}（chat_id {self.chat}）"+(f"的一个话题里（thread_id {self.thread}）" if self.thread else "里")+"。群里其他人说的话在 <room> 里。" if self.group else f"你们在单独聊天（chat_id {self.chat}）。"),
            f"消息里的时间是当地时间（UTC{attachments.local(time.time()):%z}）。",
            *["群里每个人和你各有自己的对话。群里的话每个对话都看得到，对你说的话在说话人自己的对话里答复。<room> 里名字后面带（你）的，是你自己说的。带 om_ 编号的图片、文件和转发记录没有下载，用 lark-cli 可以取。"]*self.group,
            "你写的话显示为飞书卡片，能显示 Markdown 和表格。$$ 公式 $$ 显示成单独一行的图，行内的 $ 公式 $ 和表格里的公式只显示源码。![说明](路径) 在原处显示工作文件夹里的图片。"]
        if soul:=knowledge.taught():lines.append(f"下面是所有者对你的介绍，以及 /references 里资料的目录。编号对应 /references/library/<编号>.md。\n<soul>\n{soul}\n</soul>")
        return "\n".join(lines)

    # --- From the brain ---

    def heard(self,line):
        on=line.get("on")
        if on=="failed":return self.failed(line)
        # At first there is nothing. Later Claude Code has died. It goes on with its turn, or it begins one to say so.
        if on=="ready":
            if not line.get("resumed"):self.list=[]  # A new conversation has no list. Of one that goes on, the brain tells what it finds.
            return self.broken(self.turn and self.turn.about)
        if on=="goal":return self.aims(line)
        if on=="list":
            self.list=[(str(t.get("what") or ""),str(t.get("state") or "")) for t in line.get("tasks") or []]
            return
        if on=="kept":
            if self.turn:self.turn.kept.append(f"已记住（{line.get('where')}）：{attachments.short(str(line.get('title') or ''),60)}")
            return
        if on=="begun":
            self.failures,self.trouble=0,""
            if not self.background:self.outside=False
            # Nobody has asked: something in the background has ended, or something that watches there has a report.
            self.turn=Turn(self.last,None if line.get("n") else self.tasks.pop(line.get("task"),None) or next(reversed(self.tasks.values()),None))
        if on not in ("begun","read","text","step","compacting","away","call","done"):return
        turn=self.turn or Turn(self.last)
        if on!="call":self.turn=turn  # A command that runs in the background asks too, and has no turn.
        if on in ("begun","read"):
            for m in [self.open[n] for n in line.get("n") or [] if n in self.open]:
                m.seen,m.again=True,False
                if turn.first and turn.first.quiet and not m.quiet:turn.first,turn.said,turn.text=None,"",""  # So far it has written for nobody.
                if turn.about not in self.pledges:turn.first=turn.first or m  # What it goes on with has its card. This one gets its own.
                if m is not turn.first:turn.fresh=m
            turn.said,turn.text=turn.text or turn.said,""
        elif on=="text":turn.text=str(line.get("text") or "")
        elif on=="step":
            if line.get("over"):turn.steps.pop(line.get("id"),None)
            else:
                if turn.fresh:turn.fresh.aside,turn.fresh=turn.text,None
                turn.said,turn.text=turn.text or turn.said,""
                tool=str(line.get("tool") or "")
                turn.steps[line.get("id")]=tool,str(line.get("about") or "")
                self.outside|=tool.startswith("mcp__") and not tool.startswith("mcp__labtwin__")
        elif on=="compacting":
            turn.stage="" if line.get("over") else "正在整理较长的对话"
            if line.get("over"):self.tidy_up()
        elif on=="away":
            turn.away,turn.light=self.talks.gone(line["why"],line.get("text") or "") if line.get("why") else "",light(line.get("why"))
            if line.get("why"):self.tidy_up()
        elif on=="call":spawn(self.call(turn,self.desk,line))
        elif on=="done":
            self.turn=None
            self.tidy_up()
            self.done(turn,line)

    def failed(self,line):
        """The brain cannot work in this desk. Another one is tried later. No message is the reason for that."""
        self.failures+=1
        self.links=0
        if not self.talks.lost(line.get("why"),""):self.trouble=(str(line.get("text") or "") or "机器人的助手没有启动").rstrip("。")+"。稍后会自动再试"
        self.desk.close()

    def done(self,turn,line):
        """The turn is over. Everything that the brain has read in it is answered now."""
        self.used=time.monotonic()
        self.size=line.get("size") or 0
        text,why=str(line.get("text") or "").strip(),line.get("why")
        if line.get("stopped"):
            for m in [*self.open.values(),*self.pledges.values()]:spawn(self.tell(m,STOPPED))
            self.open,self.tasks,self.pledges,self.owed,self.ending={},{},{},None,None
            self.halted.set()
            return
        mine=[self.open.pop(m.n) for m in list(self.open.values()) if m.seen]
        goes_on=self.pledges.get(turn.about)
        first=None if goes_on else turn.first if turn.first in mine else next((m for m in mine if not m.quiet),None)
        asked=first or turn.first
        self.tasks={i:self.tasks.get(i) or asked or turn.about or self.last for i in line.get("open") or ()}
        if why and self.talks.lost(why,text):
            # The model is away. What it was to write comes when it is back: the messages are given again, and so is what went on.
            for m in mine:self.back(m)
            if goes_on:self.owes(turn.about,False)
            return self.promise()
        lost=line.get("lost")  # It has written its words, but could not be asked whether the goal is reached.
        if lost and not self.talks.lost(*lost):lost=self.tasks.pop("goal",None) and None
        (kind,goal,reason),self.ending=self.ending or ("","",""),None
        notes=[*["目标："+attachments.short(goal,200)]*bool(kind),*turn.kept]
        ended={"met":MET,"impossible":f"{RED} 停了："+attachments.short(reason or "这个目标做不到",200),"cap":CAPPED}.get(kind)
        goes=lambda m:m in self.tasks.values()  # Its card is going to be written on and has no end yet. How the goal has ended stands with the notes then.
        end=lambda m:"" if goes(m) else ended
        note=lambda m:[*notes,*[ended]*bool(ended and goes(m))]
        for m in mine:
            if m.quiet:self.robot.delivery.close(m)
            elif m is first:spawn(self.finish(m,text,turn.files,turn.parts,why is not None,note(m),end(m)))
            else:spawn(self.finish(m,"" if m.told else m.aside or ABOVE))
        said=not asked and (text or turn.files)
        if said and goes_on:spawn(self.finish(self.pledges.pop(turn.about),text,turn.files,turn.parts,why is not None,note(turn.about),end(turn.about)))
        elif kind and goes_on and not asked and turn.about not in self.tasks.values():spawn(self.robot.delivery.forget(self.pledges.pop(turn.about),notes,ended))
        elif said and (m:=turn.about or turn.last) and not m.quiet:self.beside(m,text,turn.files,turn.parts,notes,ended)
        self.last=asked or self.last
        self.promise()
        if lost:self.owes(self.tasks.get("goal"),False)

    def aims(self,line):
        """Claude Code has a goal now, or none any more. `why`: the run for it is over."""
        was,self.goal=self.goal,str(line.get("text") or "")
        if line.get("why"):self.ending=line["why"],was or self.goal,str(line.get("reason") or "").strip()
        if not self.goal and self.tasks.pop("goal",None) and not self.turn:self.promise()  # It was to be set, and has not been.

    def unaim(self):
        """A stop also gives up the goal: in this desk, or in the next one. After a break the service may not have heard of the
        goal yet, so it does not look whether it knows one."""
        self.goal,self.ending,self.aimless="",None,not self.there
        if self.there:self.desk.say(do="aim",text="")

    async def finish(self,m,text,files=(),parts=None,failed=False,notes=(),ended=None):
        """The answer to a message."""
        m.parts=dict(parts or {})
        await self.robot.delivery.answer(m,text or "回答见下方。"*(m.told and not files),files,failed,notes,ended)

    def beside(self,m,text,files,parts,notes=(),ended=None):
        """Something more below a message."""
        more=self.robot.inbox.besides(m,{"text":text,"files":files,"notes":list(notes),**({} if ended is None else {"ended":ended})})
        more.parts=dict(parts)
        spawn(self.robot.delivery.deliver(more))

    async def tell(self,m,text,failed=False):
        """What the program itself has to say to a message."""
        if m.quiet:self.robot.delivery.close(m)
        else:await self.robot.delivery.answer(m,text,failed=failed)

    async def call(self,turn,desk,line):
        """Something that only the robot can do for the brain."""
        args=line.get("args") or {}
        try:
            if line.get("name")=="reply":said={"text":await self.reply(turn,args.get("to"),str(args.get("text") or "").strip(),[str(f) for f in args.get("files") or []])}
            elif line.get("name")=="schedule":said={"text":await self.robot.schedules.ask(self.scope,turn.first or turn.about or self.last,args)}
            elif line.get("name")=="share":said={"text":await self.share(str(args.get("file")),str(args.get("token") or ""))}
            else:said=await self.robot.feishu_call(self,args)
        except (Problem,Refused) as e:desk.answer(line["id"],error=str(e))
        except OSError:desk.answer(line["id"],error="现在连不上飞书")
        except Exception:
            log.exception("A call of the brain failed")
            desk.answer(line["id"],error="没有完成，机器人的程序出错了")
        else:desk.answer(line["id"],ok=said)

    async def reply(self,turn,to,text,files):
        """Words or files for one message, at once. What the brain learns about it."""
        m=turn.first or turn.about or self.last if to is None else self.known.get(to)
        if not m:raise Problem("没有这个编号的消息")
        if not text and not files:raise Problem("没有写内容，也没有附文件")
        if len(files)>8:raise Problem("一次最多 8 份文件")
        parts=dict(zip(files,await asyncio.gather(*(self.robot.delivery.carry(self.scope,f) for f in files))))
        turn=self.turn  # Bringing them up may have taken longer than the one that began with it.
        if turn and (m is turn.first and self.open.get(m.n) is m and not m.quiet or m is turn.about and m in self.pledges):
            if not text:
                turn.files+=files
                turn.parts|=parts
                return "会和这一轮的回答一起发出。"
        elif self.open.get(m.n) is m:
            del self.open[m.n]
            await self.finish(m,text,files,parts)
            return "已发出。"
        m.told=True
        self.beside(m,text,files,parts)
        return "已发出。"

    async def overhear(self):
        """What others say in the group while the brain works. So two who want different things of it are not served as if each
        were alone."""
        self.heard_at=time.monotonic()
        try:said=await self.robot.rooms.at(self.chat,self.thread).meanwhile(self.who)
        except OSError:return
        if said:self.fact(f"<room>\n{said}\n</room>")

    # --- What a person types for the program itself ---

    async def halt(self):
        """Ends the work of this conversation, with everything that it has begun."""
        self.stopping=True
        self.halted.clear()
        for m in self.typed:m.ready.cancel()
        if self.there:
            self.desk.say(do="stop")
            await either(10,self.halted)
            if not self.halted.is_set():self.desk.close()
        for m in list(self.pledges):spawn(self.tell(self.pledges.pop(m),STOPPED))  # What was to go on in a desk that is not there.
        self.owed=None
        self.unaim()
        self.stopping=False
        self.more.set()

    def drop(self):
        """What the brain does not have yet is not done at all."""
        before,self.line=self.line,[]
        for x in before:
            x.ready.cancel()
            spawn(self.tell(x,STOPPED if self.known.get(x.n) is x else "已取消，没有执行。"))
        return before

    async def stop(self,m):
        """/stop does not wait for the model."""
        before,outside=self.drop(),self.outside and (self.turn or self.background)
        if self.busy or self.background:
            await self.halt()
            await self.tell(m,STOPPED+ELSEWHERE*bool(outside))
        elif before:
            self.unaim()
            await self.tell(m,"已取消，前面的没有执行。")
        else:
            self.unaim()
            # Nothing is left here that could be ended. What the brain has begun elsewhere may go on, such as the scan of an
            # instrument. So it gets this like any other word.
            m.raw["content"]='{"text":"stop"}'
            self.enter(m)

    async def carry_out(self,m,word):
        """At once, also while the brain is at work."""
        self.robot.inbox.once(m)
        m.ready=asyncio.current_task()
        self.typed.append(m)
        self.wake()
        try:text=await self.command(m,word)
        except asyncio.CancelledError:text=STOPPED
        except Exception:
            log.exception("A command could not be carried out")
            text="没有完成，机器人的程序出错了。"
        self.typed.remove(m)
        await self.tell(m,text)

    async def command(self,m,word):
        if word=="/help":return HELP
        if word=="/whoami":return "\n".join([f"你是 {await self.robot.rooms.name(self.who)}",f"open_id：`{self.who}`",f"chat_id：`{self.chat}`",*[f"thread_id：`{self.thread}`"]*bool(self.thread),
            *(f"定时 {attachments.short(' '.join(str(s).split()),200)}" for s in await self.robot.schedules.of(self.scope))])
        self.drop()
        self.typed.remove(m)  # It does not end itself.
        if self.busy or self.background:await self.halt()
        self.typed.append(m)
        while not self.there:await self.at_desk()
        self.desk.say(do="new")
        self.quoted.clear()
        self.size=0
        return "已经开始新的对话，前面说过的不再带入。文件夹里的文件都还在。"

    async def share(self,file,token=""):
        """A copy of a file for whoever is given the code, or with a code what somebody else has shared."""
        if token:return "已保存到 /workspace："+(await attachments.work(scope=self.scope,file=file,token=token))["file"]
        token=(await attachments.work(scope=self.scope,file=file,share=True))["token"]
        return f"取件码：{token}\n文件名：{Path(file).name}\n24 小时内，同事在自己的对话里把这两样告诉你，你就能取到那边。"

    # --- The cards ---

    async def tick(self):
        """The cards of everything that is not finished, as long as there is something."""
        await asyncio.sleep(.15)
        while (self.line or self.open or self.typed or self.pledges) and not self.talks.down:
            now=time.monotonic()
            if not self.robot.may(self.who,self.chat,self.group) and not self.stopping:  # The owner has taken the right away meanwhile.
                self.drop()
                await self.halt()
            if self.group and self.turn and self.there and now-self.heard_at>10 and self.robot.rooms.at(self.chat,self.thread).stirred>self.heard_at:spawn(self.overhear())
            await asyncio.gather(*(self.robot.delivery.status(m,*self.view(m)) for m in [*self.line,*self.open.values(),*self.typed,*self.pledges.values()] if not (self.loose(m) and now-m.started<GO)))
            await asyncio.sleep(.9)

    def view(self,m):
        """What the card of a message says as long as its answer is not there: the words so far, and below them what there is to
        know besides and how things stand. The time shows that this is still true: a card that nobody writes on keeps an old one."""
        words,sign,doing=self.state(m)
        notes=[*m.planned,*(self.notes(self.writes is m) if m.answer and not m.typed or self.writes is m else [])]
        return words,"\n".join([*notes," ".join(f"{sign} {doing} · 更新于 {attachments.local(time.time()):%H:%M}".split())])

    def state(self,m):
        """The words so far, the sign for how things stand, and what the robot is at."""
        turn,whose=self.turn,self.writes
        if self.stopping:return "",GREY,"正在停止…"
        if self.robot.program.away()>10:return "",ORANGE,OFF
        if m.answer and whose is not m and not self.owed:return "",GREEN,clock(m,"后台还在做")  # It is what comes next below an answer.
        if self.talks.trouble:return "",self.talks.light,self.talks.trouble
        if self.trouble:return "",ORANGE,self.trouble
        if m.answer and whose is not m:return "",GREEN,clock(m,"中断过，正在接着做")
        if m.typed:return "",GREEN,clock(m,"正在处理")
        if self in self.talks.waiting:return "",ORANGE,"前面还有别的任务，正在排队"
        if not whose:return "",GREEN,clock(m,"正在思考")
        if whose is not m:return "",GREEN,"已看到。正在处理你的另一条消息，随后就是这条。" if m.seen else "已收到，手上这一步做完就看。"
        text=cards.draft(turn.text).strip()
        if turn.away:return text or turn.said,turn.light,clock(m,turn.away)
        if text:return text,GREEN,"正在写回答"
        tool,about=next(reversed(turn.steps.values()),("",""))
        doing=DOING.get(tool) or (f"正在用 {tool.split('__')[1]}" if tool.startswith("mcp__") else "正在操作" if tool else "正在思考")
        return turn.said,GREEN,clock(m,turn.stage or doing+(f"（{about[:80]}）" if about else ""))

    def notes(self,writing):
        """What there is to know besides: the goal, what the brain has set out to do, and what it has kept in the turn under way."""
        return [*["目标："+attachments.short(self.goal,200)]*bool(self.goal),*progress(self.list),*(self.turn.kept if writing and self.turn else ())]


async def nothing():return None


def plain(name):return re.sub(r'[<>"\s]+'," ",str(name)).strip()


def listed(files):return "\n<files>\n"+"\n".join(map(str,files))+"\n</files>" if files else ""


def light(why):
    """The sign for the model being away: for most reasons it comes back by itself, for a login it takes a person."""
    return RED if why=="login" else ORANGE


def progress(tasks):
    """The list of the brain in one line, as long as something on it is not done: ✓ done, ▶ under way, ○ to come."""
    done,rest=[what for what,state in tasks if state=="completed"],[(what,state) for what,state in tasks if state!="completed"]
    if not rest:return []
    marks=[f"✓ {what[:30]}" for what in done] if len(tasks)<=6 else [f"✓ {len(done)} 项"]*bool(done)
    marks+=[("▶ " if state=="in_progress" else "○ ")+what[:30] for what,state in rest[:5]]+[f"○ 另 {len(rest)-5} 项"]*(len(rest)>5)
    return ["　".join(marks)]


def clock(m,doing):
    minutes,seconds=divmod(int(time.monotonic()-m.started)//10*10,60)
    if minutes>=60:return doing+f" · 已用 {minutes//60} 小时 {minutes%60} 分"
    return doing+(" · 已用 "+(f"{minutes} 分 " if minutes else "")+f"{seconds} 秒" if minutes or seconds else "…")


class Talks:
    """All of them, and what they share: the places for desks, and the model."""
    def __init__(self,robot):
        self.robot=robot
        self.all={}
        self.desks=set()  # The conversations that have one.
        self.waiting=[]  # Those that need one, in this order.
        self.down=False
        self.trouble=""  # Why the model does not answer anybody, and the sign for it.
        self.light=ORANGE
        self.back=asyncio.Event()  # It does.
        self.back.set()
        self.knock=asyncio.Event()
        self.looking=None  # For what is due by the clock (schedules.py).

    def of(self,m):
        if m.scope not in self.all:self.all[m.scope]=Talk(self,m)
        return self.all[m.scope]

    def take(self,m):
        self.knock.set()
        self.of(m).take(m)

    def works(self,m):
        """Whether something is under way for its author in this place."""
        talk=self.all.get(m.scope)
        return bool(talk and (talk.busy or talk.background or talk.line))

    async def place(self,talk):
        """One that rests makes room. If there is none, then one where something was left in the background long ago: it can run
        for ever, and nobody else would get an answer."""
        self.waiting.append(talk)
        try:
            while self.waiting[0] is not talk or len(self.desks)>=MOST:
                if self.waiting[0] is talk and not any(t.leaving for t in self.desks):
                    resting=[t for t in self.desks if t.idle] or [t for t in self.desks if t.rests and time.monotonic()-t.used>4*REST]
                    if resting:spawn(min(resting,key=lambda t:t.used).leave())
                await asyncio.sleep(.3)
            self.desks.add(talk)
        finally:self.waiting.remove(talk)

    async def settle(self,n,within):
        """Another model is going to answer. It may take less than the one so far, and what it cannot take it cannot tidy up either.
        So the one so far does that now for the long conversations that are at rest, as it would after a while anyway. Then the PC
        is told, and goes over to the other one."""
        long=[t for t in self.all.values() if t.idle and t.size>LONG]
        if long:log.info("Before another model answers, %d long conversations are tidied up",len(long))
        try:
            async with asyncio.timeout(within):await asyncio.gather(*(t.tidy() for t in long),return_exceptions=True)
        except TimeoutError:pass
        try:await self.robot.program.ask("settled",n=n)
        except (Broken,Refusal):pass

    async def rest(self):
        """Desks without anything to do are ended after a while. What was said there stays in the folder. And what was to begin by now begins."""
        while True:
            await asyncio.sleep(20)
            if not self.looking or self.looking.done():self.looking=spawn(self.robot.schedules.look())
            now=time.monotonic()
            for key,t in list(self.all.items()):
                if t.idle and now-t.used>REST:t.compact() if t.size>LONG else spawn(t.leave())
                elif not t.desk and not (t.line or t.typed or t.owed or t.pledges) and now-t.used>4*REST:del self.all[key]

    def gone(self,why,text):
        """What a card says while the model does not answer. For what has no words here, those of the program on the PC."""
        name=SOURCES.get(self.robot.program.source)  # None: a model service with a key. What is wrong with that, the PC says.
        if why=="login" and name:return f"电脑上的 {name} 还没有登录。在那台电脑上登录后，会自动接着做"
        return AWAY.get(why) or (text.rstrip("。") or f"{name or '模型服务'}现在用不了")+"。恢复后会自动接着做"

    def lost(self,why,text):
        """Whether it is the model that does not answer. Then everybody waits together until it does, and one cheap question now and
        then finds out."""
        if why not in ("login","quota","network","busy","client"):return False
        if not self.trouble:
            self.back.clear()
            self.knock.clear()
            spawn(self.probe())
        self.trouble,self.light=self.gone(why,text),light(why)
        return True

    async def probe(self):
        pause=10
        while True:
            await either(pause,self.knock)
            self.knock.clear()
            pause=min(300,pause*2)
            await self.robot.program.up.wait()
            try:await self.ask("只回答 1","1",quick=True)
            except Refusal as e:
                if self.lost(e.why,str(e)):continue
            except Broken:continue
            break
        self.trouble=""
        self.back.set()
        for t in self.all.values():t.wake()

    # Questions to the model that belong to no conversation.

    async def ready(self):
        """Comes back when somebody can answer them."""
        while not (self.robot.program.up.is_set() and self.back.is_set()):
            await self.robot.program.up.wait()
            await self.back.wait()

    async def ask(self,system,text,media=(),quick=False):
        """Once. Raises Refusal and Broken."""
        try:return await self.robot.program.think(system,text,media,quick)
        except Refusal as e:
            self.lost(e.why,str(e))
            raise

    async def think(self,system,text,media=(),quick=False):
        """Again and again as long as only the way to the model is closed."""
        while True:
            await self.ready()
            try:return await self.ask(system,text,media,quick)
            except Broken:await asyncio.sleep(1)
            except Refusal as e:
                if self.back.is_set():raise

    async def leave(self):
        """The robot goes down. What is open is asked again by the next run."""
        self.down=True
        left=[asyncio.create_task(t.desk.leave(10)) for t in list(self.desks) if t.desk]
        if left:await asyncio.wait(left)
