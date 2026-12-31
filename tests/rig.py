"""The robot's service on this PC, without a container: all of robot.py in a hidden process of its own, which can be killed like a container.

Made up are Feishu (made_up_feishu.py), the desktop program (Rig), the brain (Desk), which says exactly what a test has it say, and worker.py with
its folders (Rig.folders). Unix sockets are TCP here, and the signal with which Docker ends a container is a line on stdin. So it runs on Windows too.
"""
import base64,hashlib,importlib,io,json,re,signal,socket,sqlite3,threading
from datetime import datetime,timezone
from pathlib import PurePosixPath
from common import *
import cards
from made_up_feishu import Feishu


def service(folder,url,pipe,work,*times):
    """What the process of the service runs. `times`: talk.REST=1 for a constant, talk=5 for a module whose clock runs five times as fast."""
    import attachments,audience,desks,feishu,inbox,knowledge,robot
    folder=Path(folder)
    feishu.HOME,feishu.settings.__defaults__,audience.FILE,robot.ALIVE,knowledge.SOUL,knowledge.BEFORE=folder,(folder/".env",),folder/"members.json",folder/"alive",folder/"SOUL.md",folder/"labtwin-learning.sqlite3"
    desks.SOCKET,attachments.SOCKET,inbox.Inbox.__init__.__defaults__=str(folder/"pipe"),str(folder/"work"),(folder/"labtwin-inbox.sqlite3",)
    asyncio.start_unix_server=lambda take,path,limit:asyncio.start_server(take,"127.0.0.1",int(pipe),limit=limit)
    asyncio.open_unix_connection=lambda path,limit:asyncio.open_connection("127.0.0.1",int(work),limit=limit)
    def ends(loop,which,do):  # Also when the test is gone.
        if which==signal.SIGTERM:threading.Thread(target=lambda:(sys.stdin.readline(),loop.call_soon_threadsafe(do)),daemon=True).start()
    asyncio.EventLoop.add_signal_handler=ends
    for name,value in (t.split("=") for t in times):
        module,_,name=name.partition(".");setattr(importlib.import_module(module),name or "asyncio",float(value) if name else Faster(float(value)))
    robot.main()


def actor(who):return hashlib.sha256(f"LabTwin-owner-v1\0{Feishu.app}\0{who}".encode()).hexdigest()
def scope(who,chat,thread=""):return hashlib.sha256(json.dumps([who,chat,thread,""],ensure_ascii=False,separators=(",",":")).encode()).hexdigest()


def at(seconds):
    """So many seconds from now, as the brain writes a time."""
    return datetime.fromtimestamp(time.time()+seconds,timezone.utc).isoformat()


AIMLESS={"do":"aim","text":""}  # A stop gives up the goal, whether the service knows of one or not.


class Desk:
    """A desk whose brain is the test."""
    def __init__(self,rig,line):self.rig,self.id,self.about,self.scope,self.actor=rig,line["desk"],line["about"],line["scope"],line["actor"];self.lines=asyncio.Queue();self.given=self.over=False;self.all=[]
    async def next(self,do="say",text="",seconds=10):
        """The next line, which has to be of this kind and to hold this text. Answers that are repeated after a break are passed over.
        So is the end of the goal, which comes with every stop, unless it is asked for."""
        try:
            while (l:=await asyncio.wait_for(self.lines.get(),seconds))["do"]!=do and (l["do"]=="answer" or l==AIMLESS):pass
        except TimeoutError:raise AssertionError(f"no {do} came to the desk within {seconds} s") from None
        if l["do"]!=do or text not in json.dumps(l,ensure_ascii=False):raise AssertionError(f"{do} {text} was expected, {json.dumps(l,ensure_ascii=False)[:600]} came")
        return l
    async def quiet(self,seconds=1):
        """Nothing comes, but the end of the goal after a stop."""
        clock=asyncio.get_running_loop().time;end=clock()+seconds
        with contextlib.suppress(TimeoutError):
            while (l:=await asyncio.wait_for(self.lines.get(),max(.01,end-clock())))==AIMLESS:pass
            raise AssertionError(f"nothing was expected, {l} came")
    def up(self,**line):self.rig.send({"desk":self.id,"line":line})
    def begun(self,*lines,task=None):self.up(on="begun",n=[n for l in lines for n in l["n"]],task=task)
    def goal(self,text,why=None,reason=""):self.up(on="goal",text=text,**({"why":why,"reason":reason} if why else {}))
    def read(self,*lines):self.up(on="read",n=[n for l in lines for n in l["n"]])
    def text(self,text):self.up(on="text",text=text)
    def step(self,tool,about="",id="a"):self.up(on="step",id=id,tool=tool,about=about)
    def done(self,text,why=None,stopped=False,open=(),size=0,**more):self.up(on="done",text=text,stopped=stopped,why=why,open=[*open],size=size,**more)
    async def says(self,text,*lines):
        """A whole turn that answers these lines, or the next one."""
        lines=lines or [await self.next()];self.begun(*lines);self.done(text);return lines[0]
    async def call(self,name,**args):
        """Something that only the robot can do. Its answer."""
        self.up(on="call",id=(i:=len(self.all)+1000),name=name,args=args)
        while (a:=await self.next("answer",seconds=30))["id"]!=i:pass
        return a["ok"] if "ok" in a else a["error"]
    async def reply(self,**args):return said["text"] if isinstance(said:=await self.call("reply",**args),dict) else said
    async def schedule(self,action="set",**args):return said["text"] if isinstance(said:=await self.call("schedule",action=action,**args),dict) else said
    def gone(self,why=""):self.over=True;self.rig.desks.pop(self.id,None);self.rig.send({"desk":self.id,"gone":why})


class Chat:
    """One person in one chat or topic, with a conversation of their own."""
    def __init__(self,rig,who,chat,thread=""):self.rig,self.who,self.chat,self.thread,self.scope,self.folder=rig,who,chat,thread,scope(who,chat,thread),rig.folder/"spaces"/scope(who,chat,thread)
    def say(self,text="",**more):return self.rig.feishu.say(self.who,self.chat,text,**more)
    def file(self,name,data,picture=False):return self.say(kind="image" if picture else "file",content={"image_key":self.rig.feishu.put("",data,True)} if picture else {"file_key":self.rig.feishu.put(name,data),"file_name":name})
    def write(self,name,data):
        """As the brain would, in the folder of the conversation."""
        file=self.folder/name;file.parent.mkdir(parents=True,exist_ok=True);file.write_bytes(data)
    async def desk(self,seconds=10):
        """The next desk that is opened for it."""
        d=await until(lambda:next((d for d in self.rig.desks.values() if d.scope==self.scope and not d.given),None),seconds,"a desk is opened");d.given=True;return d
    async def begin(self,text="你好",**more):
        """A message, its desk, and the line with it."""
        m=self.say(text,**more);d=await self.desk();return m,d,await d.next()
    async def typed(self,text,seconds=10):
        """What a command is answered with."""
        m=self.say(text);await until(lambda:self.rig.finished(m),seconds,"an answer to "+text);return self.rig.card(m)


class Rig:
    def __init__(self,**f):
        self.feishu=Feishu(**f);self.folder=Path(tempfile.mkdtemp());(self.folder/"knowledge").mkdir()
        self.desks,self.closed,self.held,self.asked,self.shares,self.jobs={},[],[],[],{},set()
        self.robot=self.reader=self.writer=None;self.source="codex";self.refuse={}  # The conversations whose desks cannot be opened, and why.
        self.settled=[]  # The numbers under which the robot has said that it has settled for another model.
        self.mind=lambda system,text,media,quick:'{"answer":[],"join":[],"remember":[]}'  # The model for questions that belong to no conversation.
        (self.folder/".env").write_text(f"FEISHU_APP_ID={self.feishu.app}\nFEISHU_APP_SECRET={self.feishu.secret}\nFEISHU_DOMAIN={self.feishu.url}\n")
        (self.folder/"SOUL.md").write_text("你是冷原子组的数字分身。\n\n资料目录\n- v3-12 [讲义] 双程 AOM 的对准\n","utf8")
        self.members={"users":[],"groups":[],"operators":[],"admins":["ou_anna"],"blocked":[],"tenant":"t"};self.allow()  # Everybody of the organisation.
        with socket.create_server(("127.0.0.1",0)) as s:self.port=s.getsockname()[1]
    # --- Its parts ---
    async def up(self,*times,program=True):
        self.times=times;self.worker=await asyncio.start_server(self.work,"127.0.0.1",0,limit=64<<20);await self.start()
        if program:await self.connect()
        return self
    def allow(self,**more):
        """What the window of LabTwin writes about the people."""
        self.members|=more;new=self.folder/"members.new";new.write_text(json.dumps(self.members))
        while True:
            with contextlib.suppress(PermissionError):return os.replace(new,self.folder/"members.json")  # Windows, while the robot reads it.
    async def start(self):
        before=len(self.log())
        with open(self.folder/"robot.log","ab") as log:
            self.robot=await asyncio.create_subprocess_exec(sys.executable,"-X","utf8","-W","ignore","-B",__file__,str(self.folder),self.feishu.url,str(self.port),str(self.worker.sockets[0].getsockname()[1]),*self.times,
                env={**os.environ,"LABTWIN_ZONE":"Asia/Shanghai","LABTWIN_OWNER_KEY":actor("ou_anna"),"HOSTNAME":"test"},stdin=subprocess.PIPE,stdout=log,stderr=log,**HIDDEN)
        try:await until(lambda:"Feishu: connected" in self.log()[before:] or self.robot.returncode is not None,30);assert self.robot.returncode is None
        except AssertionError:raise AssertionError("the robot does not run:\n"+self.log()) from None
    async def kill(self):self.robot.kill();await self.robot.wait()
    async def stop(self):
        """As Docker does it. The seconds that it takes."""
        t=time.monotonic();self.robot.stdin.write(b"\n");await self.robot.wait();return time.monotonic()-t
    async def down(self):
        if self.robot and self.robot.returncode is None:await self.kill()
        text=self.log();shutil.rmtree(self.folder,ignore_errors=True);return text
    def log(self):return file.read_text("utf8","replace") if (file:=self.folder/"robot.log").exists() else ""
    # --- Its people ---
    def person(self,name):return Chat(self,*self.feishu.person(name))
    def group(self,name,*people,**more):self.feishu.group("oc_"+name,name,*people,**more);return [Chat(self,who,"oc_"+name) for who in people]
    # --- The desktop program ---
    async def connect(self):
        self.reader,self.writer=await asyncio.open_connection("127.0.0.1",self.port,limit=8<<20)
        ready=json.loads(await self.reader.readline());same((ready["type"],ready["version"]),("ready",3))
        for i in [i for i in self.desks if i not in ready["desks"]]:self.desks.pop(i).over=True;self.closed.append(i)
        self.write({"type":"started","version":3,"source":self.source,"os":"windows"})
        for i in ready["desks"]:
            if i not in self.desks:self.write({"desk":i,"gone":"not here"})
        held,self.held=self.held,[]
        for l in held:self.write(l)
        self.later(self.listen());return ready
    def later(self,work):job=asyncio.create_task(work);self.jobs.add(job);job.add_done_callback(self.jobs.discard)
    def write(self,line):self.writer.write((json.dumps(line,ensure_ascii=False)+"\n").encode())
    def send(self,line):self.write(line) if self.writer else self.held.append(line)
    def cut(self):self.writer.transport.abort();self.writer=None
    async def listen(self):
        reader=self.reader
        with contextlib.suppress(OSError):
            while raw:=await reader.readline():
                l=json.loads(raw);do=l.get("do")
                if do=="open" and l["scope"] in self.refuse:self.send({"id":l["id"],"error":self.refuse[l["scope"]],"why":"other"})
                elif do=="open":self.desks[l["desk"]]=Desk(self,l);self.send({"id":l["id"],"ok":{}})
                elif do=="close" and (d:=self.desks.pop(l["desk"],None)):d.over=True;self.closed.append(l["desk"])
                elif do=="compile":self.send({"id":l["id"],"ok":{"pdf":base64.b64encode(self.compile(l["source"])).decode()}})
                elif do=="think":self.later(self.think(l))
                elif do=="settled":self.settled.append(l["n"]);self.send({"id":l["id"],"ok":{}})
                elif "line" in l and (d:=self.desks.get(l["desk"])):d.all.append(l["line"]);d.lines.put_nowait(l["line"])
        if reader is self.reader:self.writer=None
    def compile(self,source):
        """In the place of LaTeX: an empty page for every formula."""
        from PIL import Image
        pages,out=[Image.new("RGB",(200,60),"white")]*max(1,source.count("\\begin{page}")),io.BytesIO();pages[0].save(out,"PDF",save_all=True,append_images=pages[1:]);return out.getvalue()
    async def think(self,l):
        media=[(m["mime"],base64.b64decode(m["data"])) for m in l.get("media") or []];self.asked.append((l["system"],l["text"],media,l["quick"]))
        said=self.mind(l["system"],l["text"],media,l["quick"]);self.send({"id":l["id"],**(said if isinstance(said,dict) else {"ok":{"text":said}})})
    # --- worker.py: the same questions and answers, without what protects the folders ---
    async def work(self,reader,writer):
        task=json.loads(await reader.readline())
        try:said=self.folders(task)
        except (FileNotFoundError,KeyError):said={"error":"missing"}
        except FileExistsError:said={"error":"exists"}
        except ValueError:said={"error":"refused"}
        writer.write((json.dumps(said)+"\n").encode());await writer.drain();writer.close()
    def folders(self,task):
        if task.get("prepare"):return {"ok":True}
        if "token" in task:task["put"]=self.shares[task["token"]]
        path=PurePosixPath(task["file"]);path=path.relative_to("/workspace") if path.is_relative_to("/workspace") else path
        if path.is_absolute() or ".." in path.parts:raise ValueError
        file=(self.folder/"knowledge" if "knowledge" in task else self.folder/"people"/task["person"] if "person" in task else self.folder/"spaces"/task["scope"])/path
        if "put" in task:
            if file.exists()!=bool(task.get("more")):raise FileNotFoundError if task.get("more") else FileExistsError
            file.parent.mkdir(parents=True,exist_ok=True)
            with open(file,"ab") as f:f.write(base64.b64decode(task["put"]))
            return {"file":str(path)}
        data=base64.b64encode(file.read_bytes()).decode()
        if not task.get("share"):return {"data":data}
        token=os.urandom(16).hex();self.shares[token]=data;return {"token":token}
    # --- What is to be seen in Feishu ---
    def answers(self,mid,kind=""):return [m for m in [*self.feishu.messages.values()] if m.get("parent_id")==mid and m["sender"]["id"]==self.feishu.app and not m["deleted"] and kind in("",m["msg_type"])]
    def words(self,m):
        """What a card says, without the sign and the time of the line that tells how things stand, and without the one for how it
        has ended (light)."""
        d=json.loads(m["body"]["content"])
        if m["msg_type"]!="interactive":return d.get("text") or f"[{m['msg_type']}]"
        d["body"]["elements"]=[e for e in d["body"]["elements"] if e.get("element_id")!=cards.ENDED]
        return re.sub(r"(?m)^[🟢🟠🔴⚪] | · 更新于 \d\d:\d\d$","",cards.said(d))
    def light(self,mid,n=0):
        """How things stand in a card: the colour of that line and its words, the time left out."""
        found=self.answers(mid,"interactive")
        e=next((e for e in reversed(json.loads(found[n]["body"]["content"])["body"]["elements"]) if e.get("element_id") in (cards.OPENED,cards.ENDED)),None) if len(found)>n else None
        return (e["text"].get("text_color"),re.sub(r" · (更新于 )?\d\d:\d\d$","",e["text"]["content"])) if e else (None,"")
    def card(self,mid,n=0):return self.words(found[n]) if len(found:=self.answers(mid,"interactive"))>n else ""
    def finished(self,mid,n=0):return len(found:=self.answers(mid,"interactive"))>n and cards.finished(json.loads(found[n]["body"]["content"]))
    def open_all_along(self,mid,n=0):
        """Whether the card of a message has been one that is written on ever since it is there, and never a finished one on the way."""
        if len(found:=self.answers(mid,"interactive"))<=n:return False
        return not any(cards.finished(json.loads(c)) for c in (found[n].get("first") or found[n]["body"]["content"],*found[n].get("changes",())))
    def rows(self,sql,*args):
        """What the robot's file says."""
        try:
            with contextlib.closing(sqlite3.connect((self.folder/"labtwin-inbox.sqlite3").as_uri()+"?mode=ro",uri=True,timeout=5)) as db:return db.execute(sql,args).fetchall()
        except sqlite3.Error:return []  # It is being written.
    def runs(self,mid):
        """The messages by which something has come at its time below this one, and are not over."""
        return self.rows("select mid from messages where open=1 and mid like ? and event like '%\"due\": {%'",mid+"#%")
    def handed(self,mid):
        """Whether the card of a message has passed, in the robot's file, from its answer to what goes on after it. A break that
        comes before that finds the answer, and one that comes after it finds what goes on."""
        rows=dict(self.rows("select mid,card from messages where open=1 and (mid=? or mid like ?)",mid,mid+"#%"))
        return mid not in rows and any(rows.values())
    def marks(self,mid):return [k for m,k in [*self.feishu.reactions.values()] if m==mid]
    async def shows(self,mid,text,seconds=10):
        """The card of a message, while there is no answer yet."""
        try:await until(lambda:text in self.card(mid) and not self.finished(mid),seconds)
        except AssertionError:raise AssertionError(f"the card should show {text!r}, it says {self.card(mid)!r}") from None
    async def says(self,mid,text,seconds=10,n=0):
        """The answer to a message."""
        try:await until(lambda:text in self.card(mid,n) and self.finished(mid,n),seconds)
        except AssertionError:raise AssertionError(f"the answer should be {text!r}, the card says {self.card(mid,n)!r} ({'finished' if self.finished(mid,n) else 'open'})") from None


@contextlib.asynccontextmanager
async def robot(*times,**f):
    """A service of its own. What goes wrong in it unnoticed is printed."""
    r=await Rig(**f).up(*times)
    try:yield r
    finally:
        text=await r.down()
        if "Traceback" in text or NAMED:print(text,flush=True)


if __name__=="__main__":service(*sys.argv[1:])
