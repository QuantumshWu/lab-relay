"""In-container test for a DISPOSABLE LabTwin QA instance only.

The SDK, Feishu plugin, Hermes policy, prompt construction and local inference
client are real. Feishu and the output of the model are deterministic fixtures.
Run only in sealed QA containers as documented in docs/verification.md.
"""
import asyncio,os,sys,json,time,uuid
from pathlib import Path
from types import SimpleNamespace as N
home=Path('/opt/data')
assert os.environ.get('LABRELAY_TEST_ONLY')=='sealed-fixture'
assert 'FEISHU_APP_ID=cli_fixture' in (home/'.env').read_text()
assert 'R81' in (home/'SOUL.md').read_text()
sys.path.insert(0,'/opt/hermes')
sys.path.insert(0,'/opt/lab/policy')
import guard
guard.check_runtime()
guard.record_bundled_platform()
print("PASS: managed scope, isolated work tool, registered Feishu platform, SDK and SOUL")
from gateway.config import load_gateway_config
from gateway.platform_registry import platform_registry
from hermes_cli.config import load_config_readonly
from tools.toolsets import _get_platform_tools
cfg=load_gateway_config(strict=True)
plat=next(c for k,c in cfg.platforms.items() if k.value=='feishu')
adapter=platform_registry.get('feishu').adapter_factory(plat)
adapter._bot_open_id='ou_qa_bot'
module=sys.modules[type(adapter).__module__]
assert module._load_lark_oapi()
print("PASS: imported native Feishu SDK")
question='What is the value for sample R81? Use the lab_shell tool to run Python, compute 37 * 271, save the result to /workspace/R81-result.txt and read it back. Respond with "37 ohm" and the result.'
quick="!run printf '%s' 'DIRECT_OK' > direct.txt && cat direct.txt && exit 7"
PLOT=os.getenv("LABTWIN_PLOT_QA","no");live=PLOT=="live"
rabi=("算一个二能级系统拉比给我看？共振驱动 Ω/(2π) = 100 kHz，无耗散，初态为基态。请给两个周期的布居图，并附上 401 个点的 CSV，列名 time_us,excited,ground，列出 π 脉冲和周期，用 μs 作单位。"
    if live else "算一个二能级系统拉比给我看？ RABI_REQUEST")
import importlib,csv,io,logging,re
from PIL import Image
from lark_oapi import JSON
from lark_oapi.api.im.v1 import P2ImMessageReceiveV1
from gateway.run import GatewayRunner
from hermes_cli.runtime_provider import resolve_runtime_provider
from tools.registry import registry
logging.basicConfig(level=logging.WARNING,format="   %(relativeCreated)d %(name)s %(message)s")
load=lambda name:importlib.import_module(type(adapter).__module__.rsplit(".",2)[0]+".lab_shell."+name)
office=load("feishu_actions");office.install_adapter(type(adapter));office.bootstrap()
load("feishu_link").install_feedback();load("inbox").install_recovery()
logging.getLogger(office.__name__.rpartition(".")[0]).setLevel(logging.INFO)
assert "lark-doc" in office.cli(["skills","read","lark-doc"],text=True)
preview=office.cli(["api","POST","/open-apis/docx/v1/documents","--data","-","--as","bot","--dry-run"],'{"title":"QA"}')
assert preview["api"][0]["body"]["title"]=="QA"
print("PASS: r13 bot-only CLI and official doc skill")
tools=_get_platform_tools(load_config_readonly(),'feishu')
assert set(tools)=={'lab_shell'} and registry.get_entry('lab_feishu') and registry.get_entry('lab_reference') and registry.get_entry("lab_shell")
r=resolve_runtime_provider()
assert r["base_url"]=="http://127.0.0.1:18761/v1" and r["api_mode"]=="chat_completions"

class Feishu:
    """What Feishu holds. Everything on this side of it is the robot's own."""
    def __init__(self):self.said,self.sent,self.marks,self.files={},{},{},{}
    def ok(self,content=b"{}",**data):return N(success=lambda:True,code=0,msg="",data=N(**data),raw=N(status_code=200,content=content))
    def create(self,req):
        body=req.request_body;mid="om_out"+uuid.uuid4().hex[:8]
        self.sent[mid]=dict(to=(req.paths or {}).get("message_id",""),kind=body.msg_type,content=json.loads(body.content))
        return self.ok(message_id=mid)
    def patch(self,req):
        self.sent[req.paths["message_id"]]["content"]=json.loads(req.request_body.content)
        return self.ok(message_id=req.paths["message_id"])
    def keep(self,kind,data):
        key=kind+"_"+uuid.uuid4().hex[:8];self.files[key]=data
        return self.ok(image_key=key,file_key=key)
    def request(self,req):
        """What was said in a chat, newest first, or one message."""
        chat,one=dict(req.queries or []).get("container_id"),req.uri.rpartition("/messages")[2].strip("/")
        rows=[self.said[one]] if one in self.said else [x for x in reversed(self.said.values()) if x["chat_id"]==chat]
        return self.ok(json.dumps({"code":0,"data":{"has_more":False,"items":[{"message_id":x["message_id"],"create_time":x["create_time"],"msg_type":"text",
            "chat_id":x["chat_id"],"body":{"content":x["content"]},"mentions":x["mentions"],"sender":{"id":person,"id_type":"open_id","sender_type":"user","tenant_key":"t"}} for x in rows]}}).encode())
person="ou_permitted_fixture"
F=Feishu();v1=N(im=N(v1=N(message=N(create=F.create,reply=F.create,patch=F.patch),image=N(create=lambda q:F.keep("img",q.request_body.image.read())),
    file=N(create=lambda q:F.keep("file",q.request_body.file.read())),
    chat=N(get=lambda q:F.ok(name="Fixture",**dict(chat_mode="group",chat_type="private") if "group" in q.paths["chat_id"] else dict(chat_mode="p2p",chat_type="private"))))),
    contact=N(v3=N(user=N(get=lambda q:F.ok(user=N(open_id=person,union_id="on_fixture",name="Tester",user_id=None))))),request=F.request)
adapter._client=v1
async def add(mid,emoji):
    one="r_"+uuid.uuid4().hex[:8];F.marks.setdefault(mid,[]).append(one);return one
async def remove(mid,one):
    F.marks[mid].remove(one);return True
adapter._add_reaction,adapter._remove_reaction=add,remove
runner=GatewayRunner(cfg)
for x in cfg.platforms:
    if x.value=="feishu":runner.adapters[x]=adapter
adapter.set_message_handler(runner._handle_message);adapter.gateway_runner=runner
inbox,delivery=load("inbox"),load("delivery")

async def say(text,sort="p2p",who=person,twice=False):
    """Somebody writes in Feishu, every time in a chat of its own."""
    at=str(int(time.time()*1000));robot={"key":"@_user_1","id":{"open_id":"ou_qa_bot"},"name":"TestBot","tenant_key":"t"}
    x=dict(message_id="om_"+uuid.uuid4().hex,create_time=at,chat_id="oc_"+sort+uuid.uuid4().hex[:9],chat_type=sort,message_type="text",
        content=json.dumps({"text":("@_user_1 " if sort=="group" else "")+text},ensure_ascii=False),mentions=[robot] if sort=="group" else [])
    F.said[x["message_id"]]=x
    for _ in range(1+twice):
        await adapter._handle_message_event_data(JSON.unmarshal(json.dumps({"schema":"2.0","header":{"event_type":"im.message.receive_v1","create_time":at},
            "event":{"sender":{"sender_type":"user","tenant_key":"t","sender_id":{"open_id":who,"union_id":"on_"+who}},"message":x}}),P2ImMessageReceiveV1))
    return x["message_id"]
def words(content):
    rows=(content.get("body") or {}).get("elements") or content.get("elements")
    text=json.dumps(content,ensure_ascii=False) if rows is None else " ".join(str(e.get("content") or (e.get("text") or {}).get("content") or "") for e in rows)
    return re.sub(r"&#(\d+);",lambda m:chr(int(m[1])),text)
def answers(mid):return [x for x in F.sent.values() if x["to"]==mid]
async def done(limit):
    """Until every message has its whole answer."""
    began,calm,own=time.monotonic(),0,len(starts())
    while calm<8:
        assert len(starts())==own,"The robot's own gateway has started again"
        busy=[n for n,on in (("a conversation",adapter._active_sessions),("a card",delivery.TURNS),("the inbox",inbox.BOX.open),("a mark",any(F.marks.values()))) if on]
        assert time.monotonic()-began<limit,(busy,[(x["kind"],words(x["content"])[:300]) for x in F.sent.values()])
        calm=0 if busy else calm+1
        await asyncio.sleep(.25)

def starts():
    """What the robot's own gateway has written at each of its starts."""
    log=home/"logs/gateway.log";return (log.read_text("utf8","replace") if log.exists() else "").split("Starting Hermes Gateway")[1:]

async def main():
    # While it starts it takes the records away from this one. Before it has written a word, the log ends with the start before it,
    # which has stopped by then.
    now=time.monotonic()
    def runs():own="".join(starts()[-1:]);return "Gateway housekeeping started" in own and "Stopping gateway" not in own
    while not runs():
        assert time.monotonic()-now<600,"The robot's own gateway has not started"
        await asyncio.sleep(1)
    print(f"PASS: the robot's own gateway has started, {time.monotonic()-now:.0f} s more")
    # The gateway of a robot keeps waiting messages in this queue.
    from gateway import run_runtime,runtime_ownership
    type(runtime_ownership.process_ownership).owns=lambda self,home:True
    await run_runtime.initialize_gateway_runtime(runner);runner.session_runtime_descriptor["state"]="ready"
    adapter._ws_client=object();adapter._ws_link_up(adapter._ws_client)
    if os.getenv("LABTWIN_DRAFT_REVIEW")=="yes":
        entry=registry.get_entry("lab_reference");lookup,reads=entry.handler,[]
        def ref(args,**kw):
            reads.append(str(args.get("id",""))[:16]);return lookup(args,**kw)
        entry.handler=ref;results=[]
        for i,text in enumerate(json.loads((home/"review-questions.json").read_text(encoding="utf8"))):
            reads.clear();now=time.monotonic();mid=await say(text);await done(450)
            results.append({"case":i+1,"answer":words(answers(mid)[0]["content"]),"read":list(reads),"seconds":round(time.monotonic()-now,2)})
            (home/"review-answers.json").write_text(json.dumps(results,ensure_ascii=False),encoding="utf8")
        print("PASS: draft review completed with zero Feishu traffic");return
    now=time.monotonic()
    refused=[await say("!run touch SHOULD_NOT_EXIST",sort,"ou_denied") for sort in ("p2p","group")]
    direct,mine=await say(quick,twice=True),await say(question,"group");plot=None if PLOT=="no" else await say(rabi)
    await done(800)
    kinds={n:[(x["kind"],words(x["content"])[:400]) for x in answers(mid)] for n,mid in (("direct",direct),("question",mine),("plot",plot))}
    assert not any(map(answers,refused)),"Somebody who is not a member got an answer"
    print("PASS: a message that came twice is answered once, and who is not a member gets nothing")
    assert len(kinds["direct"])==1 and "DIRECT_OK" in kinds["direct"][0][1] and "退出码 7" in kinds["direct"][0][1],kinds
    print("PASS: !run, a direct command with its exit code")
    assert len(kinds["question"])==1 and "37 ohm" in kinds["question"][0][1] and "10027" in kinds["question"][0][1],kinds
    print("PASS: a question in a group, with a real Linux shell and the result of Python")
    if plot:
        card,table=sorted(answers(plot),key=lambda x:x["kind"]!="interactive")
        text=words(card["content"]);pictures=re.findall(r'"img_key": "(\w+)"',json.dumps(card["content"]))
        assert card["kind"]=="interactive" and table["kind"]=="file" and len(pictures)==1 and "/workspace" not in text and "MEDIA" not in text,kinds
        assert all(x in text for x in ("5","10")) and re.search("[μµ]s|微秒",text),text[:200]
        im=Image.open(io.BytesIO(F.files[pictures[0]]));im.load();assert im.width>800 and im.height>400 and im.format=="PNG"
        data=F.files[table["content"]["file_key"]];rows=list(csv.reader(io.StringIO(data.decode("utf-8-sig"))))
        assert len(rows)==402 and rows[0]==["time_us","excited","ground"],(len(rows),rows[0])
        for index,expected in [(0,0),(50,.5),(100,1),(200,0),(300,1),(400,0)]:
            t,excited,ground=map(float,rows[index+1])
            assert abs(t-.05*index)<1e-6 and abs(excited-expected)<1e-6 and abs(ground+excited-1)<1e-6
        (home/"plot-qa.png").write_bytes(F.files[pictures[0]]);(home/"plot-qa.csv").write_bytes(data)
        print("PASS: Rabi plot in the card of its question, and the right numbers as CSV")
    assert len(F.sent)==2+2*bool(plot),[x["kind"] for x in F.sent.values()]
    print(f"PASS: every message has one answer in its own card, {time.monotonic()-now:.0f} s")
asyncio.run(main())
