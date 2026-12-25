"""The image of the robots is made for Intel, and a Mac with an Apple chip translates it. The Macs of GitHub cannot run Linux on
that chip, but an ARM computer with Linux translates the image too, more slowly: python3 -B tests/translated.py
"""
import json,os,re,shutil,subprocess,tempfile,time
from pathlib import Path
place=Path(tempfile.mkdtemp());docker=place/"Programs/DockerDesktop/resources/bin/docker.exe";docker.parent.mkdir(parents=True);docker.symlink_to(shutil.which("docker"))
os.environ.update(LOCALAPPDATA=str(place),ProgramFiles=str(place));subprocess.CREATE_NO_WINDOW=0
import windows_runtime as w
w.ENGINE,w.HIDDEN,w.START,w.STEP=[],{},1200,300;w.ENV["DOCKER_DEFAULT_PLATFORM"]="linux/amd64"
# The runner only names an error. Here it also says where.
LOOK="import json,os,sys;sys.path.insert(0,'/opt/labrelay/root');import runner;print([os.statvfs(p).f_flag for p in ('/.labtwin','/.labtwin-python','/workspace')],[l.split()[4:6] for l in open('/proc/self/mountinfo') if 'labtwin' in l],file=sys.stderr);print(json.dumps(runner.run(json.loads(sys.stdin.readline()))))"
output=w.subprocess.check_output
w.subprocess.check_output=lambda args,**more:output([*args[:-2],"-IBSc",LOOK],**more)
BODY="# QA\nSample R81 measured 37 ohm."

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
        print("  "+step("a fit and a plot",lambda:w.docker("exec",one.compose("ps","-q","work").strip(),"/usr/local/bin/python3","-c",plot)).strip())
        for _ in range(20):
            time.sleep(15);state=w.docker("inspect",cid,"--format","{{.State.Status}} {{.RestartCount}}").strip()
            w.require(state.startswith("running"),"The robot ended: "+state)
        print("PASS: the robot stays awake for five minutes")
    except BaseException:
        one.tell();raise
    finally:one.close()
