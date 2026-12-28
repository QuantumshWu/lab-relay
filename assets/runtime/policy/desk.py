"""The desk of one conversation: everything in its container. This is the only program there that runs as root.

Its input and output carry lines of JSON. Those with `do` and `on` go between the robot service and the brain, those with `pc` between
the desk and the desktop program on the PC. The rights in here:
1. Claude Code (claude.py) runs as the person, with a group of its own. Only that group reaches /brain, where its transcripts are.
2. Every command runs as the person alone. Claude Code calls `command` for it (hands.py), and this program starts it. So a command
   can neither read what the brain keeps nor the secret with which Claude Code speaks to its model.
3. An owner-level person has `sudo`. What it changes in the system is saved for all desks (layer.py).
"""
import asyncio
import contextlib
import itertools
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

HERE=Path(__file__).resolve().parent
sys.path.insert(0,str(HERE))
import layer
from claude import BIN,GROUP,LINE,PERSON,WORK,Brain

RUN=Path("/run/labtwin")
LARK="/usr/local/bin/lark-cli"
SHARED="/.labtwin-python"  # The Python environment of `sudo`. Its packages are there for everybody.
SCIENCE="/opt/labtwin/science"
SYSTEM="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
MOST=64*1024  # Bytes of what a typed command has printed.
KINDS={400:"invalid_request_error",401:"authentication_error",403:"permission_error",413:"request_too_large",429:"rate_limit_error"}
OLD_STYLE=b"font.family : Noto Sans SC, DejaVu Sans\naxes.unicode_minus : True\nfigure.dpi : 125\nsavefig.dpi : 160\n"
TASKS=set()


class Refusal(Exception):
    """A sentence for the brain."""


def spawn(work):
    """The loop itself does not keep a task."""
    task=asyncio.ensure_future(work)
    TASKS.add(task)
    task.add_done_callback(TASKS.discard)
    return task


def python(venv):
    """The Python environment of a folder, made with the rights of its owner. Its own packages come first, then those of `sudo`,
    then those of the image."""
    if venv.is_symlink():venv.unlink()  # Until 1.7 the owner's folder had none of its own.
    ours="lib/python*/site-packages/labtwin-science.pth"  # It comes last. Without it the environment is not complete.
    if not (venv/"bin/python").is_file() or not any(venv.glob(ours)):subprocess.run(["/usr/local/bin/python3","-IB","-m","venv",venv],check=True)
    for site in venv.glob("lib/python*/site-packages"):
        (site/"labtwin-science.pth").write_text("".join(f"{p}\n" for p in (f"{SHARED}/lib/{site.parent.name}/site-packages",SCIENCE) if not str(site).startswith(p)))


def both_ends(output):
    """What a command has printed. The end says how it went, so of more than fits the middle is left out."""
    size=output.seek(0,2)
    output.seek(0)
    if size<=MOST:return output.read().decode("utf8","replace")
    first=output.read(MOST//4)
    output.seek(size-MOST*3//4)
    return first.decode("utf8","replace")+f"\n〔这里省略了约 {(size-MOST)//1024+1} KB。需要全部时让命令写进工作文件〕\n"+output.read().decode("utf8","replace")


class Desk:
    def __init__(self):
        self.numbers=itertools.count(1)
        self.jobs={}  # Requests to the PC that are not over yet: who gets their lines.
        self.calls={}  # Questions to the robot service: who waits for the answer.
        self.typed={}  # Commands that a person has typed, by the number of the service.
        self.sessions={}  # Of the programs in here: `brain` for its MCP servers, `typed` for what a person has typed.
        self.secret=secrets.token_urlsafe(32)
        self.fault=None  # Why the model has not answered the last request: the status and the sentence.
        self.away=None
        self.ended=asyncio.Event()
        self.prepared=None
        self.changing=set()  # Every `sudo` under way, until its changes are saved.
        self.saving=asyncio.Lock()
        proxies={k.lower():v for k,v in os.environ.items() if k.lower() in ("http_proxy","https_proxy","no_proxy")}
        proxies["no_proxy"]=",".join(filter(None,(proxies.get("no_proxy"),"127.0.0.1,localhost")))
        self.outside={**proxies,**{k.upper():v for k,v in proxies.items()},**{k:os.environ[k] for k in ("TZ","SSL_CERT_FILE","SSL_CERT_DIR") if k in os.environ}}

    # --- The lines ---

    def send(self,line):self.out.write(json.dumps(line).encode()+b"\n")

    async def live(self):
        loop=asyncio.get_running_loop()
        self.out=asyncio.StreamWriter(*await loop.connect_write_pipe(asyncio.streams.FlowControlMixin,sys.stdout),None,loop)
        lines=asyncio.StreamReader(limit=LINE)
        await loop.connect_read_pipe(lambda:asyncio.StreamReaderProtocol(lines),sys.stdin)
        loop.add_signal_handler(signal.SIGTERM,self.ended.set)
        begin=json.loads(await lines.readline())
        self.admin=begin["admin"]
        for path,mode in (("/brain/claude",0o700),(RUN,0o755)):
            os.makedirs(path,exist_ok=True)
            os.chmod(path,mode)
        os.chown("/brain/claude",PERSON,GROUP)
        self.errors=open(RUN/"claude.log","ab",buffering=0)
        spawn(self.ready()).add_done_callback(lambda f:f.cancelled() or f.exception())  # Commands wait for it, the brain does not.
        self.open_door(loop)
        server=await asyncio.start_server(self.model,"127.0.0.1",0,limit=LINE)
        self.brain=Brain(self,begin,"http://127.0.0.1:%d"%server.sockets[0].getsockname()[1])
        spawn(self.brain.live())
        listening=spawn(self.listen(lines))
        listening.add_done_callback(lambda _:self.ended.set())
        await self.ended.wait()
        await self.leave()

    async def listen(self,lines):
        while line:=await lines.readline():
            m=json.loads(line)
            do=m.get("do")
            if "pc" in m:
                heard=self.jobs.pop(m["id"],None) if m["pc"]=="end" else self.jobs.get(m["id"])
                if heard:heard(m)
            elif do=="say":spawn(self.brain.say(m["n"],m["text"],m.get("see") or [],m.get("soon",False)))
            elif do=="stop":spawn(self.brain.stop())
            elif do=="new":spawn(self.brain.new())
            elif do=="run":self.typed[m["id"]]=spawn(self.run(m["id"],m["command"],m["seconds"]))
            elif do=="halt" and m["id"] in self.typed:self.typed[m["id"]].cancel()
            elif do=="answer" and (waiting:=self.calls.pop(m["id"],None)):waiting.set_result(m)
            elif do=="leave":return

    async def leave(self):
        """Everything ends in order: the transcript is complete, the changes of the system are saved."""
        self.part()
        await self.brain.leave()
        self.sweep()
        if self.changing:await asyncio.wait(self.changing)
        with contextlib.suppress(OSError):await self.out.drain()

    def request(self,line,heard):
        """Something for the program on the PC. `heard` gets every line that comes back. The last one is `end`."""
        i=next(self.numbers)
        self.jobs[i]=heard
        self.send({**line,"id":i})
        return i

    def part(self):
        """What is ended from now on, nobody has asked for that. The prepared programs of the lab go on, and a later desk can follow them."""
        self.send({"pc":"part"})

    def drop(self,i):
        """Nobody waits for it any more."""
        if self.jobs.pop(i,None):self.send({"pc":"stop","id":i})

    async def call(self,name,**args):
        """Something that only the robot service can do."""
        i=next(self.numbers)
        self.calls[i]=answer=asyncio.get_running_loop().create_future()
        self.send({"on":"call","id":i,"name":name,"args":args})
        try:said=await answer
        finally:self.calls.pop(i,None)
        if "error" in said:raise Refusal(said["error"])
        return said["ok"]

    # --- The model ---

    async def model(self,reader,writer):
        """The Messages API for Claude Code, on this machine only. The program on the PC answers, so everything is only passed on."""
        try:
            first,*rest=(await reader.readuntil(b"\r\n\r\n")).decode("latin-1").split("\r\n")
            headers={k.strip().lower():v.strip() for k,_,v in (r.partition(":") for r in rest if r)}
            body=await reader.readexactly(int(headers.get("content-length") or 0))
            if headers.get("authorization")!="Bearer "+self.secret:return self.refuse(writer,401,"not for you")
            if not first.startswith(("POST /v1/messages ","POST /v1/messages?")):return self.refuse(writer,404,"not here")
            i=next(self.numbers)
            begun=False
            def heard(m):
                nonlocal begun
                if m["pc"]=="away":return self.is_away(m["why"])
                if m["pc"]=="event":
                    if not begun:writer.write(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n")
                    begun,self.fault=True,None
                    self.is_away(None)
                    return writer.write(f"event: {m['event']['type']}\ndata: {json.dumps(m['event'])}\n\n".encode())
                if "error" in m:
                    status=m.get("status") or 500
                    self.fault=status,m["error"]
                    if status>=500:self.is_away("busy" if status==529 else "network")  # Claude Code tries it again.
                    if not begun:self.refuse(writer,503 if status==529 else status,m["error"])  # After three 529 it would give up.
                writer.close()  # In the middle of an answer this is a broken connection, and Claude Code asks once more.
            self.jobs[i]=heard
            known={k:v for k,v in headers.items() if k.startswith(("anthropic-","x-claude-code-"))}
            # It is JSON already, up to many megabytes. A line break in it can only stand between two values.
            self.out.write(b'{"pc":"model","id":%d,"headers":%s,"request":'%(i,json.dumps(known).encode())+body.replace(b"\n",b" ").replace(b"\r",b" ")+b"}\n")
            await reader.read(1)  # Claude Code has closed it: it has everything, or it wants no more.
            self.drop(i)
        except (OSError,asyncio.IncompleteReadError):pass
        finally:writer.close()

    def refuse(self,writer,status,text):
        error=json.dumps({"type":"error","error":{"type":KINDS.get(status,"api_error"),"message":text}}).encode()
        writer.write((f"HTTP/1.1 {status} No\r\ncontent-type: application/json\r\ncontent-length: {len(error)}\r\nconnection: close\r\n"+
            ("x-should-retry: false\r\n" if status<500 else "")+"\r\n").encode()+error)

    def is_away(self,why):
        """The model is out of reach, or it is back."""
        if why!=self.away:self.send({"on":"away","why":why})
        self.away=why

    # --- The hands ---

    def open_door(self,loop):
        os.makedirs(BIN,exist_ok=True)
        shutil.copy(HERE/"hands.py",BIN+"/hands.py")
        os.chmod(BIN+"/hands.py",0o755)
        for name in ("command","sudo","lark-cli","pc","mcp","reply","share"):
            with contextlib.suppress(FileExistsError):os.symlink("hands.py",f"{BIN}/{name}")
        os.chmod(LARK,0o711)  # Nobody can read the environment of a program whose file is not readable, and there its token is.
        self.door=socket.socket(socket.AF_UNIX)
        self.door.bind(str(RUN/"desk.sock"))
        os.chmod(RUN/"desk.sock",0o666)
        self.door.listen(64)
        self.door.setblocking(False)
        loop.add_reader(self.door,lambda:spawn(self.hand(self.door.accept()[0])))

    async def hand(self,link):
        """One of hands.py. With its first byte come its input and output, then a line that says what it wants."""
        loop=asyncio.get_running_loop()
        link.setblocking(False)
        here=asyncio.Event()
        loop.add_reader(link,here.set)
        await here.wait()
        loop.remove_reader(link)
        fds=socket.recv_fds(link,1,4)[1]
        reader,writer=await asyncio.open_unix_connection(sock=link,limit=LINE)
        def tell(line):writer.write(json.dumps(line).encode()+b"\n")
        try:
            wants=json.loads(await reader.readline() or "{}")
            what=wants.get("what")
            if what=="pc":await self.pass_on(reader,writer,tell)
            elif what in ("reply","share"):tell({"ok":await self.call(what,**wants["args"])})
            elif what:await self.stand_in(wants,fds,reader,tell)
        except Refusal as no:tell({"error":str(no)})
        except OSError:pass
        finally:
            for fd in fds:os.close(fd)
            writer.close()

    async def pass_on(self,reader,writer,tell):
        """Lines between a hand and the program on the PC."""
        def heard(m):
            tell(m)
            if m["pc"]=="end":writer.close()
        async def line():
            m=json.loads(await reader.readline() or "{}")
            return m if m.get("pc") in ("run","get","put","programs","program","mcp","line") else None  # Not the model, and nothing in the name of the brain.
        if not (first:=await line()):return
        i=self.request(first,heard)
        while more:=await line():
            self.send({**more,"id":i})
            await self.out.drain()
        self.drop(i)

    async def stand_in(self,wants,fds,reader,tell):
        """Runs a program in the place of a hand. A signal for the hand is meant for it. If the hand is killed, it is killed too."""
        program=Program(self,fds,f"/proc/self/fd/{fds[3]}")
        work=asyncio.ensure_future({"command":self.command,"sudo":self.sudo,"lark-cli":self.lark}[wants["what"]](program,wants))
        def signalled(n):program.signal(n) if program.process else work.cancel()  # It may still wait for something. Then it does not start at all.
        async def signals():
            with contextlib.suppress(OSError):
                while numbers:=await reader.read(16):
                    for n in numbers:signalled(n)
            signalled(signal.SIGKILL)
        listening=asyncio.ensure_future(signals())
        try:tell({"code":await work})
        except asyncio.CancelledError:pass
        finally:listening.cancel()

    async def command(self,program,wants):
        """A command of the brain, or one of its MCP servers. These are ours and stay as long as the brain."""
        text=wants["argv"][0]
        server=text.startswith(BIN+"/")
        if not server:await self.ready()
        return await program.run(["/bin/bash","-c",text],self.environment(),part="brain" if server else None)

    async def sudo(self,program,wants):
        argv=wants["argv"]
        if not self.admin:raise Refusal("只有所有者和与所有者同级的人可以改这里的系统")
        while argv and argv[0] in ("-n","-E","-H","-S","--"):argv=argv[1:]
        if not argv or argv[0].startswith("-"):raise Refusal("用法：sudo <命令>")
        self.changing.add(me:=asyncio.current_task())
        me.add_done_callback(self.changing.discard)
        await self.ready()
        async with self.saving:
            if not self.changes.before:await asyncio.to_thread(self.changes.look)
        code=await program.run(["/usr/bin/env",*argv],self.environment(root=True),user=0)
        async with self.saving:
            try:await asyncio.to_thread(self.changes.save)
            except Exception as e:program.note(f"系统的改动没有保存（{type(e).__name__}: {e}）。之前保存的还在。")
            else:
                if self.changes.conflicts:program.note("这些文件在 LabTwin 更新时也变了，现在用的是这里改过的："+", ".join(list(self.changes.conflicts)[:24]))
        return code

    async def lark(self,program,wants):
        """Feishu's own tool, with the identity of the robot. The robot service says whether this person may do that, and with which arguments.
        Where Feishu would show more than this person may see, the service gives the answer itself."""
        text=wants.get("stdin")
        said=await self.call("feishu",argv=wants["argv"],stdin=text)
        if "print" in said:return await program.run(["/bin/cat"],{},text=said["print"]+"\n") or said["code"]
        with tempfile.TemporaryDirectory(dir=RUN) as folder:
            os.chmod(folder,0o755)  # It has settings such as a proxy there. Nobody but root may write them.
            return await program.run([LARK,*said["argv"]],{**self.outside,"HOME":folder,"PATH":SYSTEM,"LANG":"C.UTF-8","LARKSUITE_CLI_CONFIG_DIR":folder,
                "LARKSUITE_CLI_APP_ID":said["app"],"LARKSUITE_CLI_TENANT_ACCESS_TOKEN":said["token"],"LARKSUITE_CLI_BRAND":said["brand"],"LARKSUITE_CLI_DEFAULT_AS":"bot",
                "LARKSUITE_CLI_NO_UPDATE_NOTIFIER":"1","LARKSUITE_CLI_NO_SKILLS_NOTIFIER":"1","LARK_CLI_NO_PROXY_WARN":"1"},text=text)

    # --- Programs ---

    def prepare(self):
        """What commands find: the system with the changes of `sudo`, and the Python environment. In a new conversation it takes some seconds."""
        self.changes=layer.Changes(readonly=not self.admin)
        self.changes.restore()
        if self.admin:
            with self.changes.alone():python(Path(SHARED))
        subprocess.run(["/usr/local/bin/python3","-IBS",__file__,"--python",WORK+"/.venv"],check=True,cwd=WORK,user=PERSON,group=PERSON,extra_groups=[],stdout=subprocess.DEVNULL,
            env={"HOME":WORK+"/.home","PATH":SYSTEM,"PIP_NO_INDEX":"1"})

    async def ready(self):
        """If something has gone wrong with it, the next command tries it again."""
        if not self.prepared or self.prepared.done() and self.prepared.exception():self.prepared=spawn(asyncio.to_thread(self.prepare))
        try:await asyncio.shield(self.prepared)
        except Exception as e:raise Refusal(f"这里的环境没有准备好：{e}") from e

    def environment(self,root=False):
        """Of a command. Nothing of what the brain itself has been given is in it."""
        name,home,venv=("root","/root",SHARED) if root else ("person",WORK+"/.home",WORK+"/.venv")
        env={**self.outside,"HOME":home,"USER":name,"LOGNAME":name,"SHELL":"/bin/bash","LANG":"C.UTF-8","LC_ALL":"C.UTF-8","TERM":"dumb","GIT_EDITOR":"true",
            "DEBIAN_FRONTEND":"noninteractive","PATH":f"{BIN}:{venv}/bin:{home}/.local/bin:{SHARED}/bin:{SYSTEM}","VIRTUAL_ENV":venv,"PYTHONUNBUFFERED":"1",
            "PYTHONDONTWRITEBYTECODE":"1","PIP_DISABLE_PIP_VERSION_CHECK":"1","MPLBACKEND":"Agg","MPLCONFIGDIR":home+"/.matplotlib","OPENBLAS_NUM_THREADS":"1","OMP_NUM_THREADS":"1"}
        if not os.path.exists(home+"/.matplotlib/matplotlibrc"):env["MATPLOTLIBRC"]=SCIENCE+"/labtwin.mplstyle"  # The plot style of the lab.
        return env

    async def launch(self,argv,env,user=PERSON,group=None,part=None,**more):
        """Every program in here starts by this, each as a session of its own."""
        process=await asyncio.create_subprocess_exec(*argv,env=env,user=user,group=user if group is None else group,extra_groups=[],umask=0o022,start_new_session=True,**more)
        self.sessions[process.pid]=part
        if group is None:
            with contextlib.suppress(OSError):Path(f"/proc/{process.pid}/oom_score_adj").write_text("500")  # If the memory runs out, a command ends and not the brain.
        return process

    def sweep(self,*spared):
        """Ends every program in here but those parts, and what this one runs for itself. A new one may start meanwhile, so it looks until there is none."""
        for _ in range(200):
            found=False
            for path in Path("/proc").iterdir():
                if not path.name.isdigit() or int(path.name) in (1,os.getpid()):continue
                try:
                    about=dict(row.split(":\t",1) for row in (path/"status").read_text().splitlines() if ":\t" in row)
                    session=os.getsid(int(path.name))
                    part="brain" if about["Gid"].split()[1]==str(GROUP) else self.sessions.get(session)
                    if about["State"][0]=="Z" or part in spared or session==os.getsid(0):continue
                    os.kill(int(path.name),signal.SIGKILL)
                    found=True
                except OSError:pass  # It has just ended.
            if not found:return
            time.sleep(.005)

    async def run(self,i,command,seconds):
        """A command that a person has typed."""
        try:await self.ready()
        except Refusal as no:return self.send({"on":"ran","id":i,"error":str(no)})
        with tempfile.TemporaryFile() as output:
            process=await self.launch(["/bin/bash","-c",command],self.environment(),part="typed",cwd=WORK,stdin=subprocess.DEVNULL,stdout=output,stderr=subprocess.STDOUT)
            late=""
            try:await asyncio.wait_for(process.wait(),seconds)
            except TimeoutError:late=f"\n〔超过 {seconds} 秒，已停止〕"
            finally:
                with contextlib.suppress(ProcessLookupError):os.killpg(process.pid,signal.SIGKILL)
                self.typed.pop(i,None)
            code=await process.wait()
            self.send({"on":"ran","id":i,"code":code if code>=0 else 128-code,"output":both_ends(output)+late})

    async def read(self,path):
        """A file of the person, with the rights of the person."""
        process=await self.launch(["/bin/cat","--",path],{},cwd=WORK,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
        return (await process.communicate())[0]

    def last_words(self):
        """What Claude Code has printed about its trouble."""
        return (RUN/"claude.log").read_text(errors="replace").strip().rpartition("\n")[2][-300:]


class Program:
    """One that runs in the place of a hand, with its input and output."""
    def __init__(self,desk,fds,cwd):self.desk,self.fds,self.cwd,self.process=desk,fds,cwd,None

    async def run(self,argv,env,text=None,**more):
        self.process=process=await self.desk.launch(argv,env,cwd=self.cwd,stdin=self.fds[0] if text is None else subprocess.PIPE,stdout=self.fds[1],stderr=self.fds[2],**more)
        if text is not None:await process.communicate(text.encode())
        return await process.wait()

    def signal(self,number):
        with contextlib.suppress(ProcessLookupError):os.killpg(self.process.pid,number)

    def note(self,text):
        with contextlib.suppress(OSError):os.write(self.fds[2],f"\nsudo: {text}\n".encode())


if __name__=="__main__":
    os.umask(0o022)
    if sys.argv[1:2]==["--python"]:
        os.makedirs(WORK+"/.home",exist_ok=True)
        python(Path(sys.argv[2]))
        # Until 1.7 every folder got this file. It would hide the plot style of the lab. One that the person has changed stays.
        old=Path(WORK,".home/.matplotlib/matplotlibrc")
        if old.is_file() and old.read_bytes()==OLD_STYLE:old.unlink()
    else:asyncio.run(Desk().live())
