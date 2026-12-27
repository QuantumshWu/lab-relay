"""Random conversations with a robot that breaks down in the middle of them. Whatever is said at whatever moment, and whatever fails,
every message gets exactly one answer, in its own card. The model stays in one session per conversation, gets only what is new and
still has read everything.

python -B tests/live_talk.py [seed ...]   needs Docker and the released image. Each seed is one offline container without a real account.
Its first run ends at a random moment: with an odd seed the power is cut, with an even one the robot is stopped. The second one starts on the same folder, and loses its network and its PC for a while.
Real: the image, Hermes, the Feishu adapter and the policy files of this folder. Simulated: Feishu, and the PC with its model.
"""
import asyncio,io,json,os,random,re,shutil,subprocess,sys,threading,time,uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def host(seeds):
    root=Path(__file__).resolve().parents[1];base=root/"build/live-talk"
    def one(seed):
        d=base/("talk-"+seed)
        if d.exists():shutil.rmtree(d)
        shutil.copytree(root/"assets/runtime",d)
        for x in ("published","state","resources","access"):(d/x).mkdir()
        (d/".env").write_text("COMPOSE_PROJECT_NAME=labtwin-live-talk\n")
        (d/"state/.env").write_text("FEISHU_ALLOW_ALL_USERS=false\nGATEWAY_ALLOW_ALL_USERS=false\nFEISHU_APP_ID=cli_fixture\nFEISHU_APP_SECRET=qa_synthetic_only\nFEISHU_ALLOWED_USERS=ou_alice\n")
        (d/"state/config.yaml").write_text("model:\n  default: local\n")
        (d/"published/SOUL.md").write_text("<!-- LabTwin v1 -->\n# Fixture\n",encoding="utf8")
        (d/"access/members.json").write_text('{"users":[],"groups":[],"operators":[],"admins":["ou_alice"],"blocked":[]}')
        mount=json.dumps({"type":"bind","source":Path(__file__).resolve().as_posix(),"target":"/opt/qa.py","read_only":True})
        (d/"sealed.yaml").write_text("services:\n  hermes:\n    network_mode: none\n    environment: {LABRELAY_TEST_ONLY: sealed-fixture}\n    volumes: ["+mount+"]\n  work:\n    network_mode: none\n",encoding="utf8")
        files=["-p","labtwin-live-talk","-f",str(d/"compose.yaml"),"-f",str(d/"sealed.yaml")];text=""
        for part in ("1","2"):
            name="labtwin-live-talk-"+uuid.uuid4().hex[:8]
            run=subprocess.Popen(["docker","compose",*files,"run","--name",name,"--rm","--no-deps","-T","hermes",
                "/opt/hermes/.venv/bin/python","-B","/opt/qa.py",seed,part],stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            try:text=run.communicate(timeout=260)[0].decode("utf8","replace")
            except subprocess.TimeoutExpired:
                subprocess.run(["docker","rm","-f",name],capture_output=True);text=run.communicate()[0].decode("utf8","replace")
            (d/f"run{part}.txt").write_text(text,encoding="utf8")
            if part=="1" and run.returncode!=9:break
        ok="PASS: every message" in text
        print(text[text.index("PASS: every message"):].strip().splitlines()[0] if ok else f"seed {seed}, run {part}:\n"+text[-3500:],flush=True)
        return None if ok else seed,files
    with ThreadPoolExecutor(6) as pool:done=list(pool.map(one,seeds))
    subprocess.run(["docker","compose",*done[0][1],"down","-v"],capture_output=True)
    failed=[x for x,_ in done if x]
    if failed:raise SystemExit("Failed with seed "+", ".join(failed))


if os.getenv("LABRELAY_TEST_ONLY")!="sealed-fixture":
    host(sys.argv[1:] or ["7","11","23"]);raise SystemExit
from types import SimpleNamespace as N
sys.path.insert(0,'/opt/hermes');sys.path.insert(0,'/opt/lab/policy')
import guard;guard.check_runtime();guard.record_bundled_platform()
import provider as p
sys.path.append("/opt/hermes/plugins/lab_shell")
assert {x.name for x in Path("/sys/class/net").iterdir()}=={"lo"}
from lark_oapi import JSON
from lark_oapi.api.im.v1 import P2ImMessageReceiveV1
SEED,PART=sys.argv[1],int(sys.argv[2]);CHANCE=random.Random(SEED+"/net/"+str(PART))
T0=[time.monotonic()]
def now():return round(time.monotonic()-T0[0],1)
asked=[];jobs=[];STOP={};BRAIN=[None]
class Computer:
    """The PC with the model. While it is gone, nobody listens on the port."""
    def on(self):
        self.bridge=p.bridge=p.Bridge(4)
        self.server=p.Server(("127.0.0.1",18761),p.Handler);self.server.block_on_close=False
        threading.Thread(target=self.server.serve_forever,daemon=True).start()
        threading.Thread(target=self.listen,args=(self.bridge,),daemon=True).start()
    def listen(self,bridge):
        while True:
            frame=bridge.outgoing.get()
            if frame["type"]=="cancel":STOP[frame["request_id"]]=now();continue
            if frame["type"]=="rounds":continue
            threading.Thread(target=work,args=(frame,bridge),daemon=True).start()
    def off(self):
        SESSIONS.clear();self.bridge.close();self.server.shutdown();self.server.server_close()
PC=Computer()
MADE={"x.png"}
WORD=re.compile(r"m\d+-\d+")
def first(a,b):
    """Where two texts begin to differ."""
    n=next((k for k,(x,y) in enumerate(zip(a,b)) if x!=y),min(len(a),len(b)))
    return f"at {n}: {a[max(0,n-160):n+200]!r} -> {b[max(0,n-20):n+200]!r}"


def word(text):
    """What a message is about: its own words, or else its last file. The files before that one came with other messages."""
    said=WORD.findall(text.split("<attachments")[0])
    return said[0] if said else (WORD.findall(text) or [text])[-1]
ADDED=re.compile(r'<added n="(\d+)">\n(.*?)\n</added>',re.S)
def question(req):
    """The words of the question under way and what was added to it, by number."""
    added={}
    for text in reversed([m["content"] for m in req["messages"] if m["role"]=="user"]):
        added.update((int(n),w) for n,w in ADDED.findall(text))
        own=p._ADDED.sub("",text).strip()
        if own or "<added" not in text:return own,dict(sorted(added.items()))
    return "",added
def results(req):
    """The tool results of the question under way."""
    out=[]
    for m in reversed(req["messages"]):
        if m["role"]=="user" and p._ADDED.sub("",m["content"]).strip():break
        if m["role"]=="tool":out.append(m["content"])
    return out[::-1]
SESSIONS={};NEW=[];GONE=[];WRONG=[];HELD={};CHANGED=[]
def session(req):
    """The PC keeps a session open and adds what comes. Now and then one is gone, as after a restart."""
    sid=req.get("session")
    if req.get("continues"):
        have=SESSIONS.pop(sid,None)
        if have is None or len(asked)%9==4:GONE.append(sid);return False
        req["messages"]=have+req["messages"]
    elif sid:NEW.append(sid)
    return True
def work(req,bridge):
    key=req["request_id"]
    F.put(k="read",words=sorted({w for m in req.get("messages") or [] for w in WORD.findall(str(m.get("content")))}))
    if req["type"]=="job":
        cmd=req["command"];took=re.search(r"sleep ([\d.]+)",cmd);begun=now()
        until=time.monotonic()+(float(took[1]) if took else .5)
        while time.monotonic()<until:
            if key in STOP:return bridge.accept({"request_id":key,"error":"已按要求结束，没有做完。"})
            time.sleep(.05)
        names=re.findall(r"[\w/-]+\.(?:png|csv|h5)",cmd);MADE.update(n.rpartition("/")[2] for n in names)
        jobs.append((begun,now(),cmd[-40:]))
        return bridge.accept({"request_id":key,"status":0,"output":"已保存 "+" ".join(names),"timed_out":False,"artifacts":["/workspace/"+n for n in names]})
    row={"at":now(),"req":req,"side":bool(req.get("coder")),"id":key,"chat":""};asked.append(row)
    if not session(req):return bridge.accept({"request_id":key,"action":"error","code":"gone","message":""})
    step=BRAIN[0](req);seconds=step.pop("seconds",1);think=step.pop("think",.6)
    row["does"]=step["action"];row["step"]=step
    def cut():
        if key in STOP:
            row["cut"]=now();bridge.accept({"request_id":key,"action":"error","code":"stopped","message":"本轮生成已停止。"});return True
    for _ in range(int(think/.1)):
        if cut():return
        time.sleep(.1)
    n=max(1,int(seconds/.25))
    for i in range(1,n+1):
        if cut():return
        if req.get("live") and step["action"]!="error":
            part=step["value"][:max(1,len(step["value"])*i//n)]
            news={"action":step["action"],"to":step.get("to",0),"lines":part.count("\n")+1}
            if step.get("say"):news["say"]=step["say"]
            if step["action"]=="answer":news.update(files=step.get("files",[]),text=part)
            bridge.accept({"request_id":key,"event":"preview",**news})
        time.sleep(.25)
    row["done"]=now()
    if step["action"]=="error":return bridge.accept({"request_id":key,"action":"error","code":"quota","message":step["value"]})
    if req.get("session"):SESSIONS[req["session"]]=req["messages"]+[{"role":"assistant","content":step["value"]}]
    bridge.accept({"request_id":key,"say":"","files":[],"to":0,**step})
real=p.ask
def ask(rows,flags,knowledge="",live=None):
    """Whatever way a session came about, it has read exactly what Hermes holds."""
    reply,talk=real(rows,flags,knowledge,live);old=HELD.get(live.place) if live else None
    if old and NEW.count(talk.id)>1+GONE.count(talk.id)+len(CHANGED):  # It was sent as a whole although the PC still had it.
        n=next((i for i,(a,b) in enumerate(zip(p.prints(old,""),p.prints(rows,""))) if a!=b),len(old))
        CHANGED.append((n,len(old),len(rows),old[n:n+1],rows[n:n+2]))
    if live and reply.get("action")!="error":HELD[live.place]=rows
    if live is not None and reply.get("action")!="error":
        def read(rows):return [r["role"] if r["role"]=="assistant" else (r["role"],r["content"]) for r in rows]
        if read(SESSIONS[talk.id][:-1])!=read(rows):WRONG.append((read(SESSIONS[talk.id][:-1])[-3:],read(rows)[-3:]))
    return reply,talk
p.ask=ask
sent=p.exchange;STEPS={}
def exchange(payload):
    """What became of every step of a conversation, in order."""
    live=getattr(p.ACTIVE,"current",None);end="lost"
    try:
        reply=sent(payload)
        if reply.get("action")!="error":end="read"
        return reply
    finally:
        if live and payload.get("session"):STEPS.setdefault(live.place,[]).append((now(),"goes on" if payload.get("continues") else "whole",end))
p.exchange=exchange
from gateway.config import load_gateway_config
from gateway.platform_registry import platform_registry
from gateway.run import GatewayRunner
cfg=load_gateway_config(strict=True)
plat=next(c for k,c in cfg.platforms.items() if k.value=='feishu')
adapter=platform_registry.get('feishu').adapter_factory(plat);adapter._bot_open_id='ou_qa_bot'
module=sys.modules[type(adapter).__module__];assert module._load_lark_oapi()
f=next(m for n,m in list(sys.modules.items()) if n.endswith(".lab_shell.feishu_actions"));f.install_adapter(type(adapter));f.bootstrap()
pkg=sys.modules[f.__name__.rpartition(".")[0]]
import logging
logging.basicConfig(level=logging.WARNING,format="   %(relativeCreated)d %(name)s %(message)s")
logging.getLogger(pkg.__name__).setLevel(logging.INFO)
load=lambda name:__import__("importlib").import_module(pkg.__name__+"."+name)
load("feishu_link").install_feedback();load("inbox").install_recovery()
deliv=sys.modules[pkg.__name__+".delivery"]
WS=Path("/opt/data/ws")
def work_file(name,data=None,*,ctx=None,task=None,share=False,token=None,more=False):
    q=WS/f.workspace_id(ctx or f.identity())/name.removeprefix("/workspace/");q.parent.mkdir(parents=True,exist_ok=True)
    if data is None:
        if q.name in MADE:return png()
        if not q.is_file():raise f.Problem("工作文件不可用。请检查路径、大小或同名文件。")
        return q.read_bytes()
    with q.open("ab" if more else "wb") as h:h.write(data)
    return {}
f.work_file=work_file
from PIL import Image
def png():
    b=io.BytesIO();Image.new("RGB",(900,700),"white").save(b,"PNG");return b.getvalue()
class Sock:
    # The work container is not part of this test. It only hands out a user number.
    def __enter__(self):return self
    def __exit__(self,*a):return False
    def settimeout(self,*a):pass
    connect=sendall=settimeout
    def makefile(self,*a):return io.BytesIO(b'{"uid":20001}\n')
pkg.socket=N(socket=lambda *a:Sock(),AF_UNIX=0,SOCK_STREAM=0)
def text_of(payload):
    v=json.loads(payload) if isinstance(payload,str) else payload
    rows=(v.get("body") or {}).get("elements") if isinstance(v,dict) else None
    if rows is None:return json.dumps(v,ensure_ascii=False)
    return re.sub(r"&#(\d+);",lambda m:chr(int(m[1]))," ".join("[图]" if e["tag"]=="img" else str(e.get("content") or (e.get("text") or {}).get("content") or "") for e in rows))
class Feishu:
    """What Feishu holds. It outlives the robot, and knows nothing of its troubles."""
    def __init__(self,path):
        self.path,self.lock=Path(path),threading.RLock()
        self.said={};self.cards={};self.names={};self.marks={};self.read=set();self.up=True;self.twice=0
        if self.path.exists():
            for line in self.path.read_text("utf8").splitlines():
                try:self.take(json.loads(line))
                except ValueError:pass  # Cut off in the middle.
        self.file=self.path.open("a",encoding="utf8")
    def put(self,**e):
        with self.lock:self.take(e);self.file.write(json.dumps(e,ensure_ascii=False)+"\n");self.file.flush()
    def take(self,e):
        if e["k"]=="said":self.said[e["mid"]]=e
        elif e["k"]=="card":self.cards[e["mid"]]={**e,"log":[(e["t"],e["text"])]};self.names[e["uuid"]]=e["mid"]
        elif e["k"]=="patch":self.cards[e["mid"]]["log"].append((e["t"],e["text"]))
        elif e["k"]=="mark":self.marks[e["mid"]]=e["on"]
        elif e["k"]=="read":self.read.update(e["words"])
    def net(self,least=.02,most=.3):
        time.sleep(CHANCE.uniform(least,most))
        if not self.up:raise ConnectionError("no network")
    def ok(self,content=b"{}",**data):
        if CHANCE.random()<.04:raise ConnectionError("The answer of Feishu got lost")
        return N(success=lambda:True,code=0,msg="",data=N(**data),raw=N(status_code=200,content=content))
    def create(self,req):
        self.net();body=req.request_body
        with self.lock:
            mid=self.names.get(body.uuid) if body.uuid else None
            if mid:self.twice+=1
            else:
                mid="om_out"+uuid.uuid4().hex[:8]
                self.put(k="card",mid=mid,to=(req.paths or {}).get("message_id",""),kind=body.msg_type,uuid=body.uuid or mid,text=text_of(body.content),t=now())
        return self.ok(message_id=mid)
    def patch(self,req):
        self.net();self.put(k="patch",mid=req.paths["message_id"],text=text_of(req.request_body.content),t=now())
        return self.ok(message_id=req.paths["message_id"])
    def upload(self,kind):
        def create(req):
            self.net(.3,1.5);key=kind+"_"+uuid.uuid4().hex[:5]
            return self.ok(image_key=key,file_key=key)
        return create
    def resource(self,req):
        self.net();r=self.ok();r.file=io.BytesIO(b"1,2\n");r.file_name=req.paths["file_key"]
        return r
    def request(self,req):
        """The history of a chat, newest first."""
        self.net();q=dict(req.queries or []);one=req.uri.rpartition("/messages")[2].strip("/")
        if one.endswith("/reactions"):
            return self.ok(json.dumps({"code":0,"data":{"items":[{"reaction_id":x,"operator":{"operator_id":adapter._app_id,"operator_type":"app"}} for x in self.marks.get(one[:-10],[])]}}).encode())
        rows=[self.said[one]] if one else sorted((x for x in self.said.values() if x["chat"]==q["container_id"] and x["at"]>=int(q.get("start_time") or 0)*1000),key=lambda x:-x["at"])[:50]
        items=[{"message_id":x["mid"],"create_time":str(x["at"]),"msg_type":x["kind"],"chat_id":x["chat"],"body":{"content":content(x)},
                "sender":{"id":"ou_alice","id_type":"open_id","sender_type":"user","tenant_key":"t"}} for x in rows]
        return self.ok(json.dumps({"code":0,"data":{"items":items,"has_more":False}}).encode())
def content(x):
    return json.dumps({"text":x["text"]} if x["kind"]=="text" else {"file_key":x["text"]+".csv","file_name":x["text"]+".csv"},ensure_ascii=False)
F=Feishu("/opt/data/feishu.jsonl")
person=N(open_id="ou_alice",union_id="on_alice",name="Tester",user_id=None)
adapter._client=N(request=F.request,contact=N(v3=N(user=N(get=lambda r:F.net() or F.ok(user=person)))),
    im=N(v1=N(image=N(create=F.upload("img")),file=N(create=F.upload("file")),message=N(create=F.create,reply=F.create,patch=F.patch),
              message_resource=N(get=F.resource),chat=N(get=lambda r:F.net() or F.ok(name="Fixture",chat_mode="p2p",chat_type="private")))))
async def react(mid,emoji):
    await asyncio.sleep(.1)
    if not F.up:return None
    one="r_"+uuid.uuid4().hex[:8]
    if emoji=="Typing":F.put(k="mark",mid=mid,on=[*F.marks.get(mid,[]),one])
    return one if random.random()>.05 else None  # The answer got lost.
async def unreact(mid,reaction):
    await asyncio.sleep(.1)
    if not F.up or reaction not in F.marks.get(mid,[]):return False
    F.put(k="mark",mid=mid,on=[x for x in F.marks[mid] if x!=reaction])
    return random.random()>.05
adapter._add_reaction=react;adapter._remove_reaction=unreact
runner=GatewayRunner(cfg)
for x in cfg.platforms:
    if x.value=="feishu":runner.adapters[x]=adapter
adapter.set_message_handler(runner._handle_message)
adapter.gateway_runner=runner
inbox=sys.modules[pkg.__name__+".inbox"];TASKS=set()
def arrive(x):
    """Feishu pushes a message. Now and then it does so twice."""
    data=JSON.unmarshal(json.dumps({"schema":"2.0","header":{"event_type":"im.message.receive_v1","create_time":str(x["at"])},"event":{
        "sender":{"sender_type":"user","tenant_key":"t","sender_id":{"open_id":"ou_alice","union_id":"on_alice"}},
        "message":{"message_id":x["mid"],"create_time":str(x["at"]),"chat_id":x["chat"],"chat_type":"p2p","message_type":x["kind"],"content":content(x)}}}),P2ImMessageReceiveV1)
    async def push(wait):
        await asyncio.sleep(wait);await adapter._handle_message_event_data(data)
    for wait in (0,) if CHANCE.random()>.1 else (0,CHANCE.choice([0,2])):
        task=asyncio.create_task(push(wait));TASKS.add(task);task.add_done_callback(TASKS.discard)
def say(chat,text,kind="text",pushed=True):
    F.put(k="said",mid="om_"+uuid.uuid4().hex,chat=chat,text=text,kind=kind,at=int(time.time()*1000))
    if pushed and F.up:arrive(next(reversed(F.said.values())))
def link():
    adapter._ws_client=object();adapter._ws_link_up(adapter._ws_client)
async def quiet(limit):
    t=time.monotonic();calm=0
    while time.monotonic()-t<limit and calm<8:
        await asyncio.sleep(.25)
        calm=0 if adapter._active_sessions or deliv.TURNS or PC.bridge.pending or TASKS or inbox.BOX.open or any(F.marks.values()) else calm+1
    if calm<8:print("   STILL BUSY",{k[1][-4:]:(t.began,t.finishing,t.first.stage) for k,t in deliv.TURNS.items()},len(PC.bridge.pending),
        "open:",[(word(r.event),r.card[-4:],r.tries,bool(r.answer)) for r in inbox.BOX.open.values()][:8],"marks:",sum(map(bool,F.marks.values())),"tasks:",len(TASKS))
def told(req):
    """What the results of this question say: which messages are answered, and what still runs."""
    done=set();runs=None
    for text in results(req):
        try:r=json.loads(text)
        except ValueError:continue
        if "answered" in r:done.add(r["answered"])
        runs=r.get("running") if isinstance(r.get("running"),str) else r.get("held")
    return done,runs
async def talks():
    """Ten conversations at once, messages at any moment, and a model that works on them in any order, leaves work running
    and sometimes gives a wrong number."""
    rnd=random.Random(SEED+"/talk/"+str(PART))
    def brain(req):
        own,added=question(req);done,runs=told(req)
        own=word(own);added={n:word(w) for n,w in added.items()}
        todo={n:w for n,w in {0:own,**added}.items() if n not in done} or {0:own}
        n=rnd.choice(list(todo));quick=dict(seconds=.3,think=.2)
        if runs and rnd.random()<.6:return dict(action="feishu",to=n,value=json.dumps({"op":rnd.choice(["wait","wait","wait","drop"]),"task":runs}),**quick)
        if len(results(req))<6 and rnd.random()<.5:
            return dict(action="shell",to=n,value="print(1)\n"*5+f"sleep {rnd.choice([.3,1,3])}; savefig('x.png')",say=rnd.choice(["",f"答 {todo[n]} 我先算一下。"]),seconds=rnd.choice([.3,1]),think=rnd.choice([.1,1]))
        wrong=rnd.random()<.1
        return dict(action="answer",to=99999 if wrong else n,value="答 "+("?" if wrong else todo[n]),
                    files=rnd.choice([[],["x.png"],["x.png","no/such.csv"]]),seconds=rnd.choice([.3,1,2]),think=rnd.choice([.1,.8]))
    BRAIN[0]=brain;T0[0]=time.monotonic()
    # What a person prefers travels with every question. It must not make an old question look new.
    load("learning").personal(pkg.caller({"user_id":"ou_alice"})[0],"set","plot","坐标轴写单位")
    def chat(k):return f"oc_p2p{k:02d}{SEED}"
    def next_one(k,pushed=True):
        i=sum(x["chat"]==chat(k) for x in F.said.values())
        if i<6:say(chat(k),f"m{k}-{i}","file" if rnd.random()<.2 else "text",pushed)
        return i<5
    async def talk(k):
        while True:
            await asyncio.sleep(rnd.choice([.05,.3,.8,1.5,3]))
            if not next_one(k):return
    async def trouble():
        """The network and the PC are away for a while."""
        await asyncio.sleep(rnd.uniform(1,6));F.up=False;print("   network down at",now())
        await asyncio.sleep(rnd.uniform(1,7));F.up=True;link();print("   network back at",now())
        await asyncio.sleep(rnd.uniform(0,4));print("   PC gone at",now());await asyncio.to_thread(PC.off)
        await asyncio.sleep(rnd.uniform(1,6));PC.on();print("   PC back at",now())
    if PART==1:
        cut=rnd.uniform(1.5,11);link()
        def power():
            print("   power cut at",now(),flush=True);os._exit(9)
        async def halt():
            """The cards tell that the robot is down, as far as there is time. Nothing else is said."""
            await asyncio.sleep(cut);print("   stopped at",now());await runner.stop()
            for row in inbox.BOX.open.values():
                said=(F.cards.get(row.card) or {"log":[(0,"")]})["log"][-1][1]
                if row.card and not row.answer and "停机了" not in said:print("   not told:",word(row.event),row.card in F.cards,said[-70:])
            for c in F.cards.values():
                if "Hermes" in c["log"][-1][1]:print("   HERMES SAID:",c["log"][-1][1][:90])
            print("   down at",now(),flush=True);os._exit(9)
        if int(SEED)%2:threading.Timer(cut,power).start()
        else:stopping=asyncio.create_task(halt())
        await asyncio.gather(*(talk(k) for k in range(10)));await quiet(60)
        raise SystemExit("The power cut never came")
    left=len(inbox.box(adapter).open)
    for k in range(10):
        for _ in range(rnd.choice([0,0,1,2])):next_one(k,False)  # While the robot was away.
    link()
    await asyncio.gather(trouble(),*(talk(k) for k in range(10)))
    await quiet(110)
    faults=[f"the session read {a} instead of {b}" for a,b in WRONG[:3]]
    for x in F.said.values():
        # The result of work that nobody waited for is a message of its own.
        mine=[c for c in F.cards.values() if c["to"]==x["mid"] and c["kind"] in ("interactive","post","text") and not re.search("任务 [0-9a-f]{12} ·",c["log"][-1][1])]
        last=[c["log"][-1][1] for c in mine]
        if x["kind"]=="file" and not mine:  # It went along with the next one.
            if x["text"] not in F.read:faults.append(f"{x['text']}: the model never saw this file")
        elif len(mine)!=1 or not re.search("答 ("+x["text"]+r"|\?)(?!\S)",last[0]):faults.append(f"{x['text']}: {last}")
        other=[s for c in mine for _,s in c["log"] for w in re.findall(r"答 (m\d+-\d+)",s) if w!=x["text"]]
        if other:faults.append(f"{x['text']} shows {other[0][:60]}")
    if inbox.BOX.open:faults.append(f"{len(inbox.BOX.open)} messages are still in the inbox")
    if any(F.marks.values()):faults.append(f"{sum(map(bool,F.marks.values()))} messages still look as if the robot were at them")
    jobs_left=[v.kind for v in f.JOBS.values() if not v.done.is_set()]
    # One session per conversation, and another one only where the PC had lost it.
    faults[:0]=[f"changed row {n} of {a}/{b}: {first(str(x),str(y))}" for n,a,b,x,y in CHANGED[:3]]
    for place,steps_ in STEPS.items():  # The whole conversation is sent again only after its session was lost.
        faults[:0]=[f"{place[:8]} was sent as a whole at {b[0]} after {a}" for a,b in zip(steps_,steps_[1:]) if b[1]=="whole" and a[2]!="lost"]
    if faults or jobs_left or deliv.TURNS:
        print(len(faults),"faults, jobs left:",jobs_left,"turns left:",len(deliv.TURNS))
        for x in faults[:12]:
            print("   ",x)
            for r in asked:
                req,step=r["req"],r.get("step") or {}
                if re.match(r"(m\d+-\d+)",x) and "live" in req and str(step.get("value","")).startswith("答 ") and WORD.search(x)[0] in str(req["messages"][-3:]):
                    print("        asked at",r["at"],"answer to",step.get("to"),step["value"],"|",json.dumps([m for m in req["messages"] if m["role"]=="user"][-2:],ensure_ascii=False)[-700:])
        raise SystemExit(1)
    steps=[r for r in asked if r["req"].get("session")]
    print(f"PASS: every message got one answer in its own card: {len(F.said)} messages in 10 conversations, {left} of them without an answer at the power cut, "
          f"{len(steps)} model steps after it, {len(NEW)} with the whole conversation, {F.twice} repeated requests, seed {SEED}")
async def shared(runner):
    # The gateway of a real robot keeps waiting messages in this queue.
    from gateway import run_runtime,runtime_ownership
    type(runtime_ownership.process_ownership).owns=lambda self,home:True
    await run_runtime.initialize_gateway_runtime(runner);runner.session_runtime_descriptor["state"]="ready"
async def main():
    PC.on()
    await shared(runner)
    if PART==1:
        BRAIN[0]=lambda req:dict(action="answer",value="答 "+word(question(req)[0]),think=.1,seconds=.3)
        link();say("oc_p2pfirst","m99-0");await quiet(40)  # Loads the libraries.
    await talks()
code=1
try:asyncio.run(main());code=0
except SystemExit as e:print(e)
except BaseException:__import__("traceback").print_exc()
sys.stdout.flush();os._exit(code)
