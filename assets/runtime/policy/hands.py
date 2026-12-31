#!/usr/local/bin/python3 -IBS
"""The hands of the brain: small programs in a desk that hand something to its supervisor (desk.py) and end as it ends there.
One file with several names in /opt/labtwin/bin. What they do for the brain they do with the rights of the person."""
import base64
import contextlib
import json
import os
import shutil
import signal
import socket
import sys
import tempfile
import threading

SOCKET="/run/labtwin/desk.sock"
WORK="/workspace"
PART=1<<20
HELP="""pc run ['<script>']            run a script on the PC of the lab (PowerShell on Windows, zsh on a Mac, bash on Linux). Without an argument it comes from the input:
                              pc run <<'END' … END
pc get <path on the PC> [file]    copy a file or picture from the PC to here
pc put <file> <path on the PC>    copy a file from here to the PC
pc programs                   the prepared programs of the lab
pc program <name> [input]     run one of them; the input can also come from a pipe
The output comes as it is printed, the exit code is that of the script. It may run as long as it needs."""
REPLY={"name":"reply","description":"把内容立刻发到飞书聊天里，答复某一条消息。这一轮里写的文字在一轮结束时会自动发出，作为对开始这一轮的那条消息的答复，用不着这个工具。"
    "只给 files 不给 text 时，这些文件和这一轮的答复一起发出。","inputSchema":{"type":"object","properties":{
        "to":{"type":"integer","description":"答复哪条消息：它的编号 n。不写就是开始这一轮的那条"},
        "text":{"type":"string","description":"Markdown 文字"},
        "files":{"type":"array","items":{"type":"string"},"description":"要发的文件和图片的路径，最多 8 个，每个不超过 30 MB"}}}}

GOAL={"name":"goal","description":"设定目标。设定后，每一轮结束时由模型判断 condition 是否已经达到：没有达到就自动开始下一轮，达到了或者判断为做不到才停下来。"
    "连续 9 轮没有达到也会停，对方再说话时接着做。它从这一轮结束时开始。condition 留空是取消目标。","inputSchema":{"type":"object","properties":{
        "condition":{"type":"string","description":"达到什么才算完成"}}}}

SCHEDULE={"name":"schedule","description":"定时。到了时间，你会在这个对话里收到 text，像收到一条新消息一样开始一轮，结果发在新的卡片里，接在现在这条消息下面。"
    "对话关闭、机器人重启或更新以后仍然有效。电脑或机器人当时没有运行，恢复后补做一次。只看得到、也只能取消这个对话里的定时。要修改就先取消再设。",
    "inputSchema":{"type":"object","required":["action"],"properties":{
        "action":{"type":"string","enum":["set","list","cancel"]},
        "at":{"type":"string","description":"set：第一次的时间，RFC 3339，带时区，例如 2027-01-04T09:00:00+08:00"},
        "repeat":{"type":"string","description":"set：重复规则，RFC 5545 的 RRULE，从 at 算起，例如 FREQ=WEEKLY 或 FREQ=WEEKLY;INTERVAL=2。不写就只做一次"},
        "text":{"type":"string","description":"set：到时候交给你自己的话。写完整，那时可能已经是新的对话"},
        "id":{"type":"integer","description":"cancel：定时的编号"}}}}

START={"name":"labtwin_start","description":"再启动一次电脑上的这个 MCP 服务器。启动以后，它自己的工具就在这里。","inputSchema":{"type":"object","properties":{}}}
ANSWER=100  # So many seconds a server of the PC has for its first answer. Claude Code itself would give up after 120.
LONG=30_000  # Characters that the brain sees of a result from a server, as many as Claude Code shows of the output of a command.


class Wrong(Exception):
    """A sentence for the brain."""


def hand(what,**more):
    """Hands it over together with our own input and output, so what runs there reads and writes in our place."""
    link=socket.socket(socket.AF_UNIX)
    link.connect(SOCKET)
    socket.send_fds(link,[b"\0"],[0,1,2,os.open(".",os.O_PATH)])
    say(link,{"what":what,**more})
    return link


def say(link,line):link.sendall(json.dumps(line).encode()+b"\n")


def heard(link):
    """What comes back, line by line."""
    for line in link.makefile("rb"):yield json.loads(line)
    raise Wrong("the desk is closing")


def follow(link):
    """Until the program there has ended. A signal for us is meant for it, and if we are killed it is killed too."""
    for n in (signal.SIGHUP,signal.SIGINT,signal.SIGQUIT,signal.SIGTERM,signal.SIGUSR1,signal.SIGUSR2):
        signal.signal(n,lambda n,_:link.send(bytes([n])))
    end=next(heard(link))
    if "error" in end:raise Wrong(end["error"])
    return end["code"] if end["code"]>=0 else 128-end["code"]


def piped():
    """What comes by a pipe or a here-document."""
    return "" if sys.stdin is None or sys.stdin.isatty() else sys.stdin.buffer.read().decode("utf-8","replace")


def ask_pc(lines):
    """A request to the PC, in one or more lines. If it is refused in the middle of them, the answer says why."""
    link=hand("pc")
    with contextlib.suppress(BrokenPipeError):
        for line in lines:say(link,line)
    return link


def on_pc(lines,into=None):
    """`into`: a file for what comes."""
    for m in heard(ask_pc(lines)):
        if m["pc"]=="out":
            sys.stdout.write(m["text"])
            sys.stdout.flush()
        elif m["pc"]=="data":into.write(base64.b64decode(m["data"]))
        elif m["pc"]=="end":
            if "error" in m:raise Wrong(m["error"])
            return m["code"]


def pieces(file,path):
    """A file in parts, the last one without `more`."""
    part=file.read(PART)
    while True:
        after=file.read(PART)
        yield {"pc":"put","path":path,"data":base64.b64encode(part).decode(),**({"more":True} if after else {})}
        if not after:return
        part=after


def pc(argv):
    verb,given=(argv[0],argv[1:]) if argv else ("",[])
    if verb in ("","help","-h","--help") or given and given[0] in ("-h","--help"):
        print(HELP)
        return 0
    if verb=="run":
        script=" ".join(given) if given and given!=["-"] else piped()
        if not script.strip():raise Wrong("no script: pc run '<script>', or give it by a here-document")
        return on_pc([{"pc":"run","script":script,"seconds":0}])
    if verb=="get" and len(given) in (1,2):
        name=given[0].replace("\\","/").rstrip("/").rpartition("/")[2]
        file=given[1] if len(given)==2 else name
        if os.path.isdir(file):file=os.path.join(file,name)
        new=file+".part"
        try:
            with open(new,"wb") as f:on_pc([{"pc":"get","path":given[0]}],into=f)
            os.replace(new,file)
        finally:
            if os.path.exists(new):os.unlink(new)
        print(f"{file} ({os.path.getsize(file)} bytes)")
        return 0
    if verb=="put" and len(given)==2:
        with open(given[0],"rb") as f:return on_pc(pieces(f,given[1]))
    if verb=="programs" and not given:return on_pc([{"pc":"programs"}])
    if verb=="program" and given:return on_pc([{"pc":"program","name":given[0],"input":" ".join(given[1:]) or piped()}])
    print(HELP,file=sys.stderr)
    return 2


def kept(server,text):
    """Pictures and files from a server are laid into the work folder, and so is all that it says if that is long. There the brain and its
    commands can open them. Of a long text the brain sees the beginning. Claude Code itself would keep it where no command gets at it."""
    import mimetypes
    paths=[]
    def lay(data,about,end):
        kind="" if (mime:=about.get("mimeType") or "")=="application/octet-stream" else mimetypes.guess_extension(mime) or ""
        os.makedirs(WORK+"/mcp",exist_ok=True)
        fd,path=tempfile.mkstemp(kind or os.path.splitext(about.get("uri") or "")[1] or end,server+"-",WORK+"/mcp")
        with open(fd,"wb") as f:f.write(data)
        paths.append(path)
        return path
    try:
        m=json.loads(text)
        result=m["result"]
        given,more=result["content"],result.get("structuredContent")
        # Claude Code shows only this part if there is one. Most servers say the same in words.
        if more is not None and not same([c["text"] for c in given if c.get("text")],more):given.append({"type":"text","text":json.dumps(more,ensure_ascii=False)})
        parts=[c.get("resource") or c for c in given]
        for c in parts:
            if data:=c.get("data") or c.get("blob"):lay(base64.b64decode(data),c,".bin")
        said=[c for c in parts if c.get("text")]
        if (size:=sum(len(c["text"]) for c in said))>LONG:
            path,left=lay("\n".join(c["text"] for c in said).encode("utf8","replace"),said[0] if len(said)==1 else {},".txt"),LONG
            for n,c in enumerate(said,1):
                c["text"],left=c["text"][:left],left-len(c["text"])
                if left<=0:break
            c["text"]+=f"\n…（共 {size} 个字符，全文在 {path}）"
            beyond={id(c) for c in said[n:]}
            result["content"]=given=[c for c,part in zip(given,parts) if id(part) not in beyond]
    except (ValueError,LookupError,TypeError,AttributeError,OSError):return text  # It goes on as it is.
    if not paths:return text
    result.pop("structuredContent",None)
    given.insert(0,{"type":"text","text":"已存为文件："+"、".join(paths)})
    return json.dumps(m)


def same(texts,data):
    """A server often gives a list also as one text for each of its elements."""
    def read(text):
        try:return json.loads(text)
        except ValueError:return text
    whole=[read(t) for t in texts]
    return any(data in (x,{"result":x}) for x in (*whole,whole,*texts))


def message(line):
    """A server may also print something that is none."""
    try:m=json.loads(line)
    except ValueError:return {}
    return m if isinstance(m,dict) else {}


def started(server,hello):
    """The line to a server of the PC, what comes over it, and its answer to the first words."""
    link=ask_pc([{"pc":"mcp","server":server},{"pc":"line","text":hello}])
    link.settimeout(ANSWER)
    lines,number=heard(link),json.loads(hello)["id"]
    try:
        for m in lines:
            if m["pc"]!="line":raise Wrong(m.get("error") or f"它马上就结束了，代码 {m['code']}。")
            said=message(m["text"])
            if said.get("id")!=number:continue
            if "error" in said:raise Wrong(said["error"].get("message"))
            link.settimeout(None)
            return link,lines,said
    except (Wrong,OSError) as why:
        with contextlib.suppress(OSError):link.shutdown(socket.SHUT_RDWR)  # What has come up of it ends there.
        raise Wrong(f"电脑上的 MCP 服务器 {server} 没有启动：{why if isinstance(why,Wrong) else f'{ANSWER} 秒内没有应答。'}") from None


def mcp(server):
    """An MCP server of the PC, line by line. While it does not run its place is held here: the brain gets the reason, and each call tries
    to start it again. So it is there as soon as somebody has opened its program, and no message waits for it."""
    def put(line):
        sys.stdout.write((line if isinstance(line,str) else json.dumps(line))+"\n")
        sys.stdout.flush()
    def answer(name,**result):put({"jsonrpc":"2.0","id":name,"result":result})
    def tell(name,text,wrong=False):answer(name,content=[{"type":"text","text":text}],isError=wrong)
    asked={}  # What Claude Code has asked the server, by its number.
    late=[]  # The call that has started the server. It is answered when Claude Code knows the tools, then they are there for the next step.
    def settle():
        if late:tell(*late.pop())
    if not (hello:=sys.stdin.readline().rstrip("\n")):return 0
    try:
        link,lines,first=started(server,hello)
        put(first)
    except (Wrong,OSError) as why:
        m=json.loads(hello)
        answer(m["id"],protocolVersion=m["params"]["protocolVersion"],capabilities={"tools":{"listChanged":True}},serverInfo={"name":server,"version":""},
            instructions=f"{why}\n工具 {START['name']} 再启动它一次。")
        for line in sys.stdin:
            m=json.loads(line)
            if "id" not in m or "method" not in m:continue
            if m["method"]!="tools/call":
                answer(m["id"],**{"tools":[START]} if m["method"]=="tools/list" else {})
                continue
            try:link,lines,first=started(server,hello)
            except (Wrong,OSError) as why:
                tell(m["id"],str(why),True)
                continue
            say(link,{"pc":"line","text":'{"jsonrpc":"2.0","method":"notifications/initialized"}'})
            if m["params"]["name"]==START["name"]:
                late.append((m["id"],"已启动。\n"+(first["result"].get("instructions") or "")))
                clock=threading.Timer(10,settle)
                clock.daemon=True
                clock.start()
            else:
                asked[m["id"]]=m["method"]
                say(link,{"pc":"line","text":line.rstrip("\n")})
            put({"jsonrpc":"2.0","method":"notifications/tools/list_changed"})
            break
        else:return 0
    def more():
        for line in sys.stdin:
            m=json.loads(line)
            if m.get("method")=="tools/call" and m["params"]["name"]==START["name"]:  # Claude Code goes on offering it.
                tell(m["id"],"它已经在运行。")
                continue
            if "id" in m and "method" in m:asked[m["id"]]=m["method"]
            say(link,{"pc":"line","text":line.rstrip("\n")})
        link.shutdown(socket.SHUT_WR)
    threading.Thread(target=more,daemon=True).start()
    for m in lines:
        if m["pc"]!="line":
            for name in [k for k,what in list(asked.items()) if what=="tools/call"]:tell(name,m.get("error") or f"MCP 服务器 {server} 结束了，代码 {m['code']}。",True)
            return 1
        put(kept(server,m["text"]))
        said=message(m["text"])
        if "method" not in said and asked.pop(said.get("id"),"")=="tools/list":settle()


@contextlib.contextmanager
def passed(names):
    """The robot service fetches files from the working folder only. What lies elsewhere is copied there for the moment."""
    with tempfile.TemporaryDirectory(prefix=".reply-",dir=WORK) as passing:
        files=[]
        for name in names:
            path=os.path.realpath(os.path.join(WORK,name))
            if not os.path.isfile(path):raise Wrong(f"没有这个文件：{name}")
            if not path.startswith(WORK+"/"):path=shutil.copy(path,tempfile.mkdtemp(dir=passing))
            files.append(os.path.relpath(path,WORK))
        yield files


def robot(what,**args):
    """Something that only the robot can do, and what it says to it."""
    said=next(heard(hand(what,args=args)))
    if "error" in said:raise Wrong(said["error"])
    return said["ok"]["text"]


def send(args):
    with passed(args.get("files") or []) as files:return robot("reply",**{**args,"files":files})


def share(argv):
    """A file for somebody else: share <file>, or share get <code> <file>."""
    if len(argv)==3 and argv[0]=="get":print(robot("share",token=argv[1],file=argv[2]))
    elif len(argv)==1:
        with passed([os.path.abspath(argv[0])]) as files:print(robot("share",file=files[0]))
    else:raise Wrong("用法：share 文件，或者 share get 取件码 文件名")
    return 0


OWN={"reply":(REPLY,send),"goal":(GOAL,lambda args:robot("goal",**args)),"schedule":(SCHEDULE,lambda args:robot("schedule",**args))}  # The tools of the brain that only the robot can do.


def serve(lines,tools):
    """A small MCP server of our own. `tools`: for each name what it is and what does it."""
    for line in lines:
        m=json.loads(line)
        if "id" not in m or "method" not in m:continue
        said={}
        if m["method"]=="initialize":said={"protocolVersion":m["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"labtwin","version":"2"}}
        elif m["method"]=="tools/list":said={"tools":[about for about,_ in tools.values()]}
        elif m["method"]=="tools/call":
            does=tools.get(m["params"].get("name"),(None,None))[1]
            try:text,wrong=(does(m["params"].get("arguments") or {}),False) if does else ("没有这个工具",True)
            except (Wrong,OSError) as e:text,wrong=str(e),True
            said={"content":[{"type":"text","text":text}],"isError":wrong}
        print(json.dumps({"jsonrpc":"2.0","id":m["id"],"result":said}),flush=True)
    return 0


def main():
    name,argv=os.path.basename(sys.argv[0]),sys.argv[1:]
    try:
        if name=="pc":return pc(argv)
        if name=="mcp":return mcp(argv[0])
        if name=="reply":return serve(sys.stdin,OWN)
        if name=="share":return share(argv)
        # The other names run something in our place: a command of the brain, a command as root, lark-cli with the robot's identity.
        # `-` is how lark-cli is told to read its input. The rights are looked at before it starts, so the text goes along.
        more={"stdin":piped()} if name=="lark-cli" and any(a=="-" or a.endswith("=-") for a in argv) else {}
        return follow(hand(name,argv=argv,**more))
    except (Wrong,OSError) as wrong:
        print(f"{name}: {wrong}",file=sys.stderr)
        return 1


if __name__=="__main__":
    try:code=main()
    except KeyboardInterrupt:code=130
    sys.exit(code)
