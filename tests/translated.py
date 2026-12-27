"""The image of the robots is made for Intel, and a Mac with an Apple chip translates it. The Macs of GitHub cannot run Linux on
that chip, but an ARM computer with Linux translates the image too, more slowly: python3 -B tests/translated.py
"""
import json,os,re,shutil,subprocess,tempfile,threading,time
from pathlib import Path
place=Path(tempfile.mkdtemp());docker=place/"Programs/DockerDesktop/resources/bin/docker.exe";docker.parent.mkdir(parents=True);docker.symlink_to(shutil.which("docker"))
os.environ.update(LOCALAPPDATA=str(place),ProgramFiles=str(place));subprocess.CREATE_NO_WINDOW=0
import windows_runtime as w
from model_client import decide
w.ENGINE,w.HIDDEN,w.START,w.STEP=[],{},1200,300;w.ENV["DOCKER_DEFAULT_PLATFORM"]="linux/amd64"
BODY="# QA\nSample R81 measured 37 ohm."

class Program:
    """LabTwin's side of the channel (native/src/model.rs): the made-up model answers, and commands run in the work container."""
    def __init__(self,robot):
        self.robot,self.lock,self.talks=robot,threading.Lock(),{};self.office=self.references=self.probes=self.other=self.command=self.returned=0;self.identity=self.visual_ok=False
        self.pipe=subprocess.Popen([str(w.DOCKER),"exec","-i","--user","hermes",robot.cid,w.PY,"-I","-B","-u","/opt/lab/policy/provider.py"],
            stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,env=w.ENV)
        assert self.read()["type"]=="ready";self.send(type="configure",version=2,parallelism=4,side=6000);assert self.read()["type"]=="started"
        threading.Thread(target=self.serve,daemon=True).start()
    def read(self):return json.loads(self.pipe.stdout.readline() or "null")
    def send(self,**frame):
        with self.lock:self.pipe.stdin.write(json.dumps(frame)+"\n");self.pipe.stdin.flush()
    def serve(self):
        while frame:=self.read():
            if frame["type"] not in ("cancel","rounds"):threading.Thread(target=self.answer,args=(frame,),daemon=True).start()
    def answer(self,frame):
        try:
            if frame["type"]=="job":said=dict(self.robot.job(frame["scope"],frame["uid"],frame["command"],frame["timeout"]),owner=False,environment="docker")
            else:
                # The robot sends what is new. The rest of the conversation is with the program, as it is with a real one.
                talk=(self.talks[frame["session"]] if frame.get("continues") else [])+frame["messages"]
                said=dict({"say":"","files":[],"to":0,"side":6000},**decide(self,json.dumps(talk,ensure_ascii=False)))
                self.talks[frame["session"]]=talk+[{"role":"assistant","content":said["value"]}]
        except Exception as e:said={"error":repr(e),"action":"error","code":"other","message":repr(e)}
        print("  asked for",frame["type"],{k:str(v)[:70] for k,v in said.items() if k in ("action","value","status","error")},flush=True)
        self.send(request_id=frame["request_id"],**said)

def question(robot):
    program=Program(robot)
    r=subprocess.run([str(w.DOCKER),"exec","-u","hermes","-e","LABTWIN_PLOT_QA=yes","-e","HOME=/opt/data","-e","HERMES_MANAGED_DIR=/opt/lab/managed",
        "-e","LABRELAY_TEST_ONLY=sealed-fixture",robot.cid,w.PY,"-B","-u","/opt/data/hermes_live.py"],capture_output=True,text=True,env=w.ENV,timeout=1200)
    said=r.stdout+r.stderr;print("\n".join("  "+x[:240] for x in said.splitlines() if x.startswith("PASS:") or r.returncode),flush=True)
    w.require(r.returncode==0 and "PASS: every message has one answer" in said and "PASS: Rabi plot" in said and (program.command,program.returned,program.other,program.visual_ok)==(1,1,0,True),
        f"exit {r.returncode}, {vars(program)}"[:900])

def step(name,do):
    start=time.monotonic();value=do();print(f"PASS: {name}, {time.monotonic()-start:.0f} s",flush=True);return value

if __name__=="__main__":
    assert os.environ.get("GITHUB_ACTIONS")=="true","Only for a computer that is thrown away afterwards."
    image=json.loads((w.ROOT/"assets/image/channel.json").read_text());pinned=image["repository"]+"@"+image["digest"]
    w.TAG=re.search(r'TAG:&str="([^"]+)"',(w.ROOT/"native/src/image.rs").read_text())[1]
    step("the image is here",lambda:(w.docker("pull",pinned,timeout=1800),w.docker("tag",pinned,w.TAG)))
    print(w.docker("version","--format","engine {{.Server.Version}} on {{.Server.Arch}}").strip(),"image for",w.docker("image","inspect",w.TAG,"--format","{{.Architecture}}").strip())
    one=w.Instance(place/"expert",BODY)
    try:
        step("the check before a start",one.check)
        cid=step("the robot starts",one.start)
        step("commands in its own container",lambda:one.work(True))
        step("its state and what it may read",lambda:one.check_isolation(BODY))
        plot="import matplotlib;matplotlib.use('Agg');import matplotlib.pyplot as p,numpy as n,scipy.optimize as o;x=n.linspace(0,9,400);f=lambda x,a,b:a*n.sin(b*x);print(o.curve_fit(f,x,f(x,1,2),(1,1.9))[0].round(3));p.plot(x,f(x,1,2));p.savefig('/tmp/a.png')"
        print("  "+step("a fit and a plot",lambda:w.docker("exec","-e","PYTHONPATH=/opt/labtwin/science","-e","MPLCONFIGDIR=/tmp",one.compose("ps","-q","work").strip(),"/usr/local/bin/python3","-c",plot)).strip())
        step("a question from Feishu, answered with Python, its files and a plot",lambda:question(one))
        for _ in range(20):
            time.sleep(15);state=w.docker("inspect",cid,"--format","{{.State.Status}} {{.RestartCount}}").strip()
            w.require(state.startswith("running"),"The robot ended: "+state)
        print("PASS: the robot stays awake for five minutes")
    except BaseException:
        one.tell();raise
    finally:one.close()
