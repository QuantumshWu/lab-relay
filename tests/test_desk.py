"""The programs of a desk as far as they need no container: the way to the model, how Claude Code's lines become those of the robot, and the small tools of the brain.
The lines of Claude Code are written down here after the real one. With the real one, and in a real container, `python tests/desk.py` shows it."""
import io,json,socket,tempfile,threading,types
from types import SimpleNamespace as N
from common import *
sys.modules.setdefault("fcntl",types.ModuleType("fcntl"))  # Windows has none. Only layer.py uses it.
import claude,desk,hands


class Out:
    """What a program writes, line by line."""
    def __init__(self):self.lines=asyncio.Queue();self.rest=b"";self.last=None
    def write(self,data):
        *whole,self.rest=(self.rest+data).split(b"\n")
        for l in whole:self.lines.put_nowait(json.loads(l))
    async def next(self,**wanted):
        while (l:=await asyncio.wait_for(self.lines.get(),5))==self.last:pass  # Told twice is told once.
        self.last=l;same({k:l.get(k) for k in wanted},wanted);return l


@case
async def relay():
    """Claude Code reaches its model on this machine only and with its secret. The request goes to the PC as it is, the answer comes back piece by piece, and so does the reason if there is none."""
    d=desk.Desk();d.out=Out();lines=asyncio.StreamReader();asyncio.create_task(d.listen(lines));server=await asyncio.start_server(d.model,"127.0.0.1",0)
    def pc(**line):lines.feed_data(json.dumps(line).encode()+b"\n")
    async def ask(secret=d.secret,path="/v1/messages?beta=true"):
        reader,writer=await asyncio.open_connection(*server.sockets[0].getsockname());body=json.dumps({"messages":["中\n文"]},indent=1,ensure_ascii=False).encode()
        writer.write(f"POST {path} HTTP/1.1\r\nAuthorization: Bearer {secret}\r\nAnthropic-Version: 1\r\nX-Other: 2\r\nContent-Length: {len(body)}\r\n\r\n".encode()+body);return reader,writer
    for more,status in ((dict(secret="x"),401),(dict(path="/v1/files"),404)):reader,_=await ask(**more);assert f" {status} " in (await reader.read()).decode();assert d.out.lines.empty()
    reader,_=await ask();q=await d.out.next(pc="model",headers={"anthropic-version":"1"},request={"messages":["中\n文"]});pc(pc="event",id=q["id"],event={"type":"message_start","n":1});assert b'"n": 1' in await asyncio.wait_for(reader.readuntil(b"}\n\n"),3)
    pc(pc="event",id=q["id"],event={"type":"message_stop"});pc(pc="end",id=q["id"]);assert (await reader.read()).startswith(b"event: message_stop\ndata: ");same(d.fault,None)
    for status,seen,away in ((429,429,None),(503,503,"network"),(529,503,"busy")):  # After three 529 Claude Code would give up.
        reader,_=await ask();q=await d.out.next(pc="model");pc(pc="end",id=q["id"],status=status,error="没有额度");head,_,said=(await reader.read()).decode().partition("\r\n\r\n")
        assert f" {seen} " in head and ("x-should-retry: false" in head)==(status<500),head;same((json.loads(said)["error"]["message"],d.fault),("没有额度",(status,"没有额度")))
        if away:await d.out.next(on="away",why=away)
    reader,writer=await ask();q=await d.out.next(pc="model");writer.close();await d.out.next(pc="stop",id=q["id"])


class Program:
    """In the place of Claude Code: the case says its lines."""
    def __init__(self,argv):self.argv,self.returncode,self.stdin,self.stdout,self.over=argv,None,Out(),asyncio.StreamReader(limit=1<<24),asyncio.Event()
    def says(self,kind,sub=None,**more):self.stdout.feed_data(json.dumps({"type":kind,"subtype":sub,**more}).encode()+b"\n")
    async def begins(self):q=await self.stdin.next(type="control_request");self.yes(q,claude_code_version="2");return self
    def yes(self,q,**more):self.says("control_response",response={"request_id":q["request_id"],"subtype":"success","response":more})
    def asks(self,*words):self.says("system","status",status="requesting",user_message_uuids=[w["uuid"] for w in words])
    async def writes(self,*pieces):
        self.says("stream_event",event={"type":"message_start"})
        for text in pieces:self.says("stream_event",event={"type":"content_block_delta","delta":{"type":"text_delta","text":text}});await asyncio.sleep(.02)
        self.says("assistant",message={"content":[{"type":"text","text":"".join(pieces)}]})
    def uses(self,tool,**given):self.says("assistant",message={"content":[{"type":"tool_use","id":"t","name":tool,"input":given}]})
    def got(self,text):self.says("user",message={"content":[{"type":"tool_result","tool_use_id":"t","content":[{"type":"text","text":text}]}]})
    def ends(self,code=1):self.returncode=code;self.stdout.feed_eof();self.over.set()
    async def wait(self):await self.over.wait();return self.returncode
    def terminate(self):self.ends(0)
    kill=terminate


ONE=asyncio.Lock()
@contextlib.asynccontextmanager
async def brain():
    """The real Brain, the program that it has started, and the lines for the robot. One at a time: its files stand in the module."""
    async with ONE:
        folder=Path(tempfile.mkdtemp());claude.HOME,claude.SESSION,claude.ABOUT=folder,folder/"session",folder/"about.md";up,started=Out(),asyncio.Queue();ended=[]
        async def launch(argv,env,**_):p=Program(argv);started.put_nowait(p);return p
        async def read(path):return b"\x89PNG"+path.encode()
        d=N(send=lambda l:up.write(json.dumps(l).encode()+b"\n"),launch=launch,read=read,sweep=lambda *spared:ended.append(spared),last_words=lambda:"why",part=lambda:None,outside={},secret="s",fault=None,away=None,errors=io.BytesIO())
        b=claude.Brain(d,{"os":"windows","scripts":True,"programs":False,"admin":False,"about":"你是机器人。","servers":["zlc"],"model":"m","effort":"high","context":200000,"brains":"x"},"http://127.0.0.1:1");job=asyncio.create_task(b.live())
        async def program():return await (await asyncio.wait_for(started.get(),5)).begins()
        try:yield N(b=b,d=d,up=up,program=program,ended=ended,folder=folder)
        finally:job.cancel()


async def spoken(x,p,n,text="你好"):
    """Words for the brain, as they come to Claude Code."""
    asyncio.create_task(x.b.say([n],text,["a.png"] if n==1 else []));l=await p.stdin.next(type="user",priority="now");assert "shouldQuery" not in l;return l


@case
async def turn():
    """Words begin a turn. What comes in the middle joins it, what is written and done is told at once, and the answer is what stands after the last step."""
    async with brain() as x:
        p=await x.program();await x.up.next(on="ready",resumed=False);assert "--session-id" in p.argv and "你是机器人。" in claude.ABOUT.read_text() and "mcp.json" in claude.ABOUT.read_text();l=await spoken(x,p,1);same([c["type"] for c in l["message"]["content"]],["image","text"])
        p.asks(l);await x.up.next(on="begun",n=[1]);await p.writes("我看","一下。");await x.up.next(on="text",text="我看");await x.up.next(on="text",text="我看一下。");p.uses("Bash",command="ls -l",description="看文件夹");await x.up.next(on="step",tool="Bash",about="看文件夹");k=await spoken(x,p,2,"还有");p.got("a.csv");await x.up.next(on="step",over=True,out="a.csv")
        p.asks(k);await x.up.next(on="read",n=[2]);p.says("system","background_tasks_changed",tasks=[{"task_id":"b1"},{"task_id":"b2","ambient":True}]);p.says("assistant",parent_tool_use_id="t9",message={"content":[{"type":"text","text":"子 agent"}]});await p.writes("有一个文件。");await x.up.next(on="text",text="有一个文件。")
        p.says("result","success",is_error=False);await x.up.next(on="done",text="有一个文件。",stopped=False,why=None,open=1);assert x.up.lines.empty()


@case
async def facts():
    """What the robot only tells begins no turn and breaks nothing off. What should be known soon does not wait for a long step."""
    async with brain() as x:
        p=await x.program();await x.b.say([],"<labtwin>撤回了</labtwin>",[]);fact=dict(type="user",shouldQuery=False,priority="next");l=await p.stdin.next(**fact);same(l["message"]["content"][-1]["text"],"<labtwin>撤回了</labtwin>")
        p.asks(await spoken(x,p,2));await x.up.next(on="ready");await x.up.next(on="begun",n=[2]);await x.b.say([],"也",[]);await p.stdin.next(**fact)
        for cancelled in (True,False):
            job=asyncio.create_task(x.b.say([],"有人说停",[],True));l=await p.stdin.next(**fact);p.uses("Bash",command="sleep 99");q=await p.stdin.next(type="control_request");same(q["request"],{"subtype":"cancel_async_message","message_uuid":l["uuid"]})
            p.yes(q,cancelled=cancelled)
            if cancelled:l=await p.stdin.next(type="user",priority="now");assert "shouldQuery" not in l and "有人说停" in str(l)
            p.got("x");await job;assert p.stdin.lines.empty()


@case
async def stopped():
    """A stop ends the turn, what runs in the background and what a sub-agent would still report. The next words begin a new turn. /new begins a new conversation."""
    async with brain() as x:
        p=await x.program();await x.up.next(on="ready");l=await spoken(x,p,2);p.asks(l);await x.up.next(on="begun");p.says("system","background_tasks_changed",tasks=[{"task_id":"b1"}]);await p.writes("一半");await x.up.next(on="text");asyncio.create_task(x.b.stop());same((await p.stdin.next(type="control_request"))["request"],{"subtype":"stop_task","task_id":"b1"})
        q=await p.stdin.next(type="control_request");same(q["request"]["subtype"],"interrupt");p.yes(q);p.says("result","error",is_error=True,terminal_reason="aborted");await x.up.next(on="done",text="一半",stopped=True,open=0);same(x.ended,[("brain","typed")])
        p.asks();same((await p.stdin.next(type="control_request"))["request"]["subtype"],"interrupt");l=await spoken(x,p,3);p.asks(l);await x.up.next(on="begun",n=[3]);await p.writes("好");await x.up.next(on="text");p.says("result","success");await x.up.next(on="done",text="好")
        asyncio.create_task(x.b.new());p.yes(await p.stdin.next(type="control_request"));q=await x.program();assert "--session-id" in q.argv;await x.up.next(on="ready",resumed=False)


@case
async def trouble():
    """If the model does not answer, the robot gets the reason by which it decides what to tell the person, in the words of the PC."""
    async with brain() as x:
        p=await x.program();await x.up.next(on="ready")
        for n,(fault,why,text) in enumerate((((401,"请登录"),"login","请登录"),((429,"额度用完"),"quota","额度用完"),((503,"连不上"),"network","连不上"),((400,"太长"),"other","太长"),(None,"other","API Error")),2):
            x.d.fault=fault;p.asks(await spoken(x,p,n));await x.up.next(on="begun",n=[n]);p.says("result","error",is_error=True,result="API Error");await x.up.next(on="done",why=why,text=text)


@case
async def dies():
    """If Claude Code dies it is started again, goes on with the same conversation and gets what it has not read. If that happens again and again, the robot is told why."""
    async with brain() as x:
        p=await x.program();await x.up.next(on="ready");p.asks(await spoken(x,p,2));await x.up.next(on="begun");l=await spoken(x,p,3,"第三条");place=x.folder/"projects/-workspace";place.mkdir(parents=True);session=p.argv[p.argv.index("--session-id")+1];(place/(session+".jsonl")).touch();p.ends()
        p=await x.program();same(p.argv[p.argv.index("--resume")+1],session);same(await p.stdin.next(type="user"),l);assert "意外中断过" in str(await p.stdin.next(type="user"));await x.up.next(on="ready",resumed=True);p.ends();(await x.program()).ends()
        while (m:=await x.up.next())["on"]!="failed":pass
        same((m["why"],"why" in m["text"]),("program",True))


@contextlib.contextmanager
def other_side(answer):
    """The desk behind the tools: `answer` gets every line and gives those that come back. None ends it."""
    here,there=socket.socketpair();heard=[]
    def work():
        with contextlib.suppress(OSError):
            for raw in there.makefile("rb"):
                heard.append(json.loads(raw))
                for l in answer(heard[-1]) or []:there.sendall(json.dumps(l).encode()+b"\n") if l else there.shutdown(socket.SHUT_WR)
    threading.Thread(target=work,daemon=True).start();before=hands.hand
    def hand(what,**more):hands.say(here,{"what":what,**more}) if what!="pc" else None;return here
    hands.hand=hand
    try:yield heard
    finally:hands.hand=before;here.close();there.close()


def told(work,*given,words=""):
    """What a tool of the brain gives back and prints."""
    out=io.StringIO();before,sys.stdin=sys.stdin,io.StringIO(words)
    try:
        with contextlib.redirect_stdout(out):code=work(*given)
    finally:sys.stdin=before
    return code,out.getvalue()


@case
async def tools():
    """`pc`, the MCP servers of the PC and `reply`: files both ways in parts, a refusal in its own words, and a server that does not start says so to the brain."""
    folder=Path(tempfile.mkdtemp());there,part=folder/"b.csv",hands.PART;data=os.urandom(2*part+5)
    with other_side(lambda m:[{"pc":"out","text":"b.csv\n"},{"pc":"end","code":0}] if not m.get("more") else []) as heard:
        (folder/"a.bin").write_bytes(data);same(told(hands.pc,["put",str(folder/"a.bin"),"D:\\b.csv"]),(0,"b.csv\n"));same((len(heard),b"".join(hands.base64.b64decode(m["data"]) for m in heard)==data,{m["path"] for m in heard}),(3,True,{"D:\\b.csv"}))
    with other_side(lambda m:[{"pc":"data","data":hands.base64.b64encode(data[:part]).decode()},{"pc":"data","data":hands.base64.b64encode(data[part:]).decode()},{"pc":"end","code":0}]):same(told(hands.pc,["get","D:\\b.csv",str(folder)])[0],0);same(there.read_bytes(),data)
    with other_side(lambda m:[{"pc":"data","data":"YWJj"},{"pc":"end","error":"电脑上没有这个文件"}]):
        try:told(hands.pc,["get","D:\\c.csv",str(folder)]);raise AssertionError
        except hands.Wrong as e:same((str(e),sorted(f.name for f in folder.iterdir())),("电脑上没有这个文件",["a.bin","b.csv"]))  # Nothing half is left.
    with other_side(lambda m:[{"pc":"out","text":"hi\n"},{"pc":"end","code":3}]) as heard:same(told(hands.pc,["run","Get-Date"]),(3,"hi\n"));same(heard[0],{"pc":"run","script":"Get-Date","seconds":0})
    first=json.dumps({"id":1,"method":"initialize","params":{"protocolVersion":"1"}})+"\n"
    with other_side(lambda m:[{"pc":"end","error":"找不到程序"}] if m["pc"]=="mcp" else []):code,said=told(hands.mcp,"zlc",words=first+json.dumps({"id":2,"method":"tools/list"})+"\n");said=[json.loads(l)["result"] for l in said.splitlines()];assert "zlc 没有启动：找不到程序" in said[0]["instructions"];same(len(said),2)
    hands.WORK=str(folder)
    with other_side(lambda m:[{"ok":{"text":"已发出。"}}] if [Path(f).name for f in m["args"]["files"]]==["a.bin"] else [{"error":"没有这个编号的消息"}]) as heard:
        call=lambda **a:json.dumps({"id":3,"method":"tools/call","params":{"name":"reply","arguments":a}})+"\n"
        for given,text,wrong in ((dict(files=["a.bin"],text="x"),"已发出。",False),(dict(text="y",to=9,files=[]),"没有这个编号的消息",True),(dict(files=["nix"]),"没有这个文件：nix",True)):
            said=json.loads(told(lambda:hands.serve([call(**given)],[hands.REPLY]))[1])["result"];same((said["content"][0]["text"],said["isError"]),(text,wrong))
    with other_side(lambda m:[{"ok":{"text":m["args"].get("token","")+Path(m["args"]["file"]).name}}]):
        same(told(hands.share,[str(folder/"a.bin")]),(0,"a.bin\n"));same(told(hands.share,["get","f00","b.txt"]),(0,"f00b.txt\n"))


main()
