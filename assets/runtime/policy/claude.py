"""The brain of a desk: Claude Code, unmodified, in one long conversation. It speaks lines of JSON (stream-json). Here they become the
lines of the robot service: what a turn has read, what it writes and does, and when it is over."""
import asyncio
import base64
import json
from pathlib import Path
import time
import uuid

BIN="/opt/labtwin/bin"
WORK="/workspace"
PERSON,GROUP=20000,19999  # Claude Code runs as the person with a group of its own. Only that group reaches /brain.
HOME=Path("/brain/claude")
SESSION=Path("/brain/session")
ABOUT=Path("/brain/about.md")
LINE=64*1024*1024
# Not the ones that wait for somebody at a terminal, nor those that need this program to run for days.
TOOLS="Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,Task,SendMessage,Skill,WebFetch,WebSearch,TaskStop,Monitor"
SETTINGS={"autoMemoryDirectory":"/person","cleanupPeriodDays":36500,"skipWebFetchPreflight":True,"disableAllHooks":True,
    "disableBundledSkills":True,"attribution":False,"includeGitInstructions":False,  # They are for people who write programs.
    # Its own tools for files, which run with its group, stay in the folders of the conversation. Commands have the rights of the person anyway.
    "permissions":{"blockReadsOutsideWorkingDirectories":True,"blockWritesOutsideWorkingDirectories":True}}
WHY={401:"login",403:"login",429:"quota",400:"other",413:"other"}  # Everything else is the way to the model.
KINDS={b"\x89PNG":"image/png",b"\xff\xd8\xff":"image/jpeg",b"GIF8":"image/gif",b"RIFF":"image/webp"}
INDEX=25_000  # Bytes of the list of the shared experience, as many as Claude Code reads of its own. New lines stand at its end.
PICTURE=3_700_000  # Bytes. A larger picture is not taken by the model as it is. The brain opens it itself, then it is made smaller.


def facts(begin,shared):
    """Where the brain is and what it has there. Only facts."""
    mac=begin["os"]=="macos"
    where="~/Library/Application Support/LabTwin/mcp.json" if mac else r"%LOCALAPPDATA%\LabTwin\mcp.json"
    can=["用 pc run 运行脚本（"+("zsh" if mac else "PowerShell")+"），用 pc get 和 pc put 取放文件"]*begin["scripts"]+["用 pc programs 和 pc program 运行准备好的程序"]*begin["programs"]
    return "\n".join([
        "你在一个 Linux 容器里，用户是 person。容器只属于这个对话，对话闲置一段时间后关闭（后台还有事在做时不会），之后只有这些文件夹还在：",
        "- /workspace：这个对话的工作文件夹",
        # As Claude Code divides a private memory and that of a team.
        "- /person：关于这个人的记忆（user、feedback），只有这个人的对话用得到",
        "- /knowledge：共享经验，也就是实验室的事（project、reference）。所有人的对话共用，都可以读，也都可以改，随时会有新的。格式和 /person 一样，目录是 /knowledge/MEMORY.md，这个对话打开时的内容在最后",
        "- /references：教给你的资料，只读",
        "- /brain：你自己的记录。太长的命令输出和整理之前的对话存成这里的文件，用到时会告诉你路径。用 Read 或 Grep 打开那个文件，命令读不到",
        '对方在飞书里说话。每条消息的样子是 <message n="编号" from="姓名" at="时间">内容</message>。',
        "对方看得到你正在写的文字和正在做的步骤。一轮结束后留下的是你在最后一次使用工具之后写的文字，它是对开始这一轮的那条消息的答复。后台的事做完以后写的，接在那条答复下面，对方就在那张卡片里等结果。",
        "工具 reply 随时可以答复某一条消息，也可以发文件和图片。它发的是新消息，对方的手机会响，改动卡片时不会。",
        "把文件给同事：share 文件 得到取件码，24 小时有效。share get 取件码 文件名 把同事分享的取到 /workspace。",
        f"实验室的电脑（{'Mac' if mac else 'Windows'}）："+("；".join(can)+"。用法见 pc --help。" if can else "这个人没有使用它的权限。"),
        *[f"那台电脑上的 MCP 服务器列在它的 {where} 里，对话重新打开时读取。"]*begin["scripts"],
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
        self.size=0  # Tokens of the conversation, as far as known.
        self.shown=self.later=None
        self.clear()

    def clear(self):
        self.text=self.piece=""  # What it has written since its last step, and the piece that it is writing.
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
        if not resumed:session=str(uuid.uuid4())
        SESSION.unlink(missing_ok=True)  # Until it has begun. If it cannot go on with the old conversation, a new one is better than none.
        self.ready=False
        def ready(answer):
            if not answer.result():return
            self.ready=True
            SESSION.write_text(session)
            self.desk.send({"on":"ready","version":answer.result().get("claude_code_version"),"model":self.begin["model"],"resumed":resumed})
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
            # No limit of time for an answer, a command or a tool. After 20 seconds a step goes on in the background, and what was said meanwhile is read.
            "API_TIMEOUT_MS":"0","API_FORCE_IDLE_TIMEOUT":"0","CLAUDE_ENABLE_STREAM_WATCHDOG":"0","CLAUDE_ENABLE_BYTE_WATCHDOG":"0","CLAUDE_ASYNC_AGENT_STALL_TIMEOUT_MS":"2000000000",
            "BASH_DEFAULT_TIMEOUT_MS":"2000000000","BASH_MAX_TIMEOUT_MS":"2000000000","CLAUDE_CODE_AUTO_BACKGROUND_TIMEOUT_MS":"20000","CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS":"20000","CLAUDE_AUTO_BACKGROUND_TASKS":"1","CLAUDE_CODE_DISABLE_BG_SHELL_PRESSURE_REAP":"1",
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

    async def say(self,numbers,text,see):
        """Words have a number. In the middle of its work they wait in the queue of Claude Code, which reads them after the step under way.
        A fact has none, and nothing is done for it alone: it is read with the next step or the next words."""
        async with self.order:self.give(numbers,text,[await self.picture(p) for p in see],fact=not numbers)

    def give(self,numbers,text,pictures=(),fact=False):
        name=str(uuid.uuid4())
        line={"type":"user","message":{"role":"user","content":[*filter(None,pictures),{"type":"text","text":text}]},"parent_tool_use_id":None,"uuid":name,"origin":{"kind":"human"}}
        if fact:line["shouldQuery"]=False
        else:self.stopped=False
        self.words[name]=numbers,line
        self.put(line)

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
                    self.text,self.piece,self.stepped=self.all(c["text"]),"",False
                    self.show()
                elif c["type"]=="tool_use":self.step(c)
        elif kind=="user" and isinstance(said["content"],list):
            for c in said["content"]:
                if c["type"]=="tool_result":self.desk.send({"on":"step","id":c["tool_use_id"],"over":True})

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
        if self.rest.is_set():
            if self.stopped:return self.ask("interrupt",cancel_queued=True)  # A sub-agent that was stopped reports it. Nothing may follow a stop by itself.
            self.rest.clear()
            self.clear()
            self.desk.send({"on":"begun","n":numbers,**({} if numbers else {"task":self.learns(next(iter(self.ended),None))})})
        elif numbers:self.desk.send({"on":"read","n":numbers})

    def learns(self,run):
        """The brain reads that this has ended: in the middle of a turn, or in one that begins with it."""
        if run in self.ended:
            self.ended.remove(run)
            del self.tasks[run]
        return run

    def all(self,piece):return self.text+"\n\n"+piece if self.text and not self.stepped else piece

    def write(self,event):
        delta=event.get("delta") or {}
        if event["type"]=="message_start":self.piece=""  # If the one before has broken off, it is written once more.
        elif event["type"]=="message_delta":self.size=sum(event["usage"].get(k) or 0 for k in ("input_tokens","cache_read_input_tokens","cache_creation_input_tokens","output_tokens"))
        elif delta.get("type")=="text_delta":
            self.piece+=delta["text"]
            if not self.later:self.later=asyncio.get_running_loop().call_later(max(0,(self.shown or 0)+.25-time.monotonic()),self.show)

    def show(self):
        if self.later:self.later.cancel()
        self.later,self.shown=None,time.monotonic()
        self.desk.send({"on":"text","text":self.all(self.piece) if self.piece else self.text})

    def step(self,c):
        given=c["input"]
        about=next((str(given[k]) for k in ("description","command","file_path","notebook_path","pattern","url","query","skill","prompt","text") if given.get(k)),"")
        self.stepped=True
        self.desk.send({"on":"step","id":c["id"],"tool":c["name"],"about":about[:200]})

    def result(self,m):
        if not self.ready:return  # It could not go on with the old conversation and ends.
        self.learns((m.get("origin") or {}).get("runId"))  # Of several that have ended, only the last one begins a turn. That tells the others too.
        if self.rest.is_set():  # There was no request to the model.
            if not any(name in self.words for name in m.get("user_message_uuids") or []):return  # Only a note for the next turn, such as a background task that was stopped.
            self.reads(m["user_message_uuids"])
        self.over()
        self.falls=0
        if self.stopped:return  # stop() has the last word.
        why,text=None,self.text
        if m.get("is_error"):
            status,said=self.desk.fault or (None,"")
            why=WHY.get(status,"network") if status else "other"
            text=said or str(m.get("result") or "") or "；".join(m.get("errors") or [])
        self.done(text,why)

    def over(self):
        if self.later:self.later.cancel()
        self.later=self.desk.away=None
        self.rest.set()

    def done(self,text,why=None,stopped=False):
        self.desk.send({"on":"done","text":text,"stopped":stopped,"why":why,"open":[*self.tasks],"size":self.size})
        self.clear()
