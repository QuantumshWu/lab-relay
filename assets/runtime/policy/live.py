"""Messages, long work and the cards of a running Feishu turn. The same rules hold for every message and every tool.

1. Every message has its own card and its own answer. Nothing is moved, emptied or replaced.
2. What a person writes while a turn is under way goes to the model that is at work, under a number, together with the
   result of its step. Nothing here reads a meaning into it. The model judges whether it adds to the work, changes it,
   asks something or calls it off, and the turn goes on until everything it has read is answered. What comes too late for
   that is asked again on its own.
3. No tool keeps the model waiting. It gives its result, or after ten seconds what there is of it, and the work goes on. The
   model judges what comes next: go on with what it knows, wait again, say something, end it. Each further look comes when the
   work has taken twice as long, or as soon as there is something new. The same holds for a sub-agent and its scripts.
4. A card shows what the model says about its step and what the program knows for certain, nothing else.
5. Without the computer that runs the models, or without its way to the model service, a turn waits. It goes on when that is back.

The model endpoint is on the same container's loopback interface. A random per-turn key links its state to the turn.
"""
import asyncio
import concurrent.futures
import contextlib
import contextvars
import functools
import itertools
import json
import logging
import os
import re
import secrets
import socket
import threading
import time
import urllib.request
from . import attachments,audience,caller,delivery,feishu_actions as office,feishu_link,research

log=logging.getLogger(__name__)
LOOK=10  # Seconds that a step has to itself. Then the model has a look at it.
NUMBER=itertools.count(1)
WRITING={"answer":"正在写回答","shell":"正在写脚本","host":"正在写电脑上的命令","mcp":"正在准备电脑上的 MCP 操作","report":"正在写报告","instrument":"正在准备仪器操作","computer":"正在给电脑上的子 agent 写任务",
         "feishu":"正在准备飞书操作","reference":"正在查阅资料"}
RUNNING={"lab_shell":"正在运行命令","lab_computer":"正在电脑上操作","lab_host":"正在等这台电脑的结果","lab_mcp":"正在用电脑上的 MCP","lab_instrument":"正在等仪器程序的结果",
         "lab_report":"正在排版 PDF","lab_delegate":"子 agent 正在计算","lab_feishu":"正在进行飞书操作"}
OUTSIDE={"lab_computer","lab_host","lab_mcp","lab_instrument"}  # They act on the PC itself.
READ_FIRST={*OUTSIDE,"lab_feishu"}  # What they do cannot be undone. New words are read before they start.
LONG=180  # Seconds. A script that may take longer shares its places with the work in the background, so that a short one finds room.
BACKGROUND=set()
WORK=contextvars.ContextVar("labtwin_work",default=None)  # The job that a thread works for.


def spawn(coro):
    """It goes on for itself. The short time limit of a status that has only given rise to it is not its own."""
    free=contextvars.copy_context()
    free.run(feishu_link.BRIEF.set,False)
    free.run(delivery.BELOW.set,None)
    task=free.run(asyncio.create_task,coro)
    BACKGROUND.add(task)
    def complete(f):
        BACKGROUND.discard(f)
        if not f.cancelled() and f.exception():log.warning("Feishu foreground operation did not finish")
    task.add_done_callback(complete)
    return task


def connected():
    """provider.py listens on the loopback of this container as long as the computer with the models is connected."""
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open("http://127.0.0.1:18761/v1/models",timeout=5) as r:return r.status==200
    except OSError:return False


def await_models(turn=None,agent=None,limit=86400):
    """Before every request to a model. Nothing has been asked yet, so nothing can happen twice."""
    until=time.monotonic()+limit;told=False
    while not connected() and time.monotonic()<until:
        if turn and (turn.cancelled or turn.finishing):return
        if turn:
            turn.alive=time.monotonic()
            for m in turn.open():m.stage="运行 LabTwin 的电脑没有连上。在那台电脑上打开 LabTwin，会自动接着做"
        # Hermes would otherwise end a turn in which nothing happens.
        if hasattr(agent,"_touch_activity"):agent._touch_activity("waiting for the computer with the models")
        told=True
        time.sleep(1)
    if told and turn:
        for m in turn.open():m.stage=""


def later(error):
    """After so many seconds provider.py can be asked again, because the model cannot be reached now. None: something else is wrong."""
    if getattr(error,"status_code",getattr(error,"code",0))!=424:return None
    return float(getattr(error,"response",error).headers.get("Retry-After") or 60)


def pause(seconds,over,alive=lambda:None):
    until=time.monotonic()+seconds
    while time.monotonic()<until and not over():
        alive()
        time.sleep(.25)


def reach(turn,ctx):
    """What the model may offer this person on the PC. The PC itself decides again whenever something is to run there."""
    rules=audience.policy()
    if rules.get("sandbox") is not False or all(m.quiet for m in turn.open()):return ""
    try:key=caller(ctx)[0]
    except ValueError:return ""  # Another robot.
    if key==os.getenv("LABTWIN_OWNER_KEY") or ctx["user_id"] in rules.get("admins",[]):return "all"
    if ctx["user_id"] not in rules.get("operators",[]):return ""
    return "all" if rules.get("computer") is True else "programs"  # The owner has not confirmed the wider meaning yet.


def manual(tools):
    """Hermes keeps the tools of a conversation as they were when it began. What the model reads about ours is what holds today."""
    return [{**t,"function":{**t["function"],"description":office.SPEC}} if (t.get("function") or {}).get("name")=="lab_feishu" else t for t in tools]


def install_model_headers():
    # The pinned Hermes conversation loop builds a fresh request on every
    # model turn. Attach routing only on the loopback model request.
    from agent import conversation_loop as loop,turn_api_error as errors
    from agent.context_compressor import ContextCompressor
    original=loop.build_api_request
    if getattr(original,"_labtwin_stream",False):return
    restate=ContextCompressor._reappend_inflight_user_task
    @functools.wraps(restate)
    def those_that_wait(self,talk,last):return restated(restate,self,talk,last)
    ContextCompressor._reappend_inflight_user_task=those_that_wait
    @functools.wraps(original)
    def build(agent,**kwargs):
        turn=None
        if str(agent.base_url or "").rstrip("/")=="http://127.0.0.1:18761/v1":
            try:
                ctx=office.identity()
                turn=delivery.find(ctx)
                await_models(turn,agent)
                if turn and not office.authorized(ctx):turn.cancelled=True  # The owner has taken the right away meanwhile.
                if turn:hand_over(turn,kwargs)
            except office.Problem:await_models(None,agent,600)
            except Exception:log.warning("Words said during a running task wait for the next step")
        built=original(agent,**kwargs)
        if turn and not turn.finishing and isinstance(built.api_kwargs,dict):
            turn.place="" if turn.cancelled else office.workspace_id(ctx)
            built.api_kwargs["extra_headers"]={**(built.api_kwargs.get("extra_headers") or {}),"X-LabTwin-Turn":turn.token,
                "X-LabTwin-Place":turn.place,"X-LabTwin-Open":",".join(str(m.n) for m in turn.open() if m.seen),
                "X-LabTwin-Quiet":",".join(str(m.n) for m in turn.open() if m.seen and m.quiet),"X-LabTwin-Gone":",".join(str(m.n) for m in turn.open() if m.seen and m.gone),"X-LabTwin-Reach":reach(turn,ctx),
                **({"X-LabTwin-Stopped":"1"} if turn.cancelled else {})}
            built.api_kwargs["tools"]=manual(built.api_kwargs.get("tools") or [])
        return built
    recover=errors.recover_before_classification
    @functools.wraps(recover)
    def again(agent,api_error,**kwargs):
        """Without a way to the model the step has not taken place. Hermes puts it together anew, with what was said meanwhile.
        Only before the first step that still waits for the second one (hand_over), and nothing starts on the PC before it is read."""
        seconds=later(api_error)
        if seconds is None:return recover(agent,api_error,**kwargs)
        try:turn=delivery.find(office.identity())
        except office.Problem:turn=None
        def alive():
            if turn:turn.alive=time.monotonic()
            agent._touch_activity("waiting for the way to the model")
        pause(seconds,lambda:agent._interrupt_requested or turn and (turn.cancelled or turn.finishing),alive)
        return True,kwargs["active_system_prompt"]
    build._labtwin_stream=True
    loop.build_api_request=build
    errors.recover_before_classification=again


# --- What is said while the model works ---------------------------------------------------------------------------------

def fresh(turn):
    """What the model has not read yet."""
    return [m for m in turn.all() if not m.seen]


AGAIN=("机器人刚才中断过，这条消息还没有回答。上面如果有为它做的步骤和文件，都还在，接着做完，不要重复已经做过的、有外部作用的操作。"
       "上面为它写的内容对方都没有收到，回答要从头写完整。")


def by_gateway(text):
    """What the robot itself adds to the words of a person. Nobody else reads it as theirs (attachments.py)."""
    return f"<gateway>{attachments.plain(text)}</gateway>"


def rows(messages,note):
    """As the model reads them. provider.py knows these rows by their tag."""
    return "\n".join(f'<added n="{m.n}">\n'+"".join(x+"\n" for x in note(m))+m.text.replace("</added","＜/added")+"\n</added>" for m in messages)


CHANGED="这条消息和原来不一样了：发言人改过它，或者它带的图片、文件有增减。这里写的是现在的样子，以它为准。照原来那样写的回答对方没有收到，已经照原来的做了的照实说。"
BACK="发言人已经撤回这条消息，内容不再提供。还没有照它做的就不要再做。已经做了什么，就用一句话说明。什么都没有做，就把回答留空。"


async def as_they_stand(messages,turn=None):
    """A message counts as it stands in Feishu, with its files. So the robot has a look before the model reads on, before something
    starts on the PC, now and then while that runs, and before an answer goes out. Without a connection it counts as it came.
    `turn`: in a group it also sees what else was said there."""
    from . import inbox,room
    if not inbox.BOX:return
    async def group():
        try:turn.talk=await room.at(inbox.BOX,turn.chat,turn.first.ctx.get("thread_id") or "").meanwhile(turn.actor)
        except Exception:log.warning("What was said in the group meanwhile comes later")
    await asyncio.gather(inbox.BOX.renew(messages),*([group()] if turn and turn.channel=="group" else []))


def look_again(turn,most=float("inf")):
    """`most`: seconds. A step that changes nothing outside does not wait longer for a slow Feishu. The one after it knows."""
    with delivery.GUARD:
        waiting=[] if turn.finishing else turn.open()
        if not turn.loop or not waiting:return
        if not turn.looks or turn.looks.done():turn.looks=asyncio.run_coroutine_threadsafe(as_they_stand(waiting,turn),turn.loop)
    until=time.monotonic()+most
    while not turn.cancelled and time.monotonic()<until and not concurrent.futures.wait([turn.looks],.25).done:turn.alive=time.monotonic()  # A new picture takes a moment.


def beside(result="",**_):
    """Runs after every tool (lab_shell.py). What was said in the group meanwhile is stored with its result, whatever that is. It
    is no word of the person who waits for the answer. So nothing that the model has asked for is held back for it. It is not what
    the tool has returned either: provider.py takes them apart."""
    try:turn=delivery.find(office.identity())
    except office.Problem:turn=None
    if not turn or turn.finishing or turn.cancelled or turn.channel!="group" or not isinstance(result,str):return None
    look_again(turn,1);turn.looked=True
    talk,turn.talk=turn.talk,None
    said=talk and talk()
    return f"{result}\n\n{said}" if said else None


def take(turn):
    """What is new, as a row of the conversation in the words of Hermes."""
    if turn.looked:turn.looked=False
    else:look_again(turn,1)
    with delivery.GUARD:
        new=[] if turn.finishing else fresh(turn)
        for m in new:m.seen=True
    if not new:return None
    try:
        from agent.prompt_builder import steer_user_row
        return steer_user_row(rows(new,lambda m:after_break(turn,m)))
    except Exception:
        for m in new:m.seen=False
        raise


STILL="较早的对话已经整理成摘要。还没有回答的消息都在这里，原话如下，接着做完。"


def restated(original,compressor,talk,last):
    """A summary has taken the place of what was said before. Hermes adds the last message of the person again, word for word.
    Here several can wait for an answer, and the last one may have it already. So the model gets all those that wait."""
    try:turn=delivery.find(office.identity())
    except office.Problem:turn=None
    end=str(talk[-1].get("content") or "") if talk and talk[-1].get("role")=="user" else ""
    if not turn or not turn.began or turn.first.text and turn.first.text in end:return original(compressor,talk,last)
    from agent.message_metadata import mark_inflight_restatement
    from session_rules.turns import _INFLIGHT_TASK_REPLAY_HEADER as header
    with delivery.GUARD:waiting=[m for m in turn.open() if m.seen]
    at=max((i for i,r in enumerate(talk) if compressor._is_context_summary_message(r)),default=None)
    if at is None or not waiting:return talk
    row={"role":"user","content":header+"\n"+rows(waiting,lambda m:[by_gateway(STILL)] if m is waiting[0] else [])}
    mark_inflight_restatement(row)
    return talk if any(r.get("content")==row["content"] for r in talk[at+1:]) else [*talk,row]


def opening(**kwargs):
    """Hermes puts the question together. What was added since it came in belongs to it, and is stored with it."""
    try:
        turn=delivery.find(office.identity())
        if turn:
            delivery.start(turn)
            row=take(turn)
            said=[*after_break(turn,turn.first),*([row["content"]] if row else [])]
            if said:return {"context":"\n\n".join(said)}
    except office.Problem:pass
    except Exception:log.warning("Words said before the first step wait for the next one")
    return None


def hand_over(turn,request):
    """Runs before every step of the model. Hermes only ever appends to a conversation, and never two rows of a person in
    a row. So new words follow the result of the last step. Before the first one there is none, and they wait for it."""
    for j in own(turn):
        if j.done.is_set() and j.taken:forget(j)  # The model has its result in front of it, and Hermes has stored it.
    with delivery.GUARD:
        if turn.finishing:return
        delivery.start(turn)
        turn.alive=time.monotonic()
        for m in turn.open():
            m.stage=""
            m.files.clear()  # A new step can change every file.
    if request["messages"][-1].get("role")=="user":return
    row=take(turn)
    if row:
        request["messages"].append(row)
        request["api_messages"].append({"role":"user","content":row["content"]})


def addressed(adapter,event):
    """A person who may use the robot has written this to it."""
    src=event.source
    if getattr(src,"is_bot",False) or getattr(event,"internal",False):return False
    raw=getattr(getattr(getattr(event,"raw_message",None),"event",None),"message",None)
    if not raw or not getattr(event,"message_id",None) or raw.message_id!=event.message_id:return False
    if getattr(raw,"chat_type","")=="group" and not adapter._mentions_self(raw):return False
    return office.authorized({"user_id":getattr(src,"user_id",""),"chat_id":getattr(src,"chat_id",""),"chat_type":getattr(src,"chat_type","")})


def mine(adapter,event):
    """The answers this person still waits for in this conversation, oldest first."""
    if not addressed(adapter,event):return []
    src,session=event.source,adapter._event_session_key(event)
    with delivery.GUARD:
        return sorted((t for t in delivery.TURNS.values() if t.actor==src.user_id and t.chat==src.chat_id and
            t.session==session and not t.finishing),key=lambda t:t.order)


# What can be typed for the program itself. lab_shell.py carries it out.
TYPED=re.compile(r"!run\s.*|!(?:bg|jobs|job|get|share)(?:\s.*)?|!hermes(?:\s+(?:status|apply|reload|rollback))?|!feishu|"
                 r"!(?:共享记忆|待核实|(?:采纳|遗忘)\s+[0-9a-f]{16})",re.S)


def command(text):
    """A line that the program or Hermes carries out as it stands. Everything else is for the model, whatever it begins with,
    also the other commands of Hermes: as it is set up here (config.yaml) it would only refuse them."""
    text=attachments.words(text)
    return bool(TYPED.fullmatch(text)) or text.lower() in ("/stop","/help","/whoami")


def stops(text):
    """The command that ends everything at once, as Esc does in Codex. What is said in words is for the model."""
    return attachments.words(str(text or "")).strip().lower()=="/stop"


async def follow(adapter,event):
    """A message whose author waits for an answer belongs to that turn. True: it is taken care of here."""
    text=(getattr(event,"text","") or "").strip()
    stop=stops(text)
    if not text or command(text) and not stop or not addressed(adapter,event):return False
    turns=mine(adapter,event)
    ends=at_work(delivery.message(event).ctx) if stop else []
    for j in ends:j.end()
    if not turns:
        if ends:spawn(say_stopped(adapter,delivery.known(event),ends))
        return bool(ends)
    if any(m.mid==event.message_id for t in turns for m in t.all()):return True
    turn=next((t for t in turns if t.began),turns[0])
    with delivery.GUARD:
        if turn.finishing or turn.cancelled and not stop:return False
        m=delivery.known(event,next(NUMBER))
        turn.added.append(m)
        if stop:
            m.seen=True  # It needs no model.
            for t in turns:t.cancelled,t.ends=True,ends
    spawn(delivery.status(adapter,m,*view(turn,m,{})))
    for t in turns if stop else ():
        try:await asyncio.to_thread(control,t,"stop")
        except Exception:log.warning("A running model request could not be told to stop")
    log.info("Feishu running turn: a message was added after %ds",time.monotonic()-turn.first.started)
    return True


async def say_stopped(adapter,m,jobs):
    """The answer was out already, and its task went on."""
    await delivery.render(adapter,m,await stopped(jobs),[])


async def go_in(adapter,event):
    """One place decides, whatever Hermes takes for busy: what is said while an answer is under way belongs to that
    answer, or gets one of its own. Hermes takes a message on in a task of its own. The next one waits until that has
    begun, otherwise it could come first."""
    try:
        if await follow(adapter,event):return
    except Exception:log.exception("A Feishu message goes its normal way")
    known=event._labtwin_known=asyncio.Event()
    at_it=lambda:getattr(adapter,"_session_tasks",{}).get(adapter._event_session_key(event))
    before=at_it()
    await adapter._handle_message_with_guards(event)
    task=at_it()
    if task and task is not before:
        begun=asyncio.ensure_future(known.wait())
        await asyncio.wait([begun,task],return_when=asyncio.FIRST_COMPLETED)
        begun.cancel()


# --- What runs for longer than a question to the model --------------------------------------------------------------------

@contextlib.contextmanager
def place(job,slots):
    """One of the places for what may take long. What is not wanted any more does not go on waiting for one."""
    while slots and not slots.acquire(timeout=.5):
        if job and job.over:raise office.Problem("已结束，没有执行。")
    try:yield
    finally:
        if slots:slots.release()


class Job:
    """A command, a helper, a report or a local operation. Its result reaches the model, or else the chat."""
    def __init__(self,ctx,kind,work,turn=None,slots=None,m=None,id=None,about=""):
        self.id,self.about=id or secrets.token_hex(6)," ".join(about.split())[:200]
        self.ctx,self.kind,self.work,self.turn,self.slots=dict(ctx),kind,work,turn,slots
        self.m,self.mid=m,m.mid if m else ""  # The message it is for.
        self.target=delivery.background_target(ctx)
        self.state,self.created,self.began="待运行",int(time.time()),time.monotonic()
        self.words=[]  # For a helper at work. None: it has written its last step.
        self.now={}  # What it has said, what it does, and the script it runs.
        self.read=""  # What of it the main agent knows.
        self.result=None
        self.taken=self.delivered=self.over=self.ending=False
        self.noted=False  # The next run of the robot finds it.
        self.line=None  # The request it waits for.
        self.done=threading.Event()
        owner=office.workspace_id(ctx)
        with office.LOCK:
            jobs=office.JOBS
            for key in [k for k,v in jobs.items() if v.done.is_set() and (v.taken or v.delivered)][:max(0,len(jobs)-127)]:jobs.pop(key)
            if slots and sum(v.slots is not None and v.state in ("排队中","运行中") for v in jobs.values())>=16:
                raise office.Problem("后台队列已满，请稍后提交。")
            jobs[owner,self.id]=self

    def start(self):
        with office.LOCK:
            if self.state!="待运行":return
            self.state,self.began="排队中" if self.slots else "运行中",time.monotonic()
        # The identity of the sender travels with the context, never with an argument of the model.
        threading.Thread(target=contextvars.copy_context().run,args=(self.run,),daemon=True).start()

    def end(self):
        """Its result is not wanted any more. The computer removes the container it runs in and then answers, so it is
        `done` when it has really ended. What works on the PC itself does not end with the connection. It is told to stop.
        What has never begun is over at once."""
        with office.LOCK:
            self.taken=self.over=True
            line,first=self.line,not self.ending
            self.ending=True
            if self.state=="待运行":
                self.state,self.result="已结束",{"error":"已结束，没有执行。"}
                self.done.set()
        if self.kind in OUTSIDE:
            if first and self.state=="运行中":threading.Thread(target=self.halt,daemon=True).start()
        elif line:
            with contextlib.suppress(OSError):line.shutdown(socket.SHUT_WR)

    def halt(self):
        """The task itself answers when it has stopped. Until then it is told again: a request can get lost with its connection."""
        while not self.done.is_set():
            self.tell("stop")
            self.done.wait(5)

    def tell(self,op,text="-"):
        """To a task on the PC. The words of the person, or that it shall stop."""
        try:return research.tell_pc(self,op,text)
        except Exception:return {"error":"暂时联系不上这台电脑。"}

    def run(self):
        WORK.set(self)
        try:
            with place(self,self.slots):
                if self.over:raise office.Problem("已结束，没有执行。")
                self.state="运行中"
                if not office.authorized(self.ctx):raise office.Problem("当前会话未授权。")
                result=json.loads(self.work(self))
        except office.Problem as e:result={"error":str(e)}
        except Exception:result={"error":"没有收到完整的结果。请先核对已有文件，不要重复有副作用的操作。"}
        with office.LOCK:
            self.result=result
            self.state="已结束" if self.over else "超时" if result.get("timed_out") else "失败" if result.get("error") or result.get("status") else "已完成"
            self.done.set()
            report=self.turn is None and not self.taken
        if report:self.report()
        elif self.over:forget(self)

    def report(self):
        """Nobody waits for the result any more. It goes to the chat it was asked for in, as soon as Feishu can be reached."""
        from . import inbox
        if self.m and self.m.quiet and self.m.result is None:return forget(self)  # The robot has said nothing there.
        r,until=self.result,time.time()+inbox.KEPT
        with contextlib.suppress(Exception):remember(self)
        text="任务 "+self.id+" · "+self.state+(" · 退出码 "+str(r["status"]) if "status" in r else "")+"\n"+str(self.view(True)["output"])
        for n,seconds in enumerate(itertools.chain((5,15),itertools.repeat(60))):
            if self.taken:return  # The model has asked for it.
            if not office.authorized(self.ctx) or time.time()>until:return forget(self)
            try:
                if self.target:
                    said=delivery.send_background(self.target,text,r.get("files") or [],
                        lambda path:office.work_file(path,ctx=self.ctx),lambda:office.authorized(self.ctx),self.id,n<4)
                else:
                    if r.get("files"):text+="\n结果文件在工作目录："+"、".join(r["files"])
                    office.execute({"op":"reply","message_id":self.ctx["message_id"],"text":text},self.ctx)
                    said=True
            except Exception:said=None if self.target else False
            if said is not None:break
            time.sleep(seconds)
        self.delivered=said
        if said:forget(self)
        else:log.warning("Feishu does not take the result of a finished task. It stays in the list of tasks")

    def view(self,chat=False):
        """chat: for a person, who does not need what the PC explains to the model about its own words."""
        r=self.result or {}
        said="\n".join(str(r[k]) for k in ("result","report","output","stderr","error") if r.get(k))
        if r.get("note") and not (chat and self.kind in ("lab_computer","lab_mcp")):said+="\n"+str(r["note"])
        if beside:=besides([r]):said+="\n"+beside
        if left:=r.get("left_on_this_pc"):said+=f"\n还有 {left['files']} 个文件没有发过来，在这台电脑的 {r.get('folder')}"
        if r.get("not_received"):said+="\n这些文件没有收下，还在这台电脑的 "+str(r.get("folder"))+"："+"、".join(r["not_received"])
        if self.state=="运行中":
            now=shown(self)
            said="\n".join(now.get("words") or []) or str(now.get("output") or "")
        if r.get("warning"):said+="\n"+str(r["warning"])
        return {"task":self.id,"state":self.state,"created":self.created,"status":r.get("status"),"files":r.get("files") or [],
                "output":research.clip(office.redact(said),6000).replace("MEDIA:","MEDIA："),"delivered":self.delivered}


def own(turn):
    with office.LOCK:return [j for j in office.JOBS.values() if j.turn is turn]


def here(ctx):
    owner=office.workspace_id(ctx)
    with office.LOCK:return [j for (place,_),j in office.JOBS.items() if place==owner]


def at_work(ctx):
    """What goes on for this conversation, also if the answer is out already."""
    return [j for j in here(ctx) if j.state in ("排队中","运行中") and not j.done.is_set()]


def works_for(who,chat,thread):
    """Something goes on in this group or topic for this person: an answer they wait for, or a task whose answer is out already."""
    ctx=delivery.addressed(who,chat,"group",thread,"").ctx
    with delivery.GUARD:turns=[t for t in delivery.TURNS.values() if t.actor==who and t.chat==chat and (t.first.ctx.get("thread_id") or "")==thread and not t.finishing]
    return bool(turns or office.authorized(ctx) and at_work(ctx))


def besides(results):
    """What else a person has to know of work on the PC: what still runs there, and what has ended with a connection."""
    def named(key):return "、".join(list(dict.fromkeys(str(p) for r in results for p in r.get(key) or []))[:8])
    runs,left,ended=named("still_running"),named("left_running"),named("ended_with_it")
    return (("任务启动的这些程序还在运行："+runs+"。" if runs else "")+("留在后台的这些还在运行："+left+"。" if left else "")+
        ("所用的 MCP 连接也关了"+("，跟着结束的有："+ended if ended else "")+"。仪器的输出可能随之关掉，也可能还开着，请核对。" if any(r.get("connection_closed") for r in results) else ""))


async def stopped(jobs):
    """What is certain after a stop. The PC has a few seconds to confirm it. It ends what the robot itself does there. What was
    begun in another program, for example a scan of an instrument, belongs to that program."""
    until=time.monotonic()+12
    while not all(j.done.is_set() for j in jobs) and time.monotonic()<until:await asyncio.sleep(.1)
    if not all(j.done.is_set() for j in jobs):return "已经要求停止，但电脑还没有确认，上面的任务可能还在运行。请到电脑前核对。"
    outside=[j for j in jobs if j.kind in OUTSIDE]
    return ("已停止。已经完成的操作不会撤销。"+besides([j.result or {} for j in outside])+
        ("已经在别的程序里开始的事，例如仪器正在做的扫描，可能还在继续，要停它请直接说。" if outside else ""))


# What works on the PC does not need the robot. It is written down before it begins, and crossed out when its result has been
# read or sent. So whatever breaks in between, the next run of the robot finds it again. What works in the container ends with
# the robot. It is written down when its round is over, so that the next run can say in the chat that it is gone. A result that
# nobody waits for is written down too, until Feishu has it.
LEFT=object()  # Its question is asked again. That turn takes it over.


def remember(job):
    from . import inbox
    with office.LOCK:
        if job.done.is_set() and (job.taken or job.delivered):return
        job.noted=True
        note={"id":job.id,"kind":job.kind,"ctx":job.ctx,"tenant":audience.proof(job.ctx["user_id"],job.ctx["chat_id"]),"about":job.about,
              "for":job.mid,"place":list(job.target[2:]) if job.target else None,"result":job.result if job.done.is_set() else None}
        written=inbox.store().do("insert or replace into tasks values(?,?)",job.id,json.dumps(note,ensure_ascii=False))
    written.result()


def forget(job):
    """Nobody needs its result any more."""
    from . import inbox
    with office.LOCK:
        job.taken=True
        if job.noted:job.noted=False;inbox.store().do("delete from tasks where id=?",job.id)


def gone(job):
    return office.encode({"error":"机器人重新启动时，它中断了，没有做完。需要的话请再说一次。内容："+job.about})


def recover(box,note):
    """At the first connection of a run, before the open questions are asked again."""
    from . import inbox
    ctx=note["ctx"]
    audience.permitted(ctx["user_id"],ctx["chat_id"],ctx.get("chat_type",""),note.get("tenant") or None)
    work=(lambda job:office.encode(note["result"])) if note.get("result") else research.again if note["kind"] in OUTSIDE else gone
    try:job=Job(ctx,note["kind"],work,id=note["id"],about=note["about"])
    except office.Problem:  # The PC ends it by itself when the right is gone.
        inbox.store().do("delete from tasks where id=?",note["id"])
        return
    job.mid,job.noted=note["for"],True
    if note["place"]:job.target=(asyncio.get_running_loop(),box.adapter,*note["place"])
    row=box.open.get(job.mid)
    if row and not row.answer:job.turn=LEFT
    job.start()


def left_by(mid):
    with office.LOCK:return [j for j in office.JOBS.values() if j.turn is LEFT and j.mid==mid]


def after_break(turn,m):
    """For a message that is asked again: that it is, or that it reads otherwise now, and what the last run has begun for it on the
    PC. The model may have read the result of the last step before the break. Nobody knows that."""
    said=[] if m.gone else [*[AGAIN]*m.again,*[CHANGED]*m.changed]
    jobs=left_by(m.mid)
    for j in jobs:j.turn,j.m=turn,m
    if jobs:
        said.append("机器人中断之前，为它在这台电脑上开始过下面的任务，它们的结果你可能还没有读到。用 lab_task 的 wait 取结果，不要重新开始：\n"+
            "\n".join(f"- 任务号 {j.id}，{j.kind}，{'已经结束' if j.done.is_set() else '还在运行'}。内容：{j.about}" for j in jobs))
    return [by_gateway("\n".join(said))] if said else []


def let_go(mid):
    """The question is closed. If no turn has taken over what the last run began for it, that reports to the chat itself."""
    with office.LOCK:
        jobs=left_by(mid)
        for j in jobs:j.turn=None
        ready=[j for j in jobs if j.done.is_set() and not j.taken]
    for j in ready:threading.Thread(target=j.report,daemon=True).start()


def ended(turn,job=None):
    """What else has finished in this turn. The model gets it together with the next result, whatever that is, as much as fits
    beside that. The rest comes with the one after it."""
    out=[];room=office.WHOLE-(len(office.encode(job.result)) if job and job.done.is_set() else 0)
    for j in own(turn):
        if j is job or not j.done.is_set() or j.taken:continue
        one=office.fitting({"task":j.id,"for":j.m.n if j.m else 0,**j.result},office.WHOLE//2)
        room-=len(office.encode(one))
        if room<0 and (out or job and job.done.is_set()):break
        j.taken=True;out.append(one)
    return {"finished":out} if out else {}


def shown(job):
    """What is known of work that still runs: the end of what its script has printed (runner.py, machine.rs), or what a sub-agent has
    said and does."""
    try:pc=research.post("live",{"op":"pc","token":"0"*32},4)["pc"]
    except Exception:pc={}
    return {**job.now,**(pc.get(job.now.get("script") or job.id) or {})}


def so_far(job):
    """How far it is, for whoever waits for it. Of the words of a sub-agent only what is new since the last look."""
    if job.done.is_set():return {}
    now=shown(job)
    said=office.redact("\n".join(now.get("words") or []))
    new=said.removeprefix(job.read) if said.startswith(job.read) else said
    job.read=said
    known={"said":new.strip()[-4000:],"doing":office.redact(str(now.get("doing") or ""))[:600],"output":office.redact(str(now.get("output") or ""))}
    return {"seconds":int(time.monotonic()-job.began),**({"queued":True} if job.state=="排队中" else {}),
            **({k:v for k,v in known.items() if v} or {"output":""})}


def watch(job,over,news,most=None):
    """Waits until the work is done, and at first for LOOK seconds at the longest, then for as long as it has taken already. `most`:
    the model has said for how many seconds. `news`: something else that whoever waits has to know. `over`: nobody waits any more."""
    job.start()
    now=time.monotonic()
    until=now+(max(LOOK,now-job.began) if most is None else most)
    while not job.done.wait(.25):
        now=time.monotonic()
        if over() or now>=until or now-job.began>LOOK and news():return False
    return True


GOES_ON="它还在继续，没有受影响，不用再启动一次。已经够用就接着往下做。还要它的结果，用 lab_task 的 wait。不再需要，用 drop 结束它和它启动的程序。"


def wait(job,turn,most=None):
    """The result for the main agent, or how far it is."""
    if job.state=="待运行" and job.kind in READ_FIRST:
        look_again(turn)
        if fresh(turn):return {"held":job.id,"note":"还没有开始，因为发言人又写了话，或者改了、撤回了消息。这一步仍然要做，就用 wait 开始并等结果。要改就另写一步。"}
    looked=time.monotonic()
    def news():
        nonlocal looked
        if time.monotonic()-looked>2*LOOK:
            look_again(turn)
            looked=time.monotonic()
        return fresh(turn) or any(j is not job and j.done.is_set() and not j.taken for j in own(turn))
    if watch(job,lambda:turn.cancelled,news,most):
        job.taken=True
        job.result=office.fitting(job.result)
        return {**job.result,**ended(turn,job)}
    if turn.cancelled:return {"error":"任务已停止。"}
    return {"running":job.id,**so_far(job),**ended(turn,job),"note":GOES_ON}


def focus(turn):
    """The message that the step just written is for."""
    try:turn.to=control(turn).get("to") or 0
    except Exception:pass
    return turn.at(turn.to)


def chosen(seconds):
    """For how long the model wants to wait, if it has said so. With 0 it only has a look."""
    return max(1,seconds) if isinstance(seconds,(int,float)) and not isinstance(seconds,bool) and seconds>=0 else None


def patient(kind,handler):
    """A tool that lets the conversation go on while it works."""
    def call(args,**kwargs):
        try:
            ctx=office.identity()
            turn=delivery.find(ctx)
            if not turn:return handler(args,**kwargs)
            if turn.cancelled:return office.encode({"error":"任务已停止。"})
            m=focus(turn)
            slots=office.BACKGROUND_SLOTS if kind=="lab_shell" and (chosen(args.get("timeout")) or LONG)>LONG else None
            about=next((args[k] for k in ("task","command","request","source") if isinstance(args.get(k),str)),"")
            return office.encode(wait(Job(ctx,kind,lambda job:handler(args,job=job,**kwargs),turn,slots,m=m,about=about),turn))
        except office.Problem as e:return office.encode({"error":str(e)})
    return functools.wraps(handler)(call)


def drop(job):
    job.end()
    if job.state=="运行中" and not job.done.wait(20):
        return {"running":job.id,"note":"已经要求结束，电脑还没有确认它停下。用 wait 等确认，确认之前不要说已经停了。"}
    # What was done on the PC before that stays done.
    return {"ended":job.id,**(job.result or {} if job.kind in OUTSIDE else {})}


def ask_job(op,ctx,task,text="",seconds=None):
    turn=delivery.find(ctx)
    job=office.job_of(ctx,task)
    m=focus(turn) if turn else None
    if op!="wait" and job.kind in OUTSIDE and m and m.quiet:raise office.Problem("这条消息没有让你做事，不能为它改动电脑上的任务。")
    if op=="drop":return drop(job)
    if op=="tell":
        if job.kind not in ("lab_delegate","lab_computer") or job.done.is_set():raise office.Problem("只有还在运行的子 agent 能收到补充。")
        if not isinstance(text,str) or not 0<len(text.strip())<=20000:raise office.Problem("请写明要补充的内容。")
        if job.kind=="lab_computer":
            if error:=job.tell("tell",text).get("error"):raise office.Problem(error)
        else:
            with office.LOCK:
                if job.words is None:raise office.Problem("它刚刚写完最后一步，收不到补充了。用 wait 取结果，再决定要不要另派。")
                job.words.append(text)
        return {"told":job.id,"note":"它会在下一步看到。"}
    if not turn:return job.view()
    job.turn=turn
    if not m.quiet and job.m is not m:
        job.m,job.mid=m,m.mid  # Its result is for somebody who waits for it.
        if job.noted:remember(job)
    return wait(job,turn,chosen(seconds))


def answer(args,**kwargs):
    """provider.py turns an answer into this call while other messages are still open. The last answer ends the turn."""
    try:
        turn=delivery.find(office.identity())
        if not turn or turn.finishing or turn.cancelled:return office.encode({"error":"任务已停止。"})
        m,text,files=turn.at(args.get("to")),str(args.get("text") or ""),args.get("files") or []
        look_again(turn)
        if not m.seen:return office.encode({"held":m.n,"note":"这条回答还没有发出，因为发言人刚刚改了或者撤回了这条消息。"})
        said=m.quiet and asyncio.run_coroutine_threadsafe(delivery.anew(m,text,files),turn.loop).result(60)
        if said:return office.encode({"held":m.n,"text":attachments.words(m.text)[:500],"note":said})
        if said is not None:delivery.answer(turn,m,text,files)
        running=[{"task":j.id,"for":j.m.n if j.m else 0} for j in own(turn) if not j.done.is_set() and j.state!="待运行"]
        return office.encode({"answered":m.n,"open":[{"n":x.n,"text":attachments.words(x.text)[:500]} for x in turn.open() if x.seen],
                              **({"running":running} if running else {}),**ended(turn)})
    except office.Problem as e:return office.encode({"error":str(e)})


def close(turn,down=False):
    """The answer is out. What still runs, or has ended without being read, reports to the chat. If the robot goes down,
    the question is asked again, and its answer will say it."""
    with office.LOCK:
        left=own(turn)
        for j in left:
            j.turn=None
            j.taken|=down
            # What works on the PC does not need the robot. It is there when the robot comes back.
            if turn.cancelled or down and j.kind not in OUTSIDE or j.state=="待运行":j.end()
        ready=[j for j in left if j.done.is_set() and not j.taken]
    for j in left if not down else ():
        if j.done.is_set() and j.taken:forget(j)
        elif not j.done.is_set() and not j.over and not j.noted and not (j.m and j.m.quiet and j.m.result is None):
            with contextlib.suppress(Exception):remember(j)
    for j in ready:threading.Thread(target=j.report,daemon=True).start()
    turn.place=""
    # Hermes can let go of an answer while its agent still works. After a stop that agent gets nothing more.
    control(turn,"stop" if turn.cancelled or down else "close")


# --- The card ------------------------------------------------------------------------------------------------------------

def control(turn,op="status"):
    """With it goes for the PC which conversations are in a round. It asks all the time while there is one."""
    with delivery.GUARD:rounds=[time.monotonic(),sorted({t.place for t in delivery.TURNS.values() if t.place})]
    return research.post("live",{"op":op,"token":turn.token,"rounds":rounds},4)


def preview(text):return delivery.clean(text) if isinstance(text,str) else ""


def view(turn,m,state):
    """The card of one message while its answer is not there yet, and a plain line in case Feishu refuses that."""
    if turn.cancelled:return ("正在停止…",)
    if not turn.began and turn.waits:return ("已收到，前一条回答发完就开始。",)
    if not m.seen:return ("已收到，手上这一步做完就看。",)
    here=turn.at(state.get("to",turn.to)) is m  # The step under way is for this message, or else the last one was.
    step=state.get("step") or {}
    if step.get("to")!=m.n:step={}  # For example the answer to another message that has just gone out.
    text=preview(step.get("text"))
    if text:
        from . import cards
        return cards.draft(text)+"\n\n…","正在写回答"
    said=(state.get("say") or {}).get(str(m.n))
    job=next((j for j in reversed(own(turn)) if j.m is m and j.state in ("运行中","排队中")),None)
    doing=m.stage or ("" if not job else "前面有别的长时间计算，正在排队" if job.state=="排队中" else RUNNING.get(job.kind,"正在等后台任务"))
    if job and job.kind=="lab_delegate":
        helper=(state.get("helpers") or {}).get(job.id) or {}
        said=(helper.get("say") or {}).get("0") or said
        doing=helper.get("away") or doing
    if job and job.kind in ("lab_computer","lab_mcp"):
        pc=(state.get("pc") or {}).get(job.id) or {}
        said="\n".join(filter(None,map(preview,pc.get("words") or []))) or said
        if now:=preview(pc.get("doing")):doing+="（"+now[:80]+"）"
    said=preview(said)
    if here and state.get("waits"):doing="前面还有别的任务，正在排队"
    if here and state.get("away"):doing=state["away"]
    if step.get("action") in WRITING:
        lines=int(step.get("lines") or 0)//5*5
        doing=WRITING[step["action"]]+(f"，已写 {lines} 行" if lines else "")
    if not doing and not here:
        line="正在回应你的另一条消息，随后接着做这条。" if said else "已看到。正在处理你的另一条消息，随后就是这条。"
        return (said+"\n\n" if said else "")+line,line
    mins,s=divmod(int(time.monotonic()-m.started)//10*10,60)
    doing=(doing or "正在思考")+(" · 已用 "+(f"{mins} 分 " if mins else "")+f"{s} 秒" if mins or s else "…")
    return (said+"\n\n" if said else "")+doing,doing


def model_stage(text):
    try:delivery.stage(office.identity(),text)
    except office.Problem:pass


def aux_start(aux_task="",**kwargs):
    """Hermes also makes this summary ahead of time, in a thread of its own. Nobody waits for that one."""
    ahead=threading.current_thread().name=="compaction-prepare"
    try:turn=None if ahead else delivery.find(office.identity())
    except office.Problem:turn=None
    await_models(turn,limit=600)
    if aux_task=="compression" and not ahead:model_stage("正在整理较长的对话")


def install(cls):
    if getattr(cls,"_labtwin_live",False):return
    original=cls._handle_message_while_active
    async def busy(self,event,session_key):
        """A message that Hermes puts in its queue. Hermes only opens it when it starts, and then without the data
        that Feishu sent. Take it on now: it shows at once that it waits, and it streams and sends files like any other."""
        if not self._shared_runtime_owns_input(event):return await original(self,event,session_key)
        event._labtwin_waits=True
        try:await feishu_link.processing(self,"on_processing_start",event)
        except Exception:log.warning("A queued Feishu message has no card")
        async def goes_in():
            try:await original(self,event,session_key)
            finally:spawn(refused(self,event))
        # A typed line never gets into that queue. Hermes waits until it is carried out, and lets nobody into the chat meanwhile.
        if command(event.text):spawn(goes_in())
        else:await goes_in()
    async def refused(self,event):
        for _ in range(20):
            if getattr(event,"_gateway_accepted",False):return
            await asyncio.sleep(.25)
        await feishu_link.processing(self,"on_processing_complete",event,"DROPPED")
    cls._handle_message_while_active=busy
    # Hermes would join two waiting messages of one person and keep the id of one. follow() has already decided.
    cls._is_queue_text_debounce_candidate=lambda self,event:False
    cls._labtwin_live=True
