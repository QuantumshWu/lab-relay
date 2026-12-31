"""The brain of a desk: Claude Code, unmodified, in one long conversation. It speaks lines of JSON (stream-json). Here they become the
lines of the robot service: what a turn has read, what it writes and does, and when it is over."""
import asyncio
import base64
import json
from pathlib import Path
import re
import time
import uuid

BIN="/opt/labtwin/bin"
WORK="/workspace"
PERSON,GROUP=20000,19999  # Claude Code runs as the person with a group of its own. Only that group reaches /brain.
HOME=Path("/brain/claude")
SESSION=Path("/brain/session")
ABOUT=Path("/brain/about.md")
GOAL=Path("/brain/goal")  # The condition of the goal that Claude Code has (/goal), as long as it has one.
LINE=64*1024*1024
# Not the ones that wait for somebody at a terminal, nor those that need this program to run for days.
TOOLS="Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,Task,SendMessage,Skill,WebFetch,WebSearch,TaskStop,Monitor,TaskCreate,TaskUpdate,TaskList,TaskGet"
# No hook is set here, and no other settings are read (--setting-sources). Hooks are not switched off, because /goal is one.
SETTINGS={"autoMemoryDirectory":"/person","cleanupPeriodDays":36500,"skipWebFetchPreflight":True,
    "disableBundledSkills":True,"attribution":False,"includeGitInstructions":False,  # They are for people who write programs.
    # Its own tools for files, which run with its group, stay in the folders of the conversation. Commands have the rights of the person anyway.
    "permissions":{"blockReadsOutsideWorkingDirectories":True,"blockWritesOutsideWorkingDirectories":True}}
KEPT={"/person/":"私人记忆","/knowledge/":"共享经验"}  # Where it keeps something for later, as the card says it.
LISTS=("TaskCreate","TaskUpdate")  # The tools that change the list of what it has set out to do.
KINDS={b"\x89PNG":"image/png",b"\xff\xd8\xff":"image/jpeg",b"GIF8":"image/gif",b"RIFF":"image/webp"}
INDEX=25_000  # Bytes of the list of the shared experience, as many as Claude Code reads of its own. New lines stand at its end.
PICTURE=3_700_000  # Bytes. A larger picture is not taken by the model as it is. The brain opens it itself, then it is made smaller.


def facts(begin,shared):
    """Where the brain is and what it has there. Only facts."""
    system,shell,where={"macos":("Mac","zsh","~/Library/Application Support/LabTwin/mcp.json"),"linux":("Linux","bash","~/.local/share/LabTwin/mcp.json")}.get(
        begin["os"],("Windows","PowerShell",r"%LOCALAPPDATA%\LabTwin\mcp.json"))
    can=["用 pc run 运行脚本（"+shell+"），用 pc get 和 pc put 取放文件"]*begin["scripts"]+["用 pc programs 和 pc program 运行准备好的程序"]*begin["programs"]
    return "\n".join([
        "你在一个 Linux 容器里，用户是 person。容器只属于这个对话，对话闲置一段时间后关闭（后台还有事在做时不会），之后只有这些文件夹还在：",
        "- /workspace：这个对话的工作文件夹",
        # As Claude Code divides a private memory and that of a team.
        "- /person：关于这个人的记忆（user、feedback），只有这个人的对话用得到",
        "- /knowledge：共享经验，也就是实验室的事（project、reference）。所有人的对话共用，都可以读，也都可以改，随时会有新的。格式和 /person 一样，目录是 /knowledge/MEMORY.md，这个对话打开时的内容在最后",
        "- /references：教给你的资料，只读",
        "- /brain：你自己的记录。太长的命令输出和整理之前的对话存成这里的文件，用到时会告诉你路径。用 Read 或 Grep 打开那个文件，命令读不到",
        '对方在飞书里说话。每条消息的样子是 <message n="编号" from="姓名" at="时间">内容</message>。',
        "对方看得到你正在写的文字和正在做的步骤。一轮结束后，你在这一轮里写的文字都留在那张卡片里，按写的先后排着，它是对开始这一轮的那条消息的答复。后台的事做完以后写的，接在那条答复下面，对方就在那张卡片里等结果。",
        "你正在运行命令时有人说话，这条命令会转到后台接着运行，你就能马上读到那句话。这时工具结果写的是 manually backgrounded by user：是系统转的，不是对方的意思。",
        "工具 reply 随时可以答复某一条消息，也可以发文件和图片。它发的是新消息，对方的手机会响，改动卡片时不会。",
        "把文件给同事：share 文件 得到取件码，24 小时有效。share get 取件码 文件名 把同事分享的取到 /workspace。",
        f"实验室的电脑（{system}）："+("机器人的所有者已经授权这个人通过你使用它："+"；".join(can)+"。用法见 pc --help。" if can else "这个人没有使用它的权限。"),
        *[f"那台电脑上的 MCP 服务器也在这份授权之内。它们列在那台电脑的 {where} 里，对话重新打开时读取。"]*begin["scripts"],
        "lark-cli 是飞书的官方命令行工具，用的是机器人的身份。lark-cli skills list 和 lark-cli skills read 是它自带的说明。",
        "机器人新建的文档、表格等，别人有了权限才能打开：lark-cli drive +member-add --token 链接 --member-type openid --member-id ou_… --perm full_access --yes（整个群：--member-type openchat --member-id oc_…）。",
        """按姓名查 open_id：同一个群里用 lark-cli im +chat-members-list；整个机构用 lark-cli api POST directory/v1/employees/search --params '{"employee_id_type":"open_id"}' --data '{"query":"姓名","page_request":{"page_size":20},"required_fields":["base_info.name.name"]}'。""",
        "Python 环境在 /workspace/.venv，常用的科学计算包已经在里面，matplotlib 默认是实验室的绘图样式。",
        *["sudo 可以改这里的系统，例如 sudo apt-get install 和 sudo pip install。改动会保存，对所有人的对话都有效。"]*begin["admin"],
        begin["about"],
        "/knowledge/MEMORY.md"+("（只有最近的部分）" if len(shared)>INDEX else "")+"：\n"+(shared[-INDEX:].decode("utf8","ignore").strip() or "（还没有内容）")])+"\n"


class Brain:
    """`desk` sends the lines, answers the requests to the model and ends what runs."""
    def __init__(self,desk,begin,url):
        self.desk,self.begin,self.url=desk,begin,url
        self.process=None
        self.asked={}  # What Claude Code was asked and has not answered yet.
        self.words={}  # What it was given and has not taken yet, by its name there: the numbers of the messages and the line.
        self.tasks={}  # What runs in the background, and what has ended there without the brain having read that yet: its run and its name.
        self.ended=[]  # The latter, in the order in which it is read.
        self.rest=asyncio.Event()  # No turn is under way.
        self.rest.set()
        self.order=asyncio.Lock()
        self.stopped=self.leaving=self.meant=False  # `stopped`: from a stop until the next words.
        self.falls=0  # How often it has died since the last turn that came to an end.
        self.starts={}  # Lines that begin a turn for something that goes on: their name there, and what it is.
        try:self.goal=GOAL.read_text()  # The condition of the goal that Claude Code has.
        except OSError:self.goal=""
        self.aimed=""  # One that the brain has set itself. Claude Code takes it when the turn is over.
        self.verdict=None  # What the model has said at the end of the round: whether the goal is reached.
        self.capped=False  # Claude Code has ended the turn although it is not.
        self.listing=set()  # Steps that change the list of what it has set out to do.
        self.session=""
        self.reading=set()
        self.size=0  # Tokens of the conversation, as far as known.
        self.read={}  # How much the model has read for the answer it is writing, if its service says that at the beginning.
        self.shown=self.later=None
        self.clear()

    def clear(self):
        self.text=self.piece=""  # What it has written since its last step, and the piece that it is writing.
        self.past=[]  # What it has written before that in this turn.
        self.stepped=False

    # --- The program ---

    async def live(self):
        """It runs as long as the desk. If it dies, it is started again and goes on with what it was at."""
        ABOUT.write_text(facts(self.begin,await self.desk.read("/knowledge/MEMORY.md")))
        while not self.leaving:
            self.meant=False
            await self.life()
            if not self.meant:
                self.desk.part()
                self.falls+=1
            self.desk.sweep()
            if self.falls>2:return self.desk.send({"on":"failed","why":"program","text":"机器人的助手反复意外结束。"+self.desk.last_words()})

    async def life(self):
        try:session=SESSION.read_text()
        except FileNotFoundError:session=""
        resumed=(HOME/"projects"/WORK.replace("/","-")/f"{session}.jsonl").is_file()
        if not resumed:
            session=str(uuid.uuid4())
            self.aimed=""
            self.aim("")  # A new conversation has no goal.
        SESSION.unlink(missing_ok=True)  # Until it has begun. If it cannot go on with the old conversation, a new one is better than none.
        self.ready,self.session=False,session
        def ready(answer):
            if not answer.result():return
            self.ready=True
            SESSION.write_text(session)
            self.desk.send({"on":"ready","version":answer.result().get("claude_code_version"),"model":self.begin["model"],"resumed":resumed})
            if self.goal:self.desk.send({"on":"goal","text":self.goal})  # The service learns what an earlier desk has left.
            self.lists()
        try:self.process=await self.desk.launch(self.command(session,resumed),self.environment(),group=GROUP,cwd=WORK,
            stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE,stderr=self.desk.errors,limit=LINE)
        except OSError as e:return self.desk.errors.write(f"{e}\n".encode())
        self.ask("initialize").add_done_callback(ready)
        for _,line in self.words.values():self.put(line)
        if self.tasks or not self.rest.is_set():
            self.tasks,self.ended={},[]
            self.give((),"<labtwin>你的程序意外中断过，已经重新启动。当时在运行的命令和后台任务都已结束。</labtwin>")
        while line:=await self.process.stdout.readline():
            try:m=json.loads(line)
            except ValueError:continue  # Not for us.
            self.hear(m)
        await self.process.wait()
        for f in self.asked.values():f.done() or f.set_result({})
        self.asked.clear()

    def command(self,session,resumed):
        begin=self.begin
        servers={**{name:{"command":BIN+"/mcp","args":[name]} for name in begin["servers"]},"labtwin":{"command":BIN+"/reply","args":[]}}
        return [f"/opt/brains/{begin['brains']}/node_modules/@anthropic-ai/claude-code/bin/claude.exe","-p","--input-format","stream-json","--output-format","stream-json",
            "--verbose","--include-partial-messages","--replay-user-messages","--permission-prompt-tool","stdio","--permission-mode","acceptEdits","--tools",TOOLS,"--allowedTools",TOOLS,
            "--setting-sources","","--settings",json.dumps(SETTINGS),"--mcp-config",json.dumps({"mcpServers":servers}),"--strict-mcp-config",
            "--add-dir","/person","/knowledge","/references","/tmp","--append-system-prompt-file",str(ABOUT),"--system-prompt-snapshot","off",
            *(["--model",begin["model"]] if begin["model"] else []),*(["--effort",begin["effort"]] if begin["effort"] else []),"--resume" if resumed else "--session-id",session]

    def environment(self):
        window=str(self.begin["context"])
        return {**self.desk.outside,"HOME":"/brain","SHELL":"/bin/bash","LANG":"C.UTF-8",
            "PATH":"/nowhere",  # It has everything it needs in itself. Anything else would run with its rights and read files of the person.
            "CLAUDE_CONFIG_DIR":str(HOME),"XDG_CACHE_HOME":"/tmp","CLAUDE_CODE_SHELL_PREFIX":BIN+"/command",
            "ANTHROPIC_BASE_URL":self.url,"ANTHROPIC_AUTH_TOKEN":self.desk.secret,"CLAUDE_CODE_GATEWAY_HINT_HEADERS":"1",
            "DISABLE_AUTOUPDATER":"1","CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC":"1",
            "CLAUDE_CODE_DISABLE_BUNDLED_SKILLS":"1",  # They are for writing programs with Claude. Those of the robot are in .claude/skills.
            # The plain Messages API with all tools in full, because the program on the PC gives them on to its own model.
            "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS":"1","CLAUDE_CODE_ATTRIBUTION_HEADER":"0","ENABLE_TOOL_SEARCH":"false",
            "CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK":"1","CLAUDE_CODE_DISABLE_REPLAYED_THINKING_PROBE":"1",
            # The whole window. By itself it would summarize the conversation at 370,000 tokens.
            "CLAUDE_CODE_MAX_CONTEXT_TOKENS":window,"CLAUDE_CODE_AUTO_COMPACT_WINDOW":window,
            # No limit of time for an answer, a command or a tool. A command goes on in the background when somebody says something
            # meanwhile (say): Claude Code can do that only while its own rule for it is on, so that one is never due. A tool of an
            # MCP server goes on there after 20 seconds. Then what was said is read.
            "API_TIMEOUT_MS":"0","API_FORCE_IDLE_TIMEOUT":"0","CLAUDE_ENABLE_STREAM_WATCHDOG":"0","CLAUDE_ENABLE_BYTE_WATCHDOG":"0","CLAUDE_ASYNC_AGENT_STALL_TIMEOUT_MS":"2000000000",
            "BASH_DEFAULT_TIMEOUT_MS":"2000000000","BASH_MAX_TIMEOUT_MS":"2000000000","CLAUDE_CODE_AUTO_BACKGROUND_TIMEOUT_MS":"2000000000","CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS":"20000","CLAUDE_AUTO_BACKGROUND_TASKS":"1","CLAUDE_CODE_DISABLE_BG_SHELL_PRESSURE_REAP":"1",
            "MCP_TOOL_TIMEOUT":"2000000000","CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT":"0","MAX_MCP_OUTPUT_TOKENS":"100000",  # What is too long is kept by hands.py.
            "MCP_TIMEOUT":"120000","CLAUDE_CODE_MCP_STARTUP_WAIT_MS":"10000",  # The first words wait so long for the servers of the PC. A slower one comes later.
            "MCP_PROTOCOL_NEGOTIATION":"legacy",  # It does not ask for the protocol of 2026-07-28 first: a server that does not answer that would never come up.
            "CLAUDE_CODE_MAX_RETRIES":"2"}  # The program on the PC has tried it for some minutes itself.

    @property
    def alive(self):return self.process and self.process.returncode is None

    def put(self,line):
        if self.alive:self.process.stdin.write(json.dumps(line).encode()+b"\n")

    def ask(self,what,**more):
        """Something about the program itself, not for the model."""
        name=str(uuid.uuid4())
        self.asked[name]=answer=asyncio.get_running_loop().create_future()
        self.put({"type":"control_request","request_id":name,"request":{"subtype":what,**more}})
        return answer

    # --- From the robot service ---

    async def say(self,numbers,text,see,task=None,typed=False):
        """Words have a number. In the middle of its work they wait in the queue of Claude Code, which reads them after the step under way.
        A fact has no number, and nothing is done for it alone: it is read with the next step or the next words. So that either
        is read soon, a command that runs goes on in the background. `task`: no number either, but a turn begins with it, for this.
        `typed`: a command of Claude Code itself from a person. It is taken when the turn is over, so nothing is moved for it."""
        async with self.order:
            name=self.give(numbers,text,[await self.picture(p) for p in see],fact=not numbers and not task)
            if task:self.starts[name]=task
        if typed:return
        # A command that has only just begun cannot be moved yet, so it is asked again until this stands in the conversation.
        while name in self.words and not self.rest.is_set():
            self.ask("background_tasks")
            await asyncio.sleep(2)

    def give(self,numbers,text,pictures=(),fact=False,typed=False):
        """`typed`: a command of Claude Code itself, as somebody types it at a terminal. A stop stays a stop after it."""
        name=str(uuid.uuid4())
        line={"type":"user","message":{"role":"user","content":[*filter(None,pictures),{"type":"text","text":text}]},"parent_tool_use_id":None,"uuid":name,"origin":{"kind":"human"}}
        if fact:line["shouldQuery"]=False
        elif not typed:self.stopped=False
        self.words[name]=numbers,line
        self.put(line)
        return name

    def aims(self,condition):
        """A goal for the brain, or none any more: /goal of Claude Code. It takes that when the turn under way is over, and with
        a goal the next one begins at once. What it says to that tells whether it is set (commanded)."""
        condition=" ".join(condition.split())
        name=self.give((),f"/goal {condition or 'clear'}",typed=True)
        if condition:self.starts[name],self.aimed="goal",condition
        return "目标已设定，这一轮结束后开始。" if condition else "目标已取消。"

    def aim(self,goal,why=None,reason=""):
        """What Claude Code has as its goal now. `why`: the run for it has come to an end."""
        if goal==self.goal and not why:return
        self.goal=goal
        try:GOAL.write_text(goal) if goal else GOAL.unlink(missing_ok=True)
        except OSError:pass
        self.desk.send({"on":"goal","text":goal,**({"why":why,"reason":reason} if why else {})})

    async def picture(self,path):
        data=await self.desk.read(path)
        kind=next((k for head,k in KINDS.items() if data.startswith(head)),None)
        return {"type":"image","source":{"type":"base64","media_type":kind,"data":base64.b64encode(data).decode()}} if kind and len(data)<PICTURE else None

    async def stop(self):
        """Ends the turn and everything that was begun, also what runs in the background."""
        async with self.order:
            await self.halt()
            self.done(self.text,stopped=True)

    async def compact(self):
        """What Claude Code does by itself at a terminal when a long conversation has been at rest for a while."""
        async with self.order:self.give((),"/compact")

    async def halt(self):
        self.stopped=True
        facts=[line for _,line in self.words.values() if "shouldQuery" in line]  # Nobody has said them again after a stop.
        self.words.clear()
        if self.alive:
            for task in self.tasks.values():self.ask("stop_task",task_id=task)
            try:
                async with asyncio.timeout(5):
                    await self.ask("interrupt",cancel_queued=True)
                    await self.rest.wait()
            except TimeoutError:await self.quit()  # It does not listen any more. It is started again.
        else:self.over()
        self.tasks,self.ended={},[]
        self.starts.clear()
        self.listing.clear()
        self.aimed,self.verdict,self.capped="",None,False
        self.desk.sweep("brain")
        for line in facts:self.give((),line["message"]["content"][-1]["text"],fact=True)

    async def new(self):
        """Forgets the conversation."""
        async with self.order:
            await self.halt()
            self.words.clear()
            SESSION.unlink(missing_ok=True)
            await self.quit()

    async def leave(self):
        self.leaving=True
        if self.tasks or not self.rest.is_set():await self.halt()
        await self.quit()

    async def quit(self):
        """It writes down what it has and ends."""
        self.meant=True
        if self.alive:
            self.process.terminate()
            try:await asyncio.wait_for(self.process.wait(),8)
            except TimeoutError:self.process.kill()
            await self.process.wait()
        self.over()

    # --- From Claude Code ---

    def hear(self,m):
        kind,sub,said=m.get("type"),m.get("subtype"),m.get("message")
        if kind=="control_response":
            answer=self.asked.pop(m["response"]["request_id"],None)
            if answer and not answer.done():answer.set_result(m["response"].get("response") or {})
        elif kind=="control_request":self.permit(m["request_id"],m["request"])
        elif kind=="result":self.result(m)
        elif kind=="system" and sub=="task_notification":
            # The brain does not read of the end of what it has stopped itself, nor of what a sub-agent has begun for itself.
            if m.get("run_id") in self.tasks and m["status"]!="stopped" and not m.get("owned_by_subagent"):self.ended.append(m["run_id"])
        elif kind=="system" and sub=="background_tasks_changed":
            self.tasks={**{run:self.tasks[run] for run in self.ended},**{t["run_id"]:t["task_id"] for t in m["tasks"] if not t.get("ambient")}}
        elif kind=="system" and sub=="notification":self.capped|=m.get("key")=="stop-hook-block-cap"
        elif m.get("local_command_run"):self.commanded(m["local_command_run"],said)
        elif kind=="user" and m.get("goal_not_met"):self.round()
        elif m.get("isReplay"):
            self.takes(m["uuid"])
            self.learns((m.get("origin") or {}).get("runId"))
        elif m.get("parent_tool_use_id"):pass  # A sub-agent. Its caller tells what has come of it.
        elif kind=="system" and sub=="status":
            if m.get("status")=="requesting":self.reads(m.get("user_message_uuids") or [])
            elif m.get("status")=="compacting":self.desk.send({"on":"compacting","over":False})
            elif "compact_result" in m:
                self.size=0
                self.desk.send({"on":"compacting","over":True})
        elif self.rest.is_set():pass  # From a turn that nobody wants, see reads().
        elif kind=="stream_event":self.write(m["event"])
        elif kind=="assistant" and not m.get("error"):
            for c in said["content"]:
                if c["type"]=="text":
                    if self.text and self.stepped:self.past.append(self.text)
                    self.text,self.piece,self.stepped=self.all(c["text"]),"",False
                    self.show()
                elif c["type"]=="tool_use":self.step(c)
        elif kind=="user" and isinstance(said["content"],list):
            for c in said["content"]:
                if c["type"]=="tool_result":
                    self.desk.send({"on":"step","id":c["tool_use_id"],"over":True})
                    self.left(c["tool_use_id"],m.get("tool_use_result"))

    def permit(self,name,request):
        """It asks before it uses a tool. What a person may do is decided by the rights of the desk and by the PC, so the answer is yes."""
        kind,yes=request["subtype"],None
        if kind=="can_use_tool":yes={"behavior":"allow","updatedInput":request["input"]}
        elif kind=="elicitation":
            asks=(request.get("requested_schema") or {}).get("properties")
            if not asks and request.get("mode")!="url":yes={"action":"accept","content":{}}  # A server of the PC asks whether it really should.
            else:
                yes={"action":"decline"}
                self.give((),f"<labtwin>MCP 服务器 {request.get('mcp_server_name')} 在运行中要求"+(f"填写 {json.dumps(asks,ensure_ascii=False)}" if asks else f"打开 {request.get('url')}")+
                    f"，说明是：{request.get('message')}\n没有替你答应，已经回绝。</labtwin>",fact=True)
        self.put({"type":"control_response","response":{"request_id":name,**({"subtype":"success","response":yes} if yes else {"subtype":"error","error":"not available"})}})

    def takes(self,name):
        """It stands in the conversation now. A fact is done with that, words are read when a request goes to the model with them."""
        if "shouldQuery" in self.words.get(name,((),{}))[1]:del self.words[name]

    def reads(self,names):
        """A request goes to the model, with all the words that it has read by now."""
        numbers=[n for name in names for n in self.words.pop(name,((),None))[0]]
        starts=[self.starts.pop(name) for name in names if name in self.starts]
        if self.rest.is_set():
            if self.stopped:return self.ask("interrupt",cancel_queued=True)  # A sub-agent that was stopped reports it. Nothing may follow a stop by itself.
            self.rest.clear()
            self.clear()
            self.verdict,self.capped=None,False
            self.desk.send({"on":"begun","n":numbers,**({} if numbers else {"task":starts[0] if starts else self.learns(next(iter(self.ended),None))})})
        elif numbers:self.desk.send({"on":"read","n":numbers})

    def learns(self,run):
        """The brain reads that this has ended: in the middle of a turn, or in one that begins with it."""
        if run in self.ended:
            self.ended.remove(run)
            del self.tasks[run]
        return run

    def all(self,piece):return self.text+"\n\n"+piece if self.text and not self.stepped else piece

    @property
    def whole(self):
        """Everything that it has written in this turn. That is what stays of the turn: a model may write its report before its last
        step and only a word after it."""
        return "\n\n".join(text for text in [*self.past,self.text] if text)

    def write(self,event):
        delta=event.get("delta") or {}
        if event["type"]=="message_start":
            self.piece=""  # If the one before has broken off, it is written once more.
            self.read=(event.get("message") or {}).get("usage") or {}
        elif event["type"]=="message_delta":
            # A service counts what it has read at the beginning of its answer, at the end, or both times.
            usage=event.get("usage") or {}
            self.size=sum(usage.get(k) or self.read.get(k) or 0 for k in ("input_tokens","cache_read_input_tokens","cache_creation_input_tokens","output_tokens"))
        elif delta.get("type")=="text_delta":
            self.piece+=delta["text"]
            if not self.later:self.later=asyncio.get_running_loop().call_later(max(0,(self.shown or 0)+.25-time.monotonic()),self.show)

    def show(self):
        if self.later:self.later.cancel()
        self.later,self.shown=None,time.monotonic()
        self.desk.send({"on":"text","text":self.all(self.piece) if self.piece else self.text})

    def step(self,c):
        given=c["input"]
        about=next((str(given[k]) for k in ("description","command","file_path","notebook_path","pattern","url","query","skill","prompt","text","subject","condition") if given.get(k)),"")
        self.stepped=True
        if c["name"] in LISTS:self.listing.add(c["id"])
        self.desk.send({"on":"step","id":c["id"],"tool":c["name"],"about":about[:200]})

    def result(self,m):
        if not self.ready:return  # It could not go on with the old conversation and ends.
        self.learns((m.get("origin") or {}).get("runId"))  # Of several that have ended, only the last one begins a turn. That tells the others too.
        if m.get("local_command")=="goal":
            # This command of Claude Code itself is no turn. If a person has typed it, what it says is the answer.
            numbers=[n for name in m.get("user_message_uuids") or [] for n in self.words.pop(name,((),None))[0]]
            for name in m.get("user_message_uuids") or []:self.starts.pop(name,None)
            if numbers and self.rest.is_set() and not self.stopped:
                self.desk.send({"on":"begun","n":numbers})
                self.done(str(m.get("result") or ""))
            return
        if self.rest.is_set():  # There was no request to the model.
            if not any(name in self.words for name in m.get("user_message_uuids") or []):return  # Only a note for the next turn, such as a background task that was stopped.
            self.reads(m["user_message_uuids"])
        self.over()
        self.falls=0
        if self.stopped:return  # stop() has the last word.
        why,text,more,lost=None,self.whole,(),None
        if m.get("is_error"):
            why,said=self.desk.fault or ("other","")
            text=said or str(m.get("result") or "") or "；".join(m.get("errors") or [])
        else:more,lost=self.judged()
        self.done(text,why,more=more,lost=lost)

    def over(self):
        if self.later:self.later.cancel()
        self.later=self.desk.away=None
        self.rest.set()

    def done(self,text,why=None,stopped=False,more=(),lost=None):
        """`more`: what goes on besides the tasks in the background. `lost`: why the model could not be asked whether the goal is reached."""
        self.desk.send({"on":"done","text":text,"stopped":stopped,"why":why,"open":[*self.tasks,*more],"size":self.size,**({"lost":[*lost]} if lost else {})})
        self.clear()

    # --- The goal, the list and what is kept: Claude Code does all of it by itself, and the cards show it ---

    def commanded(self,run,said):
        """A command of Claude Code itself has run, and this is what it says. /goal tells what has become of the goal."""
        if run.get("command")!="goal":return
        text,args="".join(c.get("text") or "" for c in said["content"] if c["type"]=="text"),str(run.get("args") or "").strip()
        own=bool(self.aimed) and args==self.aimed  # It is the one that the brain has set itself.
        if own:self.aimed=""
        if text.startswith("Goal set:"):self.aim(args)
        elif not text.startswith("Goal active"):
            self.aim("")
            if own:  # The brain believes that it has one, and the service that it goes on.
                self.desk.send({"on":"goal","text":""})
                self.give((),f"<labtwin>目标没有设定。Claude Code 的原话：{text}</labtwin>",fact=True)

    def judges(self,text):
        """What the model has answered beside the conversation (desk.py). At the end of a round with a goal Claude Code asks it
        whether the goal is reached: {"ok","reason","impossible"}."""
        try:said=json.loads(text[text.index("{"):text.rindex("}")+1])
        except ValueError:return
        if isinstance(said,dict) and isinstance(said.get("ok"),bool):self.verdict=said

    def round(self):
        """The goal is not reached, so Claude Code goes on by itself. What the brain wrote is the report of this round, and the
        next one begins."""
        if self.rest.is_set():return  # From a turn that nobody wants, see reads().
        self.verdict=None
        self.done(self.whole,more=("goal",))
        self.desk.send({"on":"begun","n":[],"task":"goal"})

    def judged(self):
        """What has become of the goal at the end of a turn: what goes on, and why it could not be asked."""
        verdict,self.verdict,capped,self.capped=self.verdict or {},None,self.capped,False
        lost=None
        if not self.goal:pass
        elif verdict.get("ok"):self.aim("","met",str(verdict.get("reason") or ""))
        elif verdict.get("impossible"):self.aim("","impossible",str(verdict.get("reason") or ""))
        elif capped:self.aim(self.goal,"cap")
        elif self.desk.fault:lost=self.desk.fault  # It goes on when the model is back.
        return ("goal",)*bool(self.aimed or lost),lost

    def left(self,step,came):
        """What a step has left: something kept for later, or a change of the list."""
        path=str(came.get("filePath") or "") if isinstance(came,dict) else ""
        where=next((name for folder,name in KEPT.items() if path.startswith(folder)),None)
        if where and Path(path).name!="MEMORY.md":self.background(self.kept(where,path))
        if step in self.listing:
            self.listing.discard(step)
            self.lists(True)

    def background(self,work):
        task=asyncio.ensure_future(work)
        self.reading.add(task)
        task.add_done_callback(self.reading.discard)

    async def kept(self,where,path):
        """The card names it as the file does: its description, its heading, or its name."""
        text=(await self.desk.read(path)).decode("utf8","ignore")
        front=re.match(r"(?s)---\n(.*?)\n---",text)
        named=[re.search(rf"(?m)^{key}:\s*(.+)$",front[1]) for key in ("description","name")] if front else []
        title=next((x[1].strip().strip("'\"") for x in (*named[:1],re.search(r"(?m)^#+\s+(.+)$",text),*named[1:]) if x),Path(path).stem)
        self.desk.send({"on":"kept","where":where,"title":title})

    def lists(self,changed=False):
        """What it has set out to do, as Claude Code keeps it."""
        found=[]
        for file in (HOME/"tasks"/self.session).glob("*.json"):
            try:t=json.loads(file.read_text())
            except (OSError,ValueError):continue
            if isinstance(t,dict):found.append((int(file.stem) if file.stem.isdigit() else 0,{"what":str(t.get("subject") or ""),"state":str(t.get("status") or "")}))
        if found or changed:self.desk.send({"on":"list","tasks":[t for _,t in sorted(found,key=lambda x:x[0])]})
