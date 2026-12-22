"""Random conversations with a running robot. Whatever is said at whatever moment, every message gets exactly one answer.

python -B tests/live_talk.py [seed ...]   needs Docker and the released image. Each seed is one offline container without a real account.
Real: the image, Hermes, the Feishu adapter and the policy files of this folder. Simulated: Feishu, and the PC with its model.
"""
import asyncio,io,json,os,re,shutil,subprocess,sys,threading,time,uuid
from pathlib import Path


def host(seeds):
    root=Path(__file__).resolve().parents[1];base=root/"build/live-talk";runs=[]
    for seed in seeds:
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
        name="labtwin-live-talk-"+uuid.uuid4().hex[:8]
        files=["-p","labtwin-live-talk","-f",str(d/"compose.yaml"),"-f",str(d/"sealed.yaml")]
        runs.append((seed,name,files,subprocess.Popen(["docker","compose",*files,"run","--name",name,"--rm","--no-deps","-T","hermes",
            "/opt/hermes/.venv/bin/python","-B","/opt/qa.py",seed],stdout=subprocess.PIPE,stderr=subprocess.STDOUT)))
    failed=[]
    for seed,name,files,run in runs:
        try:out=run.communicate(timeout=240)[0].decode("utf8","replace")
        except subprocess.TimeoutExpired:
            subprocess.run(["docker","rm","-f",name],capture_output=True);out=run.communicate()[0].decode("utf8","replace")
        if "PASS: every message" not in out:failed.append(seed);print(out[-3000:])
        else:print(out[out.index("PASS: every message"):].strip().splitlines()[0])
    subprocess.run(["docker","compose",*runs[0][2],"down","-v"],capture_output=True)
    if failed:raise SystemExit("Failed with seed "+", ".join(failed))


if os.getenv("LABRELAY_TEST_ONLY")!="sealed-fixture":
    host(sys.argv[1:] or ["7","11","23"]);raise SystemExit
from types import SimpleNamespace as N
sys.path.insert(0,'/opt/hermes');sys.path.insert(0,'/opt/lab/policy')
import guard;guard.check_runtime();guard.record_bundled_platform()
import provider as p
sys.path.append("/opt/hermes/plugins/lab_shell")
assert {x.name for x in Path("/sys/class/net").iterdir()}=={"lo"}
T0=[time.monotonic()]
def now():return round(time.monotonic()-T0[0],1)
bridge=p.Bridge(4);p.bridge=bridge
asked=[];jobs=[];STOP={};BRAIN=[None]
def pc():
    while True:
        frame=bridge.outgoing.get()
        if frame["type"]=="cancel":STOP[frame["request_id"]]=now();continue
        threading.Thread(target=work,args=(frame,),daemon=True).start()
MADE=set()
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
def work(req):
    key=req["request_id"]
    if req["type"]=="job":
        cmd=req["command"];took=re.search(r"sleep ([\d.]+)",cmd);begun=now()
        time.sleep(float(took[1]) if took else .5);names=re.findall(r"[\w/-]+\.(?:png|csv|h5)",cmd);MADE.update(n.rpartition("/")[2] for n in names)
        jobs.append((begun,now(),cmd[-40:]))
        return bridge.accept({"request_id":key,"status":0,"output":"已保存 "+" ".join(names),"timed_out":False,"artifacts":["/workspace/"+n for n in names]})
    row={"at":now(),"req":req,"side":bool(req.get("coder")),"id":key,"chat":""};asked.append(row)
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
            news={"action":step["action"],"lines":part.count("\n")+1}
            if step.get("say"):news["say"]=step["say"]
            if step["action"]=="answer":news.update(files=step.get("files",[]),text=part)
            bridge.accept({"request_id":key,"event":"preview",**news})
        time.sleep(.25)
    row["done"]=now()
    if step["action"]=="error":return bridge.accept({"request_id":key,"action":"error","code":"quota","message":step["value"]})
    bridge.accept({"request_id":key,"say":"","files":[],"covers":[],**step})
threading.Thread(target=pc,daemon=True).start()
server=p.Server(("127.0.0.1",18761),p.Handler);threading.Thread(target=server.serve_forever,daemon=True).start()
from gateway.config import load_gateway_config
from gateway.platform_registry import platform_registry
from gateway.run import GatewayRunner
cfg=load_gateway_config(strict=True)
plat=next(c for k,c in cfg.platforms.items() if k.value=='feishu')
adapter=platform_registry.get('feishu').adapter_factory(plat);adapter._bot_open_id='ou_qa_bot'
module=sys.modules[type(adapter).__module__];assert module._load_lark_oapi()
f=next(m for n,m in list(sys.modules.items()) if n.endswith(".lab_shell.feishu_actions"));f.install_adapter(type(adapter));f.bootstrap()
pkg=sys.modules[f.__name__.rpartition(".")[0]]
__import__("importlib").import_module(pkg.__name__+".feishu_link").install_feedback()
deliv=sys.modules[pkg.__name__+".delivery"]
WS=Path("/tmp/ws")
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
cards={};order=[];marks=[]
def text_of(payload):
    v=json.loads(payload) if isinstance(payload,str) else payload
    if isinstance(v,dict) and "elements" in v:
        return " ".join("[图]" if e["tag"]=="img" else str(e.get("content") or (e.get("text") or {}).get("content") or "") for e in v["elements"])
    return json.dumps(v,ensure_ascii=False)
def note(mid,kind,to,text):
    if mid not in cards:cards[mid]={"kind":kind,"to":to,"log":[]};order.append(mid)
    cards[mid]["log"].append((now(),text))
async def transport(**kw):
    mid="om_out"+uuid.uuid4().hex[:6];await asyncio.sleep(.1)
    note(mid,kw["msg_type"],kw.get("reply_to"),text_of(kw["payload"]));return N(success=lambda:True,data=N(message_id=mid),code=0,msg="")
def slowly(kind):
    def create(req):
        t=now();time.sleep(1.5);marks.append((t,now(),"upload "+kind));k=kind+"_"+uuid.uuid4().hex[:5]
        return N(success=lambda:True,data=N(image_key=k,file_key=k),code=0,msg="")
    return create
def patch(req):
    note(req.paths["message_id"],"?","",text_of(req.request_body.content));return N(success=lambda:True,data=N(message_id=req.paths["message_id"]),code=0,msg="")
adapter._client=N(im=N(v1=N(image=N(create=slowly("img")),file=N(create=slowly("file")),message=N(patch=patch))))
adapter._feishu_send_with_retry=transport
async def info(*a,**k):return {'name':'Fixture'}
async def profile(*a,**k):return {'user_name':'Tester','user_id':'ou_alice','user_id_alt':None}
adapter.get_chat_info=info;adapter._resolve_sender_profile=profile
said={}
async def react(*a,**k):return "r"
async def unreact(*a,**k):return True
adapter._add_reaction=react;adapter._remove_reaction=unreact
runner=GatewayRunner(cfg)
for x in cfg.platforms:
    if x.value=="feishu":runner.adapters[x]=adapter
adapter.set_message_handler(runner._handle_message)
async def say(chat,text):
    mid='om_'+uuid.uuid4().hex;said[mid]=text
    msg=N(chat_type='p2p',chat_id=chat,message_id=mid,message_type="text",content=json.dumps({"text":text}),mentions=[],parent_id=None)
    await adapter._handle_message_event_data(N(event=N(sender=N(sender_type='user',sender_id=N(open_id='ou_alice'),tenant_key=''),message=msg)))
async def quiet(limit=26):
    t=time.monotonic();calm=0
    while time.monotonic()-t<limit and calm<6:
        await asyncio.sleep(.25);busy=adapter._active_sessions or deliv.TURNS or bridge.pending
        calm=0 if busy else calm+1
    if calm<6:print("   STILL BUSY",{k[1][-4:]:(t.began,t.finishing,t.stage) for k,t in deliv.TURNS.items()},len(bridge.pending))
def goes_on(req):
    """What any model does when a tool says that its work still runs."""
    done=results(req)
    found=re.search(r'"(running|held)": ?"([0-9a-f]{12})"',done[-1]) if done else None
    if found:return dict(action="feishu",value=json.dumps({"op":"wait","task":found[2]}),say="好的，"+(list(question(req)[1].values()) or ["继续"])[-1]+"，我记下了。")
async def talks(seed):
    """Ten conversations at once, messages at any moment, a model that forgets some numbers. Every message needs an answer."""
    import random
    rnd=random.Random(seed)
    def brain(req):
        own,added=question(req)
        if step:=goes_on(req):step["seconds"]=.3;return step
        if not results(req) and rnd.random()<.6:
            return dict(action="shell",value="print(1)\n"*5+f"sleep {rnd.choice([.3,2,5])}; savefig('x.png')",say=rnd.choice(["","我先算一下。"]),seconds=rnd.choice([.3,1.5,3]),think=rnd.choice([.2,2]))
        forgets={n for n in added if rnd.random()<.2}
        return dict(action="answer",value="答 "+" ".join([own,*(w for n,w in added.items() if n not in forgets)]),covers=[n for n in added if n not in forgets],
                    files=rnd.choice([[],["x.png"],["x.png","no/such.csv"]]),seconds=rnd.choice([.3,2,4]),think=rnd.choice([.2,1.5]))
    asked.clear();cards.clear();order.clear();jobs.clear();BRAIN[0]=brain;T0[0]=time.monotonic()
    names={}
    async def talk(k):
        chat=f"oc_p2p{k:02d}"+uuid.uuid4().hex[:6];names[chat]=[f"m{k}-{i}" for i in range(6)]
        for word in names[chat]:
            await asyncio.sleep(rnd.choice([.05,.4,1,2.5,5]));await say(chat,word)
    await asyncio.gather(*(talk(k) for k in range(10)))
    await quiet(75)
    finals=[c["log"][-1][1] for c in cards.values()]
    answered=" ".join(x for x in finals if "答 " in x)
    every=[w for ws in names.values() for w in ws]
    lost=[w for w in every if not re.search(re.escape(w)+r"(?!\d)",answered)]
    again=[w for w in every if len(re.findall(re.escape(w)+r"(?!\d)",answered))>1]
    busy=[x for x in finals if re.search("正在|已收到|…$",x)]
    kinds=[r["does"] for r in asked]
    jobs_left=[v.kind for v in f.JOBS.values() if not v.done.is_set()]
    if lost or again or busy or jobs_left or deliv.TURNS:
        print("no answer:",lost,"twice:",again,"cards that look busy:",busy,"jobs left:",jobs_left,"turns left:",len(deliv.TURNS))
        for mid in order:print("   ",said.get(cards[mid]["to"]),[x[:70] for _,x in cards[mid]["log"][-3:]])
        raise SystemExit(1)
    print(f"PASS: every message got one answer: {len(every)} messages in 10 conversations, {len(asked)} model steps, {sum('cut' in r for r in asked)} of them started again, {len(jobs)} commands, seed {seed}")
async def shared(runner):
    # The gateway of a real robot keeps waiting messages in this queue.
    from gateway import run_runtime,runtime_ownership
    type(runtime_ownership.process_ownership).owns=lambda self,home:True
    await run_runtime.initialize_gateway_runtime(runner);runner.session_runtime_descriptor["state"]="ready"
async def main():
    await shared(runner)
    BRAIN[0]=lambda req:dict(action="answer",value="好",think=.1,seconds=.3)
    await say("oc_p2pfirst","你好");await quiet()  # Loads the libraries.
    await talks(int(sys.argv[1]))
code=1
try:asyncio.run(main());code=0
except SystemExit:pass
except BaseException:__import__("traceback").print_exc()
sys.stdout.flush();server.shutdown();os._exit(code)
