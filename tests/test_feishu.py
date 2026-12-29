"""feishu.py, bind_feishu.py and permission_batch.py against a made-up Feishu (made_up_feishu.py)."""
import base64,gzip,json,tempfile,urllib.parse
from common import *
import feishu,permission_batch
from made_up_feishu import Feishu
ME={"FEISHU_APP_ID":Feishu.app,"FEISHU_APP_SECRET":Feishu.secret}

feishu.asyncio,feishu.HOME=Faster(),Path(tempfile.mkdtemp())


@contextlib.asynccontextmanager
async def robot(made,take=lambda kind,data:None,**env):
    f=feishu.Feishu(ME|{"FEISHU_DOMAIN":made.url}|env);f.seen,f.states=[],[]
    def event(kind,data):
        f.seen.append((kind,data["event"]))
        return take(kind,data)
    await f.start(event=event,linked=f.states.append)
    try:
        if not env and not made.mute:await until(lambda:f.linked,30,"connected")
        yield f
    finally:await f.stop()


async def refused(work):
    try:await work
    except feishu.Refused as e:return e
    raise AssertionError("Feishu's no did not arrive")


async def later(work):
    try:await work
    except OSError as e:return e
    raise AssertionError("this cannot have worked")


@case
async def talk():
    """What the robot hears, says, changes and takes back."""
    made=Feishu()
    async with robot(made) as f:
        same((f.name,f.open_id,f.brand,f.app_id),("Made-up robot","ou_robot","feishu","cli_madeup"))
        mid=made.say("ou_anna","oc_room","早上好",at=True);await until(lambda:f.seen)
        kind,event=f.seen[0];same((kind,event["message"]["message_id"],json.loads(event["message"]["content"])["text"]),("im.message.receive_v1",mid,"@_user_1 早上好"))
        for kind in ("im.message.recalled_v1","im.message.reaction.created_v1","something.new_v9","card.action.trigger"):made.push(kind,{})
        await until(lambda:len(made.receipts)==5);same({r[0][1]["code"] for r in made.receipts.values()},{200})  # Or Feishu would bring them again and again.
        a=await f.send("oc_room","text",{"text":"你好"},reply_to=mid);same(made.messages[a]["parent_id"],mid)
        card=await f.send("ou_ben","interactive",{"elements":[]});same(made.messages[card]["chat_id"],"oc_ben")
        await f.patch(card,{"elements":["done"]});same(json.loads(made.messages[card]["body"]["content"]),{"elements":["done"]})
        assert made.messages[await f.send("oc_room","text",{},reply_to=mid,in_thread=True)]["thread_id"]
        r=await f.react(mid,"OK");same(made.reactions[r],(mid,"OK"));await f.unreact(mid,r);same(made.reactions,{})
        await f.recall(a);await f.recall(a);assert (await refused(f.send("oc_room","text",{},reply_to=a))).gone
        same([await f.person(i) for i in ("ou_anna","ou_other","ou_nobody")],["安娜","Other robot",""])
        same([await f.member(*x) for x in (("oc_room","ou_anna"),("oc_room","ou_cleo"),("oc_away","ou_anna"))],[True,False,False])
        n=len(made.log);await f.person("ou_anna"),await f.member("oc_room","ou_anna");same(len(made.log),n)  # Known already.
        for _ in range(120):made.message("ou_anna","oc_topics","text","{}")
        same(len([x async for x in f.pages("im/v1/messages",{"container_id_type":"chat","container_id":"oc_topics","page_size":50},115)]),115)


@case
async def once():
    """Nothing goes out twice, also when an answer of Feishu gets lost on its way back."""
    made=Feishu()
    async with robot(made) as f:
        a=await f.send("oc_room","text",{"text":"A"},once="answer 17");same(await f.send("oc_room","text",{"text":"A"},once="answer 17"),a);same(len(made.messages),1)
        made.fail("im/v1/messages$",2,drop="after");await f.send("oc_room","text",{});same(len(made.messages),2)
        made.fail("im/v1/messages$",1,drop="before");await f.send("oc_room","text",{});same(len(made.messages),3)
        for how in ({"status":502,"code":50200},{"drop":"after"}):  # A change that Feishu knows by no name may have been made already.
            n=len(made.log);made.fail("scopes/apply",1,**how);await later(f.call("POST","application/v6/scopes/apply",body={}));same(len(made.log),n+1)


@case
async def line():
    """The long connection comes back: cut, dead without a sign, a machine that says nothing, a ticket that is refused."""
    made=Feishu(ping=1,again=(1,)*9)
    async with robot(made) as f:
        for _ in range(3):n=len(f.states);made.cut();await until(lambda:f.states[n:n+2]==[False,True])
        await until(lambda:len(made.clients)==1);made.freeze();mid=made.say("ou_anna","oc_anna","hello?");await until(lambda:f.linked is False,8,"a dead line is noticed")
        await until(lambda:f.seen,12,"what was written meanwhile");same(f.seen[0][1]["message"]["message_id"],mid)
        made.away(1);await until(lambda:f.linked is False);await until(lambda:f.linked,15,"Feishu is back")
    made=Feishu();made.mute=True
    async with robot(made) as f:
        await until(lambda:f.linked is False,8,"nothing was said");same(f.states,[False]);made.mute=False
        made.fail("callback/ws/endpoint",1,status=200,code=1000040350,text="exceed conn limit");made.fail("callback/ws/endpoint",1,status=500,code=1);await until(lambda:f.linked,15)


@case
async def trouble():
    """A no comes with Feishu's own words and is asked once. What Feishu has no time for is asked again, as late as it says. A key that is not valid any more is replaced."""
    made=Feishu();calls=lambda path:[t for t,_,p in made.log if p.endswith(path)]
    async with robot(made) as f:
        words="Access denied. One of the following scopes is required: [im:resource]";made.fail("resources",9,code=99991672,text=words)
        e=await refused(f.download("om_1","file_1","file"));same((e.code,e.text,e.gone,len(calls("file_1"))),(99991672,words,False,1))
        made.fail("im/v1/messages$",2,status=429,headers={"x-ogw-ratelimit-reset":"5"});await f.send("oc_room","text",{});a,b,c=calls("im/v1/messages");assert b-a>.45 and c-b>.45,(a,b,c)
        made.fail("im/v1/messages$",2,code=230020);await f.send("oc_ben","text",{});same(len(calls("im/v1/messages")),6)
        made.fail("chats/oc_room$",2,status=502,code=50200);same((await f.chat("oc_room"))["name"],"课题组")
        made.fail("chats/oc_topics$",99,status=429);await later(f.chat("oc_topics"));same(len(calls("oc_topics")),6)
        made.tokens.clear();await asyncio.gather(*(f.send("oc_anna","text",{}) for _ in range(4)));same(sum(m["chat_id"]=="oc_anna" for m in made.messages.values()),4)
    async with robot(made,FEISHU_APP_SECRET="wrong") as f:
        e=await refused(f.send("oc_room","text",{}));assert e.code==10014 and not f.linked,e


@case
async def files():
    """Large files and pictures both ways, and Feishu's limits in its own words."""
    made=Feishu()
    async with robot(made) as f:
        big,picture=os.urandom(30<<20),b"\x89PNG"+os.urandom(9<<20)
        keys=await asyncio.gather(f.upload("数据 2026;final.zip",big),f.upload("图.png",picture,"image"),f.upload("a.opus",b"x","audio"),f.upload("b.mp4",b"x","video"),f.upload("Paper.DOCX",b"x"))
        same([made.files[k][2] for k in keys],["stream","message","opus","mp4","doc"])
        mid=made.say("ou_anna","oc_anna",kind="file",content={"file_key":keys[0],"image_key":keys[1]})
        (a,name),(b,_)=await asyncio.gather(f.download(mid,keys[0],"file"),f.download(mid,keys[1],"image"));assert (a,b,name)==(big,picture,"数据 2026;final.zip"),name
        for data in (b"",b"x"*(31<<20)):assert (await refused(f.upload("a.bin",data))).code


@case
async def pace():
    """Feishu takes five messages a second in a chat. Of the changes of a card the last one stays, also when one before it hangs."""
    made=Feishu()
    async with robot(made) as f:
        t=time.monotonic();await asyncio.gather(*(f.send("oc_room","text",{}) for _ in range(12)));assert time.monotonic()-t>11*.022,"too fast"
        card=await f.send("oc_anna","interactive",{});made.fail(card,2,drop="before");await asyncio.gather(*(f.patch(card,{"n":i}) for i in range(12)))
        same([json.loads(c)["n"] for c in made.messages[card]["changes"]],[*range(12)])
        made.fail(card,1,code=0,delay=1);old=asyncio.create_task(f.patch(card,{"n":"progress"}));await asyncio.sleep(.3)
        old.cancel();await f.patch(card,{"n":"answer"});await asyncio.sleep(.5);same(json.loads(made.messages[card]["body"]["content"]),{"n":"answer"})


@case
async def taking():
    """An event in several frames, and one that could not be written down: Feishu brings that one again."""
    made=Feishu(part=100,again=(1,)*5);bad=[1]
    def take(kind,data):
        if "bad" in json.dumps(data) and bad:bad.pop();raise RuntimeError("the inbox is locked")
        if kind=="card.action.trigger":return {"toast":{"content":"好"}}
    async with robot(made,take) as f:
        made.say("ou_anna","oc_anna","字"*500);await until(lambda:f.seen);same(json.loads(f.seen[0][1]["message"]["content"])["text"],"字"*500)
        made.part=0;made.say("ou_anna","oc_anna","bad");await until(lambda:len(f.seen)==3);click=made.push("card.action.trigger",{});await until(lambda:click in made.receipts)
        same(json.loads(base64.b64decode(made.receipts[click][0][1]["data"])),{"toast":{"content":"好"}})


# --- Setting up a robot, with the programs as the window of LabTwin starts them ---

SCOPES=json.loads((POLICY/"feishu-scopes.json").read_text("utf8"))["scopes"]["tenant"]
START="""import importlib.util,runpy,sys
from pathlib import Path
policy,script,home,url,*rest=sys.argv[1:]
sys.argv=[script,*rest];sys.path[:0]=[policy];sys.path.append(str(Path(importlib.util.find_spec("lark_oapi").origin).parent/"scene"))
import feishu,registration
feishu.HOME,feishu.HOSTS["feishu"],feishu.HOSTS["lark"]=Path(home),url,url
feishu.settings.__defaults__=(feishu.HOME/".env",)
d=list(registration.register_app.__defaults__);d[3]=d[4]=url;registration.register_app.__defaults__=tuple(d)
runpy.run_path(policy+"/"+script,run_name="__main__")
"""


class Setup:
    """The folder of a robot that is being set up, and a Feishu of its own."""
    def __init__(self,env="FEISHU_ALLOW_ALL_USERS=false\n",**registration):
        self.made=Feishu();self.made.registration|=registration;self.home=Path(tempfile.mkdtemp());(self.home/".env").write_text(env,"utf8")
    @property
    def env(self):return (self.home/".env").read_text("utf8")
    async def run(self,script,*args,say=None,seen=lambda line:None):
        """The exit code, and what it says to the window."""
        p=await asyncio.create_subprocess_exec(sys.executable,"-B","-c",START,str(POLICY),script,str(self.home),self.made.url,*args,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,**HIDDEN)
        if say:p.stdin.write(json.dumps(say).encode()+b"\n")
        p.stdin.close();out=[]
        async for line in p.stdout:out.append(json.loads(line.split(b" ",1)[1]));seen(out[-1])
        return await p.wait(),*out
    async def bind(self,**how):return await self.run("bind_feishu.py","--desktop",say=how)
    async def by_hand(self,app,secret):return await self.bind(mode="manual",appId=app,secret=secret)


@case
async def scan():
    """One scan makes the application with every permission, and its scanner is the owner. What else stands in the settings stays. A second scan does not replace it."""
    s=Setup("# mine\nCUSTOM_KEY='x y'\nFEISHU_ALLOWED_USERS=\n");code,shown,end=await s.bind(mode="qr");same((code,end),(0,{"ok":True}))
    packed=urllib.parse.parse_qs(urllib.parse.urlsplit(shown["qr"]).query)["addons"][0]
    same(json.loads(gzip.decompress(base64.urlsafe_b64decode(packed+"="*(-len(packed)%4)))),{"scopes":{"tenant":sorted(SCOPES)}})
    same(s.env,"# mine\nCUSTOM_KEY='x y'\nFEISHU_APP_ID=cli_madeup\nFEISHU_APP_SECRET=not-a-secret\nFEISHU_DOMAIN=feishu\nFEISHU_ALLOWED_USERS=ou_anna\n")
    before=s.env;code,end=await s.bind(mode="qr");assert code and "已经有飞书应用" in end["error"] and s.env==before,end


@case
async def scan_trouble():
    """A Lark account, with a network that breaks while the person scans. A scan that is refused or too late leaves everything as it was."""
    s=Setup(brand="lark");code,_,end=await s.run("bind_feishu.py","--desktop",say={"mode":"qr"},seen=lambda line:"qr" in line and s.made.away(2));assert code==0 and end=={"ok":True} and "FEISHU_DOMAIN=lark" in s.env,(end,s.env)
    for result,word in (("access_denied","取消"),("expired_token","过期")):s=Setup(result=result);before=s.env;code,_,end=await s.bind(mode="qr");assert code and word in end["error"] and s.env==before,end


@case
async def by_hand():
    """An application that exists: checked at Feishu first. A wrong one, another one, or one with a line of its own changes nothing."""
    s=Setup();before=s.env
    for given in ((s.made.app,"wrong"),(s.made.app,s.made.secret+"\nFEISHU_ALLOWED_USERS=ou_x")):code,end=await s.by_hand(*given);assert code and end["error"] and s.env==before,end
    same(await s.by_hand(f" {s.made.app} ",s.made.secret+" "),(0,{"ok":True}));before=s.env;assert before.endswith("\nFEISHU_APP_ID=cli_madeup\nFEISHU_APP_SECRET=not-a-secret\nFEISHU_DOMAIN=feishu\n"),before
    code,end=await s.by_hand("cli_other",s.made.secret);assert code and "另一个应用" in end["error"] and s.env==before,end


@case
async def permissions():
    """What is granted, what is missing, what waits, and with whom."""
    s=Setup();made=s.made;f=feishu.Feishu(ME|{"FEISHU_DOMAIN":made.url})
    async def audit(scopes,**more):made.scopes=scopes;d=await permission_batch.audit(f,**more);return len(d["granted"]),d["missing"],d["pending"],d.get("approval")
    everything,(a,b,*_)=dict.fromkeys(SCOPES,1),sorted(SCOPES);less={k:v for k,v in everything.items() if k not in(a,b)};n=len(SCOPES)
    same(await audit(everything),(n,[],[],None));same(await audit(less),(n-2,[a,b],[],None));made.review="oav_1";same(await audit(less),(n-2,[a,b],[],"review"))
    same(await audit(everything|{a:2}),(n-1,[],[a],None));same(await audit(everything|{a:2,"mail:x":2}),(n-1,[],[a],"outside"))
    made.fail("scopes/apply",code=212004);same(await audit(everything|{a:2},submit=True),(n-1,[],[a],"pending"));same(await audit(everything|{a:2},submit=True),(n-1,[],[a],"submitted"));same(made.scopes[a],1)
    (s.home/".env").write_text(f"FEISHU_APP_ID={made.app}\nFEISHU_APP_SECRET={made.secret}\n");code,found=await s.run("permission_batch.py","check");assert code==0 and len(found["granted"])==n,found
    made.fail("application/v6/scopes",code=99991672);same(await s.run("permission_batch.py","check"),(2,{}))


main()
