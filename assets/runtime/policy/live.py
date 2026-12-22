"""Messages, long work and the card of a running Feishu turn. The same rules hold for every message and every tool.

1. What a person writes while an answer is under way is added to it under a number. The model decides what it means.
2. Every message gets an answer. One that an answer does not name as covered is asked again on its own.
3. Nothing that runs blocks the conversation. A tool returns as soon as somebody writes, and its work goes on.
4. The card shows what the model says about its step and what the program knows for certain, nothing else.

The model endpoint is on the same container's loopback interface. A random per-turn key links its state to the turn.
"""
import asyncio
import contextlib
import contextvars
import functools
import itertools
import json
import logging
import re
import secrets
import threading
import time
from . import attachments,delivery,feishu_actions as office,feishu_link,research

log=logging.getLogger(__name__)
STOP={"停","停止","stop"}
NUMBER=itertools.count(1)
PRIVATE=re.compile(r"(?i)app[_ ]?secret|password\s*[:=]|authorization\s*:|bearer\s|(?:sk-|ghp_|github_pat_)\S{10,}|<(?:think|analysis|tool_call)>|(?:^|\s)MEDIA\s*[:：]|/workspace/|\\Users\\")
WRITING={"answer":"正在写回答","shell":"正在写脚本","host":"正在写 Windows 命令","report":"正在写报告","instrument":"正在准备仪器操作",
         "feishu":"正在准备飞书操作","reference":"正在查阅资料","codex":"正在给 Codex 写任务说明","claude":"正在给 Claude Code 写任务说明"}
RUNNING={"lab_shell":"正在运行命令","lab_host":"正在等这台电脑的结果","lab_instrument":"正在等仪器程序的结果",
         "lab_report":"正在排版 PDF","lab_delegate":"编程助手正在计算"}
BACKGROUND=set()


def spawn(coro):
    task=asyncio.create_task(coro)
    BACKGROUND.add(task)
    def complete(f):
        BACKGROUND.discard(f)
        if not f.cancelled() and f.exception():log.warning("Feishu foreground operation did not finish")
    task.add_done_callback(complete)
    return task


def install_model_headers():
    # The pinned Hermes conversation loop builds a fresh request on every
    # model turn. Attach routing only on the loopback model request.
    from agent import conversation_loop as loop
    original=loop.build_api_request
    if getattr(original,"_labtwin_stream",False):return
    @functools.wraps(original)
    def build(agent,**kwargs):
        turn=None
        if str(agent.base_url or "").rstrip("/")=="http://127.0.0.1:18761/v1":
            try:
                turn=delivery.find(office.identity())
                if turn:hand_over(turn,agent,kwargs)
            except office.Problem:pass
            except Exception:log.warning("Words said during a running task wait for the next step")
        built=original(agent,**kwargs)
        if turn and not turn.finishing and isinstance(built.api_kwargs,dict):
            built.api_kwargs["extra_headers"]={**(built.api_kwargs.get("extra_headers") or {}),"X-LabTwin-Turn":turn.token}
        return built
    build._labtwin_stream=True
    loop.build_api_request=build


# --- What is said while the model works ---------------------------------------------------------------------------------

def fresh(turn):
    """What the model has not read yet."""
    return [m for m in turn.added if not m.seen]


def rows(messages):
    """As the model reads them. provider.py knows these rows by their tag."""
    return "\n".join(f'<added n="{m.n}">\n'+m.text.replace("</added","＜/added")+"\n</added>" for m in messages)


def take(turn):
    """The words the model reads next. What it says after that is its reply to them."""
    if not fresh(turn):return []
    try:state=control(turn)
    except Exception:state={}
    with delivery.GUARD:
        new=[] if turn.finishing else fresh(turn)
        for m in new:m.seen=True
        if new:turn.reacts,turn.said,turn.told=True,state.get("said",0),preview(state.get("say"))
    return new


def hand_over(turn,agent,request):
    """Runs before every question to the model. New words become a row of the conversation, so that Hermes keeps them."""
    with delivery.GUARD:
        if turn.finishing:return
        delivery.start(turn)
        turn.stage="正在思考"
        agent._labtwin_turn=turn.token  # One agent serves every turn of a conversation.
        turn.agent=agent
        turn.files.clear()  # A new step can change every file.
    new=take(turn)
    if not new:return
    try:
        from agent.prompt_builder import steer_user_row
        row=steer_user_row(rows(new))
        request["messages"].append(row)
        request["api_messages"].append({"role":"user","content":row["content"]})
    except Exception:
        for m in new:m.seen=False
        raise


def think_again(turn):
    """The model has not written anything yet: it thinks again with the new words. Once it writes, that step is finished
    first and the words are read right after it."""
    agent=turn.agent
    asking=getattr(agent,"_model_request_active",None)
    if getattr(agent,"_labtwin_turn","")!=turn.token or asking is None or not asking.is_set() or control(turn).get("step"):return
    new=take(turn)
    if new and not agent.redirect(rows(new)):
        for m in new:m.seen=False


def mine(adapter,event):
    """The answers this person still waits for in this conversation, oldest first."""
    src=event.source
    if getattr(src,"is_bot",False) or getattr(event,"internal",False):return []
    if getattr(event,"media_urls",None) or getattr(event,"media_types",None):return []
    raw=getattr(getattr(getattr(event,"raw_message",None),"event",None),"message",None)
    if not raw or not getattr(event,"message_id",None) or raw.message_id!=event.message_id:return []
    # Files have been converted to text by attachments.py.
    if getattr(raw,"message_type","text") not in ("text","post") and not getattr(event,"_labtwin_files",0):return []
    if getattr(raw,"chat_type","")=="group" and not adapter._mentions_self(raw):return []
    uid,chat=getattr(src,"user_id",""),getattr(src,"chat_id","")
    if not office.authorized({"user_id":uid,"chat_id":chat,"chat_type":getattr(src,"chat_type","")}):return []
    session=adapter._event_session_key(event)
    with delivery.GUARD:
        return sorted((t for t in delivery.TURNS.values() if t.actor==uid and t.chat==chat and
            t.adapter is adapter and t.session==session and not t.finishing and not t.result),key=lambda t:t.order)


def stops(text):
    """The command that ends everything at once. Any other wording is for the model."""
    return attachments.words(str(text or "")).strip(" \n。.!！~～").lower() in STOP


async def follow(adapter,event):
    """A message whose author waits for an answer belongs to that answer. True: it is taken care of here."""
    text=(getattr(event,"text","") or "").strip()
    if not text or text.startswith(("/","!","！")) or re.fullmatch(r"(?:确认|取消)\s+[0-9a-f]{8}",text):return False
    turns=mine(adapter,event)
    if not turns:return False
    if any(m.event.message_id==event.message_id for t in turns for m in t.added):return True
    if stops(text):
        for t in turns:
            t.cancelled=True
            try:await asyncio.to_thread(control,t,"stop")
            except Exception:log.warning("A running model request could not be told to stop")
            t.at,t.buried=event.message_id,True
        return True
    turn=next((t for t in turns if t.began),turns[0])
    with delivery.GUARD:
        if turn.finishing or turn.cancelled or turn.result:return False
        turn.added.append(delivery.Added(next(NUMBER),event,text))
        turn.at,turn.buried=event.message_id,True  # The card goes on below these words.
    log.info("Feishu running turn: a message was added after %ds",time.monotonic()-turn.started)
    spawn(asyncio.to_thread(think_again,turn))
    return True


# --- What runs for longer than a question to the model --------------------------------------------------------------------

class Job:
    """A command, a helper, a report or a local operation. Its result reaches the model, or else the chat."""
    def __init__(self,ctx,kind,work,turn=None,slots=None):
        self.id=secrets.token_hex(6)
        self.ctx,self.kind,self.work,self.turn,self.slots=dict(ctx),kind,work,turn,slots
        self.target=delivery.background_target(ctx)
        self.state,self.created="待运行",int(time.time())
        self.words=[]  # For a helper at work.
        self.result=None
        self.taken=self.delivered=False
        self.done=threading.Event()
        owner=office.workspace_id(ctx)
        with office.LOCK:
            jobs=office.JOBS
            for key in [k for k,v in jobs.items() if v.done.is_set()][:max(0,len(jobs)-127)]:jobs.pop(key)
            if slots and sum(v.slots is not None and v.state in ("排队中","运行中") for v in jobs.values())>=16:
                raise office.Problem("后台队列已满，请稍后提交。")
            jobs[owner,self.id]=self

    def start(self):
        with office.LOCK:
            if self.state!="待运行":return
            self.state="排队中" if self.slots else "运行中"
        # The identity of the sender travels with the context, never with an argument of the model.
        threading.Thread(target=contextvars.copy_context().run,args=(self.run,),daemon=True).start()

    def run(self):
        try:
            with self.slots or contextlib.nullcontext():
                self.state="运行中"
                if not office.authorized(self.ctx):raise office.Problem("当前会话未授权。")
                result=json.loads(self.work(self))
        except office.Problem as e:result={"error":str(e)}
        except Exception:result={"error":"没有收到完整的结果。请先核对已有文件，不要重复有副作用的操作。"}
        with office.LOCK:
            self.result=result
            self.state="超时" if result.get("timed_out") else "失败" if result.get("error") or result.get("status") else "已完成"
            self.done.set()
            report=self.turn is None and not self.taken
        if report:self.report()

    def report(self):
        """Nobody waits for the result any more. It goes to the chat it was asked for in."""
        r=self.result
        text="任务 "+self.id+" · "+self.state+(" · 退出码 "+str(r["status"]) if "status" in r else "")+"\n"+str(self.view()["output"])
        try:
            if not office.authorized(self.ctx):return
            if self.target:
                self.delivered=delivery.send_background(self.target,text,r.get("files") or [],
                    lambda path:office.work_file(path,ctx=self.ctx),lambda:office.authorized(self.ctx))
            else:
                if r.get("files"):text+="\n结果文件在工作目录："+"、".join(r["files"])
                office.execute({"op":"reply","message_id":self.ctx["message_id"],"text":text},self.ctx)
                self.delivered=True
        except Exception:log.warning("The result of a finished task stays in the list of tasks")  # Never send twice.

    def view(self):
        r=self.result or {}
        said=str(r.get("result") or r.get("output") or r.get("error") or r.get("note") or "")
        if r.get("warning"):said+="\n"+str(r["warning"])
        return {"task":self.id,"state":self.state,"created":self.created,"status":r.get("status"),"files":r.get("files") or [],
                "output":research.clip(office.redact(said),6000).replace("MEDIA:","MEDIA："),"delivered":self.delivered}


def wait(job,turn):
    """The result, or the news that somebody wrote, whichever comes first."""
    if fresh(turn) and job.state=="待运行":
        return {"held":job.id,"note":"还没有开始。发言人刚写了新的话，先看。如果这一步不受影响，用 wait 开始并等结果，要改就另写一步。"}
    job.start()
    until=time.monotonic()+600
    while not job.done.wait(.25):
        if turn.cancelled:return {"error":"任务已停止。"}
        if fresh(turn):return {"running":job.id,"note":"还在运行，不要重复启动。发言人刚写了新的话，先看，之后可用 wait 继续等结果。"}
        if time.monotonic()>until:return {"running":job.id,"note":"还在运行，不要重复启动。可用 wait 继续等结果。"}
    job.taken=True
    return job.result


def patient(kind,handler):
    """A tool that lets the conversation go on while it works."""
    def call(args,**kwargs):
        try:
            ctx=office.identity()
            turn=delivery.find(ctx)
            if not turn:return handler(args,**kwargs)
            if turn.cancelled:return office.encode({"error":"任务已停止。"})
            delivery.stage(ctx,RUNNING[kind])
            return office.encode(wait(Job(ctx,kind,lambda job:handler(args,job=job,**kwargs),turn),turn))
        except office.Problem as e:return office.encode({"error":str(e)})
        finally:
            if "turn" in locals() and turn:delivery.stage(ctx,"正在思考")
    return functools.wraps(handler)(call)


def ask_job(op,ctx,task,text=""):
    turn=delivery.find(ctx)
    job=office.job_of(ctx,task)
    if op=="tell":
        if job.kind!="lab_delegate" or job.done.is_set():raise office.Problem("只有还在运行的编程助手能收到补充。")
        if not isinstance(text,str) or not 0<len(text.strip())<=20000:raise office.Problem("请写明要补充的内容。")
        job.words.append(text)
        return {"told":job.id,"note":"它会在下一步看到。用 wait 继续等结果。"}
    if not turn:return job.view()
    delivery.stage(ctx,RUNNING.get(job.kind,"正在等后台任务"))
    job.turn=turn
    return wait(job,turn)


def close(turn):
    """The answer is out. What still runs, or has ended without being read, reports to the chat."""
    with office.LOCK:
        left=[j for j in office.JOBS.values() if j.turn is turn]
        for j in left:
            j.turn=None
            if turn.cancelled or j.state=="待运行":j.taken=True
        ready=[j for j in left if j.done.is_set() and not j.taken]
    for j in ready:threading.Thread(target=j.report,daemon=True).start()
    # Hermes can let go of an answer while its agent still works. After a stop that agent gets nothing more.
    control(turn,"stop" if turn.cancelled else "close")


# --- The card ------------------------------------------------------------------------------------------------------------

def control(turn,op="status"):
    return research.post("live",{"op":op,"token":turn.token},4)


def preview(text):
    if not isinstance(text,str) or PRIVATE.search(text):return ""
    # A draft is a plain string. Do not parse images or mention anybody.
    return text.replace("<at ","＜at ").replace("@_all","＠_all")[:4500]


def view(turn,state):
    if turn.cancelled:return "正在停止…"
    if not turn.began and turn.waits:return "已收到，前一条回答发完就开始。"
    if turn.stage==RUNNING["lab_delegate"]:state={**state,**(state.get("helper") or {})}
    step=state.get("step") or {}
    text=preview(step.get("text"))
    if text:return text+"\n\n…"
    doing=turn.stage or "正在思考"
    if step.get("action") in WRITING:
        lines=int(step.get("lines") or 0)//5*5
        doing=WRITING[step["action"]]+(f"，已写 {lines} 行" if lines else "")
    m,s=divmod(int(time.monotonic()-turn.started)//10*10,60)
    doing+=" · 已用 "+(f"{m} 分 " if m else "")+f"{s} 秒" if m or s else "…"
    said="已收到新消息，手上这一步做完就看。" if fresh(turn) else preview(state.get("say"))
    return "\n\n".join(x for x in (said if said!=turn.told else "",doing) if x)


def model_stage(text):
    try:delivery.stage(office.identity(),text)
    except office.Problem:pass


def aux_start(aux_task="",**kwargs):
    if aux_task=="compression":model_stage("正在整理较长的对话")


def install(cls):
    if getattr(cls,"_labtwin_live",False):return
    original=cls._handle_message_while_active
    async def busy(self,event,session_key):
        """A message that Hermes puts in its queue. Hermes only opens it when it starts, and then without the data
        that Feishu sent. Take it on now: it shows at once that it waits, and it streams and sends files like any other."""
        queued=self._shared_runtime_owns_input(event)
        if queued:
            event._labtwin_waits=True
            try:await feishu_link.processing(self,"on_processing_start",event)
            except Exception:log.warning("A queued Feishu message has no card")
        try:return await original(self,event,session_key)
        finally:
            if queued:spawn(refused(self,event))
    async def refused(self,event):
        for _ in range(20):
            if getattr(event,"_gateway_accepted",False):return
            await asyncio.sleep(.25)
        await feishu_link.processing(self,"on_processing_complete",event,"DROPPED")
    cls._handle_message_while_active=busy
    # Hermes would join two waiting messages of one person and keep the id of one. follow() has already decided.
    cls._is_queue_text_debounce_candidate=lambda self,event:False
    cls._labtwin_live=True
