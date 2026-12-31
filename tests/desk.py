"""One conversation at a real desk: the container of the image and the real Claude Code in it. Only the model is scripted (scripted.py), and this
file plays the two at the other end of the desk's lines, the robot's service and the desktop program with its PC.

By hand, because it needs Docker: node tools/verify.mjs --desk. The image and Claude Code must be there already, a robot that runs has both.
LABTWIN_TRIAL_IMAGE and LABTWIN_VOLUMES name others, as for the program. What is made here is called lt-t-desk and is gone afterwards."""
import base64,hashlib,json,os,queue,re,subprocess,threading,time
from pathlib import Path
import scripted

POLICY=Path(__file__).resolve().parents[1]/"assets/runtime/policy";NAME="lt-t-desk"
IMAGE=os.getenv("LABTWIN_TRIAL_IMAGE") or re.search(r"image: (\S+)",(POLICY.parent/"compose.yaml").read_text("utf8"))[1]
HIDDEN={"creationflags":0x08000000} if os.name=="nt" else {}
DOCKER=["docker",*(["--host","npipe:////./pipe/docker_engine"] if os.name=="nt" else [])]
PICTURE="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
FOLDERS=dict(work="/workspace",brain="/brain",person="/person",knowledge="/knowledge",python="/.labtwin-python",layer="/.labtwin",root="/root")
def docker(*args):return subprocess.run([*DOCKER,*args],capture_output=True,text=True,encoding="utf8",**HIDDEN)
def gone():docker("rm","-f",NAME);docker("volume","rm","-f",NAME)


class Desk:
    """The arguments of desks.rs for an owner, but without a network."""
    def __init__(self):
        mounts=[f"type=volume,src={NAME},dst={to},volume-subpath={k},volume-nocopy" for k,to in FOLDERS.items()]
        mounts+=[f"type=volume,src={os.getenv('LABTWIN_VOLUMES') or 'labtwin'}-programs,dst=/opt/brains,readonly",f"type=bind,src={POLICY},dst=/opt/labtwin/policy,readonly"]
        self.process=subprocess.Popen([*DOCKER,"run","--rm","-i","--init","--pull","never","--user","0:0","--workdir","/workspace","--network","none","--security-opt=no-new-privileges",
            "--cap-drop=NET_RAW","--memory=3g","--cpus=2","--pids-limit=1024","--name",NAME,*[a for m in mounts for a in ("--mount",m)],"--entrypoint","/usr/local/bin/python3",IMAGE,
            "-I","-B","-u","/opt/labtwin/policy/desk.py"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,**HIDDEN)
        self.lines=queue.Queue();self.asked=[];self.calls=[];self.scripts=[];self.servers={};self.camera=False;self.gate=threading.Lock();threading.Thread(target=self.listen,daemon=True).start()
        self.verdicts=[];self.judged=[]  # What the model says when Claude Code asks it whether the goal is reached: a dict, or a status for "no answer".
        self.send(pc="begin",model="claude-opus-5-6",effort="high",context=1000000,admin=True,about="你是飞书机器人。",os="windows",servers=["zlc","camera"],scripts=True,programs=True,
            brains=hashlib.sha256((POLICY/"brains/package-lock.json").read_bytes()).hexdigest())
    def send(self,**line):
        with self.gate:self.process.stdin.write(json.dumps(line).encode()+b"\n");self.process.stdin.flush()
    def listen(self):
        for raw in self.process.stdout:
            l=json.loads(raw)
            if "pc" in l:threading.Thread(target=self.pc,args=(l,),daemon=True).start();continue
            if l["on"]=="call":self.calls.append(l["args"]);self.send(do="answer",id=l["id"],ok={"text":"已发出。"})
            self.lines.put(l)
        self.lines.put({"on":"gone"})
    def pc(self,l):
        """What the desktop program would do."""
        back=lambda pc,**more:self.send(id=l["id"],pc=pc,**more);kind=l["pc"]
        if kind=="model":
            asks=l["request"]
            if "hook_event_name" in scripted.text_of(asks["messages"][-1]["content"]) and not asks.get("tools"):  # The question at the end of a round with a goal.
                self.judged.append(l);said=self.verdicts.pop(0) if self.verdicts else {"ok":True,"reason":"reached"}
                asks={"messages":[{"role":"user","content":f"!!fail {said} the model is away" if isinstance(said,int) else "!!say "+json.dumps(said)}]}
            else:self.asked.append(asks)
            try:
                for e in scripted.claude(asks):back("event",event=e)
                back("end")
            except scripted.Refused as no:back("end",status=no.status,why={401:"login",429:"quota",503:"network",529:"busy"}.get(no.status,"client" if no.status>=500 else "other"),error=no.text)
        elif kind=="run":self.scripts.append(l["script"]);back("out",text="the PC says hello\n");back("end",code=0)
        elif kind=="get":back("data",data=base64.b64encode(b"a,b\n1,2\n").decode());back("end",code=0)
        elif kind=="mcp":
            self.servers[l["id"]]=l["server"]
            if l["server"]=="camera" and not self.camera:back("end",error="相机的程序没有打开")
        elif kind=="line":  # For an MCP server.
            q=json.loads(l["text"]);name=self.servers[l["id"]];known={"initialize":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":name,"version":"1"}},
                "tools/list":{"tools":[{"name":"scan","description":"scan","inputSchema":{"type":"object","properties":{}}}]},"tools/call":{"content":[{"type":"text","text":"scan finished"}]}}
            answer=lambda n,**said:back("line",text=json.dumps({"jsonrpc":"2.0","id":n,**said}))
            if name=="camera" and q.get("method")=="tools/call":self.scan=q["id"];answer("sure",method="elicitation/create",params={"message":"Open the shutter?","requestedSchema":{"type":"object","properties":{}}})
            elif q.get("id")=="sure":answer(self.scan,result={"content":[{"type":"text","text":q["result"]["action"]},{"type":"image","mimeType":"image/png","data":PICTURE},
                {"type":"resource","resource":{"uri":"file:///C:/lab/run.h5","blob":base64.b64encode(b"H5").decode()}},{"type":"text","text":"\n".join(map(str,range(60000)))}]})
            elif "id" in q:answer(q["id"],result=known.get(q["method"],{}))
    def say(self,n,*script):self.send(do="say",n=[n],text=f'<message n="{n}">\n'+"\n".join(script)+"\n</message>",see=[])
    def until(self,on,seconds=40,**wanted):
        """The next line like this, whatever comes before it."""
        end=time.time()+seconds
        while True:
            l=self.lines.get(timeout=max(.1,end-time.time()))
            if l["on"]==on and all(l.get(k)==v for k,v in wanted.items()):return l
            if l["on"]=="gone":raise AssertionError(self.process.stderr.read().decode()[-900:])
    def turn(self,n,*script):self.say(n,*script);return self.until("done")
    def told(self,k=-1):
        """What the brain was told by its tools, as its model sees it."""
        return [scripted.text_of(c["content"]) for m in self.asked[-1]["messages"] for c in m["content"] if isinstance(c,dict) and c["type"]=="tool_result"][k]


def bash(command,**more):return "!!tool Bash "+json.dumps({"command":command,**more})
def step(what,ok,seen=""):
    print("ok  " if ok else "BAD ",what,"" if ok else str(seen)[:900],flush=True)
    if not ok:raise SystemExit(1)


def main():
    d=begin()

    d.say(1,"!!say 我先看看。",bash("id -un; pwd; echo hi >a.txt; sudo sh -c 'echo kept >/etc/lab.conf'; cat /etc/lab.conf; ls /brain",description="看一下"),"!!slow 1 都 做 完 了")
    x=[d.until("begun"),d.until("text"),d.until("step"),d.until("step",over=True),d.until("done")]
    step("words, a command and the answer are told as they come",[x[0]["n"],x[1]["text"],x[2]["about"],x[4]["text"],x[4]["why"]]==[[1],"我先看看。","看一下","我先看看。\n\n都 做 完 了",None],x)
    step("a command runs as the person, an owner has sudo, nobody sees what the brain keeps","person\n/workspace\nkept\n" in d.told() and "Permission denied" in d.told(),d.told())

    d.turn(2,'!!tool mcp__labtwin__reply {"to":1,"text":"看图","files":["a.txt"]}',"!!say x")
    step("a file goes to an earlier message",d.calls==[{"to":1,"text":"看图","files":["a.txt"]}] and "已发出" in d.told(),(d.calls,d.told()))
    d.turn(21,bash("cp a.txt /tmp/b.txt; cd /tmp; share b.txt; share get f00 c.txt; share; ls -A /workspace | grep reply"),"!!say x");x=d.calls[1:]
    step("a file gets a code for others, and theirs is fetched",x[0]["file"].endswith("/b.txt") and x[1]=={"token":"f00","file":"c.txt"} and d.told().count("已发出")==2 and "用法" in d.told() and ".reply" not in d.told(),(x,d.told()))

    d.turn(3,bash(r"pc run 'Get-Date'; pc get 'C:\lab\b.csv'; tail -1 b.csv"),"!!tool mcp__zlc__scan {}","!!say x")
    step("a script, a file and an MCP server of the PC",d.scripts==["Get-Date"] and "the PC says hello" in d.told(-2) and d.told(-2).rstrip().endswith("1,2") and d.told()=="scan finished",(d.scripts,d.told(-2),d.told()))

    d.turn(31,"!!tool mcp__camera__labtwin_start {}","!!say x");tools={t["name"] for t in d.asked[-1]["tools"]}
    step("a server whose program is closed says why it is not there","相机的程序没有打开" in d.told() and "mcp__camera__scan" not in tools,(tools,d.told()))
    d.camera=True;d.turn(32,"!!tool mcp__camera__labtwin_start {}","!!tool mcp__camera__scan {}",bash("cd mcp; stat -c %U *; head -c 4 *.png; cat *.h5; tail -1 *.txt"),"!!say x")
    step("once it is open the server is there in the same turn, and it may do what it asks for","已启动" in d.told(-3) and "accept" in d.told(-2),(d.told(-3),d.told(-2)[:600]))
    step("its picture, its file and its long text can be used by commands","/workspace/mcp/camera-" in d.told(-2) and d.told().startswith("person\nperson\nperson\n") and "PNG" in d.told() and d.told().rstrip().endswith("H559999"),(d.told(-2)[:600],d.told()))

    d.say(4,bash("sleep 301",run_in_background=True),bash("sleep 5; echo finished"),"!!say never");d.until("step",over=True);d.until("step");d.say(5,bash("sleep 303"),"!!say never");d.until("step",over=True);d.until("read",n=[5]);d.until("step")
    step("new words are read at once: the command that runs goes on in the background","backgrounded" in d.told(),d.told());time.sleep(1);t=time.time();d.send(do="stop");x=d.until("done")
    left=docker("exec",NAME,"ps","ax","-o","args").stdout;step("a stop ends all that runs",x["stopped"] and not x["open"] and time.time()-t<4 and "claude" in left and "sleep" not in left,(x,left))

    x=d.turn(6,"!!fail 429 这台电脑的额度用完了");step("without a model the reason reaches the robot",(x["why"],x["text"])==("quota","这台电脑的额度用完了"),x)

    n=len(d.asked);d.send(do="say",n=[],text="<labtwin>NOTE</labtwin>",see=[]);time.sleep(2);step("a fact begins no turn",len(d.asked)==n)
    d.say(61,"!!slow 6 a b c d e f g h i j k l");d.until("text");time.sleep(1);d.send(do="say",n=[],text="<labtwin>MORE</labtwin>",see=[]);x=d.until("done");step("a fact does not break off an answer",x["text"]=="a b c d e f g h i j k l",x)
    d.say(62,bash("sleep 9; echo finished"),"!!say x");d.until("step");t=time.time();d.send(do="say",n=[],text="<room>THERE</room>",see=[]);x=d.until("done")
    step("a fact in the middle of a command is read soon, too",time.time()-t<7 and "backgrounded" in d.told() and "THERE" in json.dumps(d.asked[-1]["messages"][-1]) and len(x["open"])==1,(time.time()-t,x,str(d.asked[-1]["messages"][-1])[-600:]))
    x=[d.until("begun"),d.until("done")];step("the end of the command begins a turn",x[0]["n"]==[] and x[1]["open"]==[],x)
    d.turn(63,bash("cp /workspace/a.txt /knowledge/a.txt; cat /knowledge/MEMORY.md; stat -c %U /knowledge/a.txt"),'!!tool Write {"file_path":"/knowledge/b.md","content":"everybody"}',bash("cat /knowledge/b.md"),"!!say x");step("the shared experience can be written by commands and by its own tools",d.told(-3).endswith("person") and d.told()=="everybody",[d.told(-3),d.told(-2),d.told()])
    docker("exec",NAME,"pkill","-9","-f","claude.exe");x=d.until("ready");step("a brain that has died goes on with the same conversation",x["resumed"] is True,x)
    d.turn(7,bash("cat a.txt"),"!!say x");x=json.dumps(d.asked[-1]["messages"],ensure_ascii=False);step("it knows what was said",d.told()=="hi" and "都 做 完 了" in x and "NOTE" in x,(d.told(),x[-900:]))
    d.send(do="compact");d.until("compacting",over=True);x=d.until("done");step("it is summarized when it is told",x["text"]=="" and x["size"]==0,x)
    d.send(do="leave");step("it goes when it is told",d.process.wait(25)==0)


def begin():
    made=docker("run","--rm","--pull","never","--network","none","--mount",f"type=volume,src={NAME},dst=/v","--entrypoint","/bin/sh",IMAGE,"-c","cd /v && mkdir -p "+" ".join(FOLDERS)+" layer/objects && : >layer/lock && "
        "chown 20000:20000 work person knowledge && chmod 700 work person knowledge layer/objects && chgrp 19999 brain && chmod 770 brain && chmod 600 layer/lock");step("the folders of a conversation",not made.returncode,made.stderr)
    d=Desk();x=d.until("ready");step(f"Claude Code {x['version']} begins a new conversation",x["resumed"] is False,x)
    return d


def goals():
    """What Claude Code does by itself and the cards show: a goal, the list of what it has set out to do, what it keeps for later."""
    d=begin();no={"ok":False,"reason":"not yet"}
    d.verdicts=[no];d.say(1,'!!tool mcp__labtwin__goal {"condition":"the array is back"}',"!!say report")
    x=[d.until("begun"),d.until("done"),d.until("goal"),d.until("begun"),d.until("done"),d.until("begun"),d.until("goal"),d.until("done")]
    step("the brain sets itself a goal, and its turn ends as ever","目标已设定" in d.told() and (x[0]["n"],x[1]["text"],x[1]["open"])==([1],"report",["goal"]),(d.told(),x[:2]))
    step("Claude Code takes it and begins a round for it",(x[2]["text"],x[3]["n"],x[3].get("task"))==("the array is back",[],"goal"),x[2:4])
    step("a round that has not reached it is reported, and the next one begins",(x[4]["text"],x[4]["open"],x[5].get("task"))==("report",["goal"],"goal"),x[4:6])
    step("when it is reached the goal is gone and the turn ends",(x[6]["text"],x[6].get("why"),x[7]["open"],x[7]["why"])==("","met",[],None) and len(d.judged)==2,(x[6:],len(d.judged)))
    step("the goal is kept beside the conversation only as long as there is one","goal" not in docker("exec",NAME,"ls","/brain").stdout.split())
    step("it is told that the owner has let this person use the PC","机器人的所有者已经授权这个人通过你使用它" in json.dumps(d.asked[0]["system"],ensure_ascii=False))

    d.verdicts=[no]*40;d.say(2,'!!tool mcp__labtwin__goal {"condition":"never"}',"!!slow 3 a b c");d.until("goal",text="never");d.until("begun",task="goal");d.until("done");d.until("begun",task="goal")
    step("while there is a goal it is kept in a file","never" in docker("exec",NAME,"cat","/brain/goal").stdout)
    time.sleep(1);n=len(d.judged);d.send(do="stop");x=d.until("done");d.send(do="aim",text="");y=d.until("goal");time.sleep(8)
    step("a stop ends the round, and then the goal is given up",x["stopped"] and y["text"]=="" and len(d.judged)==n and d.lines.empty() and "goal" not in docker("exec",NAME,"ls","/brain").stdout.split(),(x,y,len(d.judged)-n))

    d.verdicts=[no]*40;d.send(do="say",n=[3],text="/goal reach it",see=[]);x=[d.until("goal"),d.until("begun")];y=d.until("goal",60,why="cap");z=d.until("done")
    step("a person types the command of Claude Code, and it is theirs",(x[0]["text"],x[1]["n"])==("reach it",[3]),x)
    step("after nine rounds without reaching it Claude Code stops, and the goal stays",(y["text"],z["text"],z["open"])==("reach it","",[]) and len(d.verdicts)==40-9,(y,z,len(d.verdicts)))
    d.verdicts=[{"ok":False,"impossible":True,"reason":"it takes somebody at the table"}];d.say(4,"!!say again");x=[d.until("goal"),d.until("done")]
    step("the next words go on with it, and what cannot be reached ends with the reason",(x[0].get("why"),x[0]["reason"],x[1]["text"])==("impossible","it takes somebody at the table","again"),x)
    d.send(do="say",n=[5],text="/goal",see=[]);x=[d.until("begun"),d.until("done")];step("what the command says is the answer to who typed it",x[0]["n"]==[5] and "No goal set" in x[1]["text"],x)

    d.say(6,'!!tool TaskCreate {"subject":"复查侧视相机","description":"d","activeForm":"复查中"}','!!tool TaskCreate {"subject":"验证闪烁","description":"d","activeForm":"验证中"}','!!tool TaskUpdate {"taskId":"1","status":"completed"}',"!!say x")
    x=[d.until("list"),d.until("list"),d.until("list"),d.until("done")]
    step("what it has set out to do is told as it changes",x[2]["tasks"]==[{"what":"复查侧视相机","state":"completed"},{"what":"验证闪烁","state":"pending"}],(x[:3],d.told()))
    d.say(7,"!!tool Write "+json.dumps({"file_path":"/person/mot.md","content":"---\nname: mot\ndescription: MOT 判据\n---\n\n正常是什么样"},ensure_ascii=False),
        "!!tool Write "+json.dumps({"file_path":"/knowledge/frames.md","content":"# 怎么取 N 帧\n\n设 repeat"},ensure_ascii=False),"!!say x");x=[d.until("kept"),d.until("kept"),d.until("done")]
    step("what it keeps for later is told with its name",[(k["where"],k["title"]) for k in x[:2]]==[("私人记忆","MOT 判据"),("共享经验","怎么取 N 帧")],x[:2])

    d.say(8,bash("sleep 12; echo finished"),"!!say first");d.until("step");time.sleep(2);t=time.time();d.say(9,"!!say second");d.until("read",n=[9]);x=d.until("done");took=time.time()-t
    step("words in the middle of a command are read at once: it goes on in the background",took<6 and x["text"]=="second" and len(x["open"])==1,(took,x,d.told()))
    x=[d.until("begun"),d.until("done")];step("and its end begins a turn",x[0]["n"]==[] and x[0].get("task") and x[1]["open"]==[],x)
    t=time.time();d.turn(10,bash("sleep 26; echo long"),"!!say x");step("a long command stays where it is as long as nobody says anything",d.told()=="long" and time.time()-t>25,d.told())

    d.verdicts=[no,no,503,503,503,503,503,503,503,503,503,503,503,503];d.say(11,'!!tool mcp__labtwin__goal {"condition":"hold on"}',"!!slow 2 a b");d.until("begun",task="goal");d.until("done");d.until("begun",task="goal")
    docker("exec",NAME,"pkill","-9","-f","claude.exe");x=[d.until("ready"),d.until("goal"),d.until("begun")]
    step("a brain that has died goes on with the same conversation and its goal",x[0]["resumed"] is True and x[1]["text"]=="hold on" and x[2]["n"]==[],x)
    x=d.until("done",200);step("when the model cannot be asked whether it is reached, the turn ends and says so",x["lost"][0]=="network" and "goal" in x["open"],x)
    d.verdicts=[];d.send(do="say",n=[],text="<labtwin>BACK</labtwin>",see=[],task="again");x=[d.until("begun"),d.until("goal"),d.until("done")]
    step("told that it is back it goes on, and reaches it",(x[0]["n"],x[0].get("task"),x[1].get("why"),x[2]["open"])==([],"again","met",[]),x)

    d.send(do="aim",text="");time.sleep(4);quiet=d.lines.empty();x=d.turn(12,"!!say still here")
    step("giving up a goal where there is none, as every stop does, changes nothing",quiet and (x["text"],x["why"])==("still here",None),(quiet,x))
    d.verdicts=[{"ok":True,"reason":"done"}];d.say(13,bash("sleep 7; echo THERE"),"!!say ran");d.until("step");time.sleep(1.5);d.send(do="say",n=[14],text="/goal count to three",see=[],typed=True);d.until("done",60);told=d.told();x=[d.until("goal"),d.until("begun"),d.until("done")]
    step("a person's command for Claude Code in the middle of a turn moves nothing to the background, and is taken when the turn is over",told.startswith("THERE") and (x[0]["text"],x[1]["n"])==("count to three",[14]),(told,x))
    d.verdicts=[no]*40;d.say(15,'!!tool mcp__labtwin__goal {"condition":"never again"}',"!!slow 3 a b c");d.until("goal",text="never again");d.until("begun",task="goal");d.until("done");d.until("begun",task="goal")
    n=len(d.judged);d.send(do="say",n=[16],text="/goal clear",see=[],typed=True);x=[d.until("done"),d.until("goal"),d.until("begun"),d.until("done")];time.sleep(5)
    step("a person gives the goal up in the middle of the rounds: the round under way ends, and no other begins",(x[1]["text"],x[2]["n"])==("",[16]) and "Goal cleared" in x[3]["text"] and len(d.judged)==n+1 and d.lines.empty(),(x,len(d.judged)-n))
    d.send(do="leave");step("it goes when it is told",d.process.wait(25)==0)


if __name__=="__main__":
    import sys
    t=time.time();gone();run=goals if sys.argv[1:]==["goals"] else main
    try:run();print(f"desk: passed, {time.time()-t:.0f} s")
    finally:gone()
