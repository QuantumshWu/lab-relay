#!/usr/local/bin/python3 -IBS
"""The hands of the brain: small programs in a desk that hand something to its supervisor (desk.py) and end as it ends there.
One file with several names in /opt/labtwin/bin. What they do for the brain they do with the rights of the person."""
import base64
import contextlib
import itertools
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
HELP="""pc run ['<script>']            run a script on the PC of the lab (PowerShell on Windows, zsh on a Mac). Without an argument it comes from the input:
                              pc run <<'END' … END
pc get <path on the PC> [file]    copy a file or picture from the PC to here
pc put <file> <path on the PC>    copy a file from here to the PC
pc programs                   the prepared programs of the lab
pc program <name> [input]     run one of them; the input can also come from a pipe
The output comes as it is printed, the exit code is that of the script. It may run as long as it needs."""
REPLY={"name":"reply","description":"把内容立刻发到飞书聊天里，答复某一条消息。一轮结束时最后写的文字会自动发出，作为对开始这一轮的那条消息的答复，用不着这个工具。"
    "只给 files 不给 text 时，这些文件和这一轮最后的答复一起发出。","inputSchema":{"type":"object","properties":{
        "to":{"type":"integer","description":"答复哪条消息：它的编号 n。不写就是开始这一轮的那条"},
        "text":{"type":"string","description":"Markdown 文字"},
        "files":{"type":"array","items":{"type":"string"},"description":"要发的文件和图片的路径，最多 8 个，每个不超过 30 MB"}}}}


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
    """A picture, a file or a long text from a server is laid into the work folder as well. Where Claude Code keeps it, no command can open it."""
    import mimetypes
    paths=[]
    try:
        m=json.loads(text)
        given=m["result"]["content"]
        for c in [c.get("resource") or c for c in given]:
            words=c.get("text") or ""
            if data:=c.get("data") or c.get("blob"):data=base64.b64decode(data)
            elif len(words)>10000:data=words.encode()
            else:continue
            kind=mimetypes.guess_extension(c.get("mimeType") or "") or os.path.splitext(c.get("uri") or "")[1] or (".txt" if words else ".bin")
            os.makedirs(WORK+"/mcp",exist_ok=True)
            fd,path=tempfile.mkstemp(kind,server+"-",WORK+"/mcp")
            with open(fd,"wb") as f:f.write(data)
            paths.append(path)
        if paths:given.insert(0,{"type":"text","text":"已存为文件："+"、".join(paths)})  # First. Of a long result the brain sees the beginning.
    except (ValueError,LookupError,TypeError,AttributeError,OSError):return text  # It goes on as it is.
    return json.dumps(m,ensure_ascii=False) if paths else text


def mcp(server):
    """An MCP server of the PC, line by line. If it does not start, the brain gets the reason in the words with which a server introduces itself."""
    first=sys.stdin.readline()
    link=ask_pc([{"pc":"mcp","server":server},{"pc":"line","text":first.rstrip("\n")}])
    def more():
        for line in sys.stdin:say(link,{"pc":"line","text":line.rstrip("\n")})
        link.shutdown(socket.SHUT_WR)
    for n,m in enumerate(heard(link)):
        if m["pc"]=="line":print(kept(server,m["text"]),flush=True)
        elif n:return m.get("code",1)
        else:return serve(itertools.chain([first],sys.stdin),words=f"电脑上的 MCP 服务器 {server} 没有启动："+(m.get("error") or f"它马上就结束了，代码 {m['code']}"))
        if not n:threading.Thread(target=more,daemon=True).start()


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


def serve(lines,tools=(),words=""):
    """A small MCP server of our own."""
    for line in lines:
        m=json.loads(line)
        if "id" not in m or "method" not in m:continue
        said={}
        if m["method"]=="initialize":said={"protocolVersion":m["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"labtwin","version":"2"},"instructions":words}
        elif m["method"]=="tools/list":said={"tools":tools}
        elif m["method"]=="tools/call":
            try:text,wrong=send(m["params"].get("arguments") or {}),False
            except (Wrong,OSError) as e:text,wrong=str(e),True
            said={"content":[{"type":"text","text":text}],"isError":wrong}
        print(json.dumps({"jsonrpc":"2.0","id":m["id"],"result":said}),flush=True)
    return 0


def main():
    name,argv=os.path.basename(sys.argv[0]),sys.argv[1:]
    try:
        if name=="pc":return pc(argv)
        if name=="mcp":return mcp(argv[0])
        if name=="reply":return serve(sys.stdin,[REPLY])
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
