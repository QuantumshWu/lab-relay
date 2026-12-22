"""Feishu turn controls. Only the sender of an active turn can steer it.

The model endpoint is on the same container's loopback interface. A random
per-turn key links previews to the correct reply, independent of subject,
session text, or the order in which concurrent model requests return.
"""
import asyncio
import functools
import logging
import re
import time
from . import attachments,delivery,feishu_actions as office,research

log=logging.getLogger(__name__)
CANCEL=re.compile(r"(?:请|先|快|马上|立即|立刻|帮我|麻烦|please\s+)*(?:(?:停止|结束|终止|中止|取消|暂停|停下|别算了|不用算了|stop|cancel)(?:一下|吧|当前|这次|这个|本次|上一个|刚才的|了|的|任务|计算|运行|生成|执行|操作|重算|回复|it|that|now|\s)*[，,。.!！~～…]*|(?:(?:停(?:一下|下来)?|(?:别|不用)[做跑]了|算了)(?:吧|了)*[，,。.!！~～…]*)+)",re.I)
ACK=re.compile(r"(?:(?:好(?!了)|[嗯恩哦噢喔]|ok(?:ay)?|收到|明白|了解|知道了|懂了|(?:非常|十分|太|多)?感?谢|辛苦|thx|thanks?(?: you)?|got it|[👍👌🙏])(?:[你您了啦的吧啊呀哈呢滴嘞哒🏻-🏿]|大家|老师)*[\s，,。.!！~～…、]*)+",re.I)
STATUS=re.compile(r"(?:进度|还要多久|还在(?:算|跑|做|吗)|现在(?:在|正|到|做|算)|干什么呢|到哪|还没好|卡(?:住|在|哪|了)|怎么样了|跑完了吗|算完了吗|(?:问题|原因|错误|故障|瓶颈|报错|难点)(?:出|是|到底|究竟|出现)?(?:在|是)?哪|为(?:啥|什么).{0,14}(?:慢|久|长时间|没回|不回|不动|没反应)|怎么.{0,8}(?:慢|久|不动|不回)|(?:你|请)?(?:说话|回话|吭声|回个话|回答我|理我)|status\b|how long|still running|what.s taking|where.{0,12}stuck)",re.I)
INSTALL=re.compile(r"安装|装了|要装|在装|装好|在下[载]|install(?:ing|ed)?\b|pip\b",re.I)
QUESTION=re.compile(r"[?？]|吗[！!。]?$|(?:是不是|是否|为什么|怎么回事|干嘛|什么情况|想问|我确认|能解释|啥意思|为啥|what |how |why |are you |did you )",re.I)
EDIT=re.compile(r"^(?:补充|更正|纠正|改为|改成|追加|注意|还有|再加|这次|换成|别再|不要|不用|不需要|先别|别装|算错|请改|把.+改|改一下|instead\b|actually\b|use\b)|(?:参数|条件|单位|步长|初态|颜色|图例|时间).{0,12}(?:改成|改为|用|设为)",re.I)
VALUE=re.compile(r"\d\s*(?:khz|mhz|hz|μs|us|ms|nm)(?![a-z])",re.I)
CHANGE=re.compile(r"[改换设调](?:置|整)?[成为到用]|(?:能|可以|能不能|可不可以|能否|可否)(?:用|按|取|把)|(?:好|行|可以)[吗么][?？。]*$|\b(?:can|could|would|please)\b.{0,16}\b(?:use|set|change|make)\b",re.I)
NEW=re.compile(r"^(?:另外(?:一个|帮|请)|另开|开个新|新任务|下一个任务|另一个任务(?!.{0,6}(?:怎么样|进度|到哪|完了|好了|呢))|顺便帮|新问题|separate task|new task)",re.I)
PRIVATE=re.compile(r"(?i)app[_ ]?secret|password\s*[:=]|authorization\s*:|bearer\s|(?:sk-|ghp_|github_pat_)\S{10,}|<(?:think|analysis|tool_call)>|(?:^|\s)MEDIA\s*[:：]|/workspace/|\\Users\\")
PACKAGES=re.compile(r"(?i)(?:^|[\s/])(?:pip(?:3(?:\.\d+)?)?|uv\s+pip|conda|mamba|apt(?:-get)?)\s+(?:-[^\s]+\s+)*install(?:\s+([^\n;&|]+))?")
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
        built=original(agent,**kwargs)
        try:
            if str(agent.base_url or "").rstrip("/")=="http://127.0.0.1:18761/v1":
                ctx=office.identity()
                turn=delivery.find(ctx)
                if turn and not turn.finishing and isinstance(built.api_kwargs,dict):
                    headers=dict(built.api_kwargs.get("extra_headers") or {})
                    headers["X-LabTwin-Turn"]=turn.token
                    built.api_kwargs["extra_headers"]=headers
        except Exception:
            log.debug("No Feishu delivery attached to this model call")
        return built
    build._labtwin_stream=True
    loop.build_api_request=build


def control(turn,op="status",**args):
    return research.post("live",{"op":op,"token":turn.token,**args},4)


def preview(text):
    if not isinstance(text,str) or PRIVATE.search(text):return ""
    # A draft is a plain string. Do not parse images or mention anybody.
    return text.replace("<at ","＜at ").replace("@_all","＠_all")[:4500]


def model_stage(text):
    try:ctx=office.identity()
    except office.Problem:return
    delivery.stage(ctx,text)


def model_start(**kwargs):
    model_stage("Hermes 正在等待模型回复…")


def aux_start(aux_task="",**kwargs):
    if aux_task=="compression":
        model_stage("Hermes 正在压缩长对话，尚未开始下一步…")


def aux_end(aux_task="",**kwargs):
    if aux_task=="compression":
        model_stage("长对话整理已返回，正在准备下一步…")


def command_start(ctx,command):
    turn=delivery.find(ctx)
    if not turn:return
    turn.commands+=1
    turn.command_at=time.monotonic()
    who=turn.stage_owner or "Hermes"
    match=PACKAGES.search(str(command))
    if match:
        # Publish neither shell arguments nor untrusted command output.
        name=next((v for v in (match[1] or "").split() if re.fullmatch(r"[a-zA-Z][a-zA-Z0-9_.-]{0,45}",v)),"")
        turn.installing=True
        turn.installation="命令含安装步骤"+(" · "+name if name else "")
        label=turn.installation
    else:label="正在工作容器中执行命令"
    delivery.stage(ctx,f"{who} · {label}（第 {turn.commands} 次）")


def failure(result):
    # Restrict shared diagnostics to known error classes and numeric codes.
    if result.get("timed_out"):return "命令等待超时"
    if result.get("error"):return "没有收到完整的执行结果"
    if result.get("status")==0:return ""
    reason="命令失败"
    output=str(result.get("output") or "")
    if re.search(r"(?:cannot|could not) find .windows. in .os.|os::windows.+not found",output,re.I):
        reason="Linux 编译遇到了 Windows 专用接口"
    elif re.search(r"ModuleNotFoundError|No module named",output):reason="Python 缺少依赖"
    elif re.search(r"fatal error:.+\.h: No such file|pkg-config.+not found|failed to run custom build command",output,re.I):reason="构建依赖检查失败"
    elif re.search(r"(?:request|connection|read) timed out|temporary failure in name resolution",output,re.I):reason="网络请求超时或解析失败"
    elif re.search(r"permission denied|operation not permitted",output,re.I):reason="操作权限不足"
    elif re.search(r"error\[E\d+\]|could not compile|compilation failed",output,re.I):reason="编译失败"
    code=result.get("status")
    return reason+(f"（退出码 {code}）" if type(code) is int else "")


def command_end(ctx,result):
    turn=delivery.find(ctx)
    if not turn:return
    elapsed=max(0,int(time.monotonic()-turn.command_at)) if turn.command_at else 0
    turn.command_at=0.0
    issue=failure(result)
    turn.last_command=f"第 {turn.commands} 条命令用时 {elapsed} 秒，"+(issue or "已完成")
    if issue:turn.last_failure=turn.last_command
    log.info("Feishu command completed: n=%d elapsed=%ds success=%s",turn.commands,elapsed,not issue)
    if turn.installing:
        turn.installing=False
        turn.installation+="，"+("未能确认成功" if issue else "命令已结束，安装结果需单独核验")
    delivery.stage(ctx,turn.last_command)


def active(adapter,event,session):
    src=event.source
    if getattr(src,"is_bot",False) or getattr(event,"internal",False):return
    if getattr(event,"media_urls",None) or getattr(event,"media_types",None):return
    raw=getattr(getattr(getattr(event,"raw_message",None),"event",None),"message",None)
    files=getattr(event,"_labtwin_files",0)  # Already converted to text by attachments.py.
    if not raw or not getattr(event,"message_id",None) or raw.message_id!=event.message_id:return
    if getattr(raw,"message_type","text") not in ("text","post") and not files:return
    if getattr(raw,"chat_type","")=="group" and not adapter._mentions_self(raw):return
    uid,chat=getattr(src,"user_id",""),getattr(src,"chat_id","")
    if not office.authorized({"user_id":uid,"chat_id":chat,"chat_type":getattr(src,"chat_type","")}):return
    with delivery.GUARD:
        options=[t for t in delivery.TURNS.values() if t.actor==uid and t.chat==chat and
            t.adapter is adapter and t.session==session and not t.finishing and not t.result and not t.side]
    return options[0] if len(options)==1 else None


def intent(text):
    if CANCEL.fullmatch(text):return "stop"
    if ACK.fullmatch(text):return "ack"
    if NEW.search(text):return "queue"
    value=VALUE.search(text)
    if STATUS.search(text) and not EDIT.search(text) and not value:return "status"
    if QUESTION.search(text) and INSTALL.search(text) and not re.search(r"^(不要|别装|先别|不用装|禁止)",text):return "package"
    asks=QUESTION.search(text) or re.search(r"哪里|哪儿|在哪|为何|什么|几点|多少|如何|怎么|是否|什么原因",text)
    # A value alone corrects the task. In a question it needs a request to change something.
    if EDIT.search(text) or value and (not asks or CHANGE.search(text)):return "amend"
    if asks:return "ask"
    if re.match(r"^(?:请|麻烦|你|您|可以|能|帮忙|帮|给|我|一下|\s)*(?:计算|查一下|新建|创建|运行|帮我写|启动|发给|删除|做一个)",text):return "queue"
    return "amend"


def duration(seconds):
    m,s=divmod(max(0,int(seconds)),60)
    return f"{m} 分 {s} 秒" if m else f"{s} 秒"


def snapshot(turn,period=1):
    now=time.monotonic()
    elapsed=max(0,int(now-turn.started)//period*period)
    stage_age=min(elapsed,max(0,int(now-turn.stage_at)//period*period))
    msg=(turn.stage or turn.task).rstrip("…。.")
    if stage_age>=12:msg+=f"（这一步已用 {duration(stage_age)}）"
    parts=[msg]
    if turn.last_command and turn.last_command not in msg:parts.append(turn.last_command)
    if turn.last_failure and turn.last_failure!=turn.last_command:
        parts.append("此前出现过"+turn.last_failure)
    return "。".join(parts)+f"。总用时 {duration(elapsed)}"


async def ask_side(adapter,event,parent,text):
    turn=delivery.begin(event)
    turn.side=True;turn.adapter=adapter;turn.task="正在回答追问，原任务继续运行…"
    turn.stage="正在回答追问。原任务最近状态为"+snapshot(parent)
    done=asyncio.get_running_loop().create_future()
    pump=spawn(delivery.tick(adapter,turn,done,delay=1.2))
    async def normal(answer):
        return await adapter.send(turn.chat,answer,reply_to=turn.mid,metadata=turn.metadata or None)
    try:
        messages=[{"role":"system","content":"你是当前 Hermes 的前台助手。用户在原任务仍运行时追问。根据快照回答最新问题，事实不明时直说。仅解释，不执行或授权操作、改变任务，也不声称看到未返回的结果。回答简洁。"},
                  {"role":"user","content":parent.full or parent.question},
                  {"role":"assistant","content":snapshot(parent)+"。"+parent.installation},
                  {"role":"user","content":text}]
        try:
            data=await asyncio.to_thread(research.post,"chat/completions",
                {"model":"labrelay-local","messages":messages,"tool_choice":"none","tools":[],"stream":False},85,turn.token)
            answer=data["choices"][0]["message"]["content"]
            if not answer:raise ValueError()
        except Exception:answer="追问暂时未能完成。原任务最近状态为"+snapshot(parent)+"。"
        ctx={"chat_id":turn.chat,"user_id":turn.actor,"chat_type":event.source.chat_type}
        if office.authorized(ctx):await delivery.deliver(adapter,turn,answer,normal)
    finally:
        done.set_result("SUCCESS")
        await asyncio.gather(pump,return_exceptions=True)
        await delivery.finish(adapter,event,"SUCCESS",expected=turn)


async def follow(adapter,event,session):
    text=(getattr(event,"text","") or "").strip()
    said=attachments.words(text)
    if not text or len(said)>5000 or len(text)>60000 or re.match(r"[!/！]|确认\s|取消\s+[0-9a-f]{4}",text,re.I):return False
    turn=active(adapter,event,session)
    if not turn:return False
    mid=event.message_id
    if mid in turn.followups:return True
    kind=intent(said);files=getattr(event,"_labtwin_files",0)
    # A file and the question about it are two messages. Whichever comes second joins the first.
    # The words that came with a file are never taken for a remark about the running answer.
    if files==2:kind="amend" if turn.bare or time.monotonic()-turn.started<90 else "queue"
    elif files:kind="amend" if turn.bare else "queue"
    elif turn.behind and kind in ("ask","amend"):kind="queue"
    elif turn.bare and kind in ("ask","queue"):kind="amend"
    if files and kind=="queue":turn.behind=True
    log.info("Feishu busy turn: route=%s elapsed=%ds",kind,time.monotonic()-turn.started)
    if kind=="queue":return False
    if kind=="ack":return True
    if turn.cancelled and kind not in ("status","package"):return False
    turn.followups.add(mid)
    if kind=="ask":
        spawn(ask_side(adapter,event,turn,text))
        return True
    if kind in ("stop","amend"):
        try:
            outcome=await asyncio.to_thread(control,turn,kind,mid=mid,text=text if kind=="amend" else "")
        except Exception:
            turn.followups.discard(mid)
            return False
        if outcome.get("late"):
            turn.followups.discard(mid)
            return False
        turn.revision=outcome["rev"]
        if kind=="stop":
            turn.cancelled=True
            turn.note="已取消后续步骤，正在收尾。已开始的操作可能仍在运行。"
        else:
            if files!=2:turn.question=(turn.question if not turn.bare else "")+"\n"+said;turn.bare=False
            turn.full+="\n"+text
            if files:attachments.joined_late(event.source,text)
            turn.note="已收到补充，下一次决策会使用新要求。"
        if not turn.finishing:
            await delivery.status(adapter,turn,turn.note)
        return True
    answer=snapshot(turn)+"。"
    if kind=="package":
        answer=(turn.installation or "目前没有检测到本轮执行安装命令。")+" "+answer+"这条追问不会触发安装。"
    meta={"thread_id":event.source.thread_id} if getattr(event.source,"thread_id",None) else None
    try:
        result=await adapter.send(turn.chat,answer,reply_to=mid,metadata=meta)
        if getattr(result,"success",True) is False:raise RuntimeError("status not sent")
    except Exception:
        turn.followups.discard(mid)
        log.warning("Feishu status reply failed, falling back to normal delivery")
        return False
    return True


def install(cls):
    if getattr(cls,"_labtwin_live",False):return
    original=cls._handle_message_while_active
    async def busy(self,event,session_key):
        try:
            if await follow(self,event,session_key):
                event._gateway_accepted=True
                return
        except Exception:
            log.warning("Could not deliver a busy-session update")
        return await original(self,event,session_key)
    cls._handle_message_while_active=busy
    cls._labtwin_live=True
