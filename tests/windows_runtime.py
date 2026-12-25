"""Opt-in Docker Desktop test, for Windows and for a Mac. Never uses any member's instance or cloud.
python -B tests/windows_runtime.py dist/public/LabTwin.exe
A preloaded public image is required. Only fresh QA projects can be removed.
"""
from pathlib import Path
import base64,hashlib,json,os,shutil,subprocess,sys,tempfile,time,uuid
from local_codex import MAC,HIDDEN
ROOT=Path(__file__).resolve().parents[1]
BIN=Path(sys.argv[1]).resolve() if __name__=="__main__" and len(sys.argv)>1 else ROOT/"dist/public/LabTwin.exe"
DOCKER=Path("/Applications/Docker.app/Contents/Resources/bin/docker") if MAC else next(f for f in (
    Path(os.environ["LOCALAPPDATA"])/"Programs/DockerDesktop/resources/bin/docker.exe",
    Path(os.environ["ProgramFiles"])/"Docker/Docker/resources/bin/docker.exe") if f.is_file())
ENGINE=["--host",f"unix://{Path.home()}/.docker/run/docker.sock" if MAC else "npipe:////./pipe/docker_engine"]
ENV={k:v for k,v in os.environ.items() if not k.startswith(("DOCKER_","COMPOSE_","FEISHU_","HERMES_","LABRELAY_"))}
if MAC:ENV["DOCKER_DEFAULT_PLATFORM"]="linux/amd64"
ENV["PATH"]=str(DOCKER.parent)+os.pathsep+ENV["PATH"]
PY="/opt/hermes/.venv/bin/python"
START,STEP=160,30  # Seconds for a robot to start, and for a command.

def run(args,cwd=ROOT,code=0,timeout=300):
    r=subprocess.run(args,cwd=cwd,env=ENV,capture_output=True,encoding="utf-8",errors="replace",timeout=timeout,**HIDDEN)
    if r.returncode!=code:
        raise RuntimeError(f"{args[0].name} exited {r.returncode}, expected {code}.\n{(r.stdout+r.stderr)[-1650:]}")
    return r.stdout

def docker(*args,**kwargs):return run([DOCKER,*ENGINE,*args],**kwargs)
def app(*args):return json.loads(run([BIN,*args]))
def require(test,detail):
    if not test:raise AssertionError(detail)

class Instance:
    def __init__(self, directory, body):
        self.root=directory
        self.name="labrelay-test-"+uuid.uuid4().hex[:14]
        self.args=["compose","--project-name",self.name,"--env-file",".env","-f","compose.yaml","-f","sealed.yaml"]
        self.created=False
        require(not docker("ps","-aq","--filter",f"label=com.docker.compose.project={self.name}").strip(),"Unexpected existing project")
        shutil.copytree(ROOT/"assets/runtime",self.root)
        (self.root/".env").write_text("COMPOSE_PROJECT_NAME="+self.name+"\n")
        # Should Python itself crash, it says where.
        sealed="    network_mode: none\n    restart: 'no'\n    environment: {PYTHONFAULTHANDLER: '1'}\n"
        (self.root/"sealed.yaml").write_text(f"services:\n  hermes:\n{sealed}  work:\n{sealed}")
        (self.root/"resources").mkdir()
        (self.root/"access").mkdir()
        (self.root/"resources/selected.txt").write_text(self.name)
        (self.root/"published").mkdir()
        self.soul=self.root/"published/SOUL.md"
        self.soul.write_text(body,encoding="utf8")
        state=self.root/"state";state.mkdir()
        for test in ["hermes_live.py","binding.py"]:shutil.copyfile(ROOT/"tests"/test,state/test)
        (state/"config.yaml").write_text("model: {default: local}\n")
        self.identity="cli_fixture_"+self.name[-14:]
        self.secrets=state/".env"
        # Hermes ends after some minutes without Feishu, and these containers are not started again.
        self.secrets.write_text(f"FEISHU_APP_ID={self.identity}\nFEISHU_APP_SECRET=synthetic_only\nFEISHU_ALLOWED_USERS=ou_permitted_fixture\n"
            "GATEWAY_ON_ALL_ADAPTERS_DOWN=stay_alive\n")
        (state/"local-marker").write_text(self.name)
        cfg=json.loads(self.compose("config","--format","json"))["services"]["hermes"]
        require(cfg["network_mode"]=="none" and cfg["restart"]=="no" and not cfg.get("ports"),"QA network must stay sealed")
        require(cfg["image"]==TAG and cfg["pull_policy"]=="never","Image pin")
        self.created=True

    def compose(self,*args,**kw):return docker(*self.args,*args,cwd=self.root,**kw)
    def fixture(self,*args,**kw):
        return self.compose("run","--rm","--no-deps","--pull","never","-T","-e","LABRELAY_TEST_ONLY=sealed-fixture","hermes",*args,**kw)
    def check(self):
        out=self.fixture(PY,"/opt/lab/policy/guard.py","--check")
        require("LABRELAY_OK" in out,"No preflight receipt")
    def start(self):
        self.compose("up","-d","--no-build","--pull","never","--force-recreate","hermes")
        cid=self.compose("ps","-a","-q","hermes").strip()
        require(len(cid)>=12,"No service container")
        self.cid=cid
        until=time.monotonic()+START
        while time.monotonic()<until:
            if "LABRELAY_OK" in docker("logs","--tail","150",cid):break
            require(docker("inspect",cid,"--format","{{.State.Running}}").strip()=="true","Unexpected gateway exit")
            time.sleep(1)
        else: raise TimeoutError("Real guard timed out")
        fmt='{{.HostConfig.NetworkMode}}|{{.State.Running}}|{{index .Config.Labels "com.docker.compose.project.working_dir"}}'
        status=docker("inspect",cid,"--format",fmt).strip().split("|")
        require(status[:2]==["none","true"],"QA gateway inaccessible")
        require(Path(status[2])==self.root, f"Compose working directory label mismatch {status[2]}")
        return cid
    def check_isolation(self,expected):
        read=docker("exec","-u","hermes",self.cid,"sh","-ec",
            "test ! -e /var/run/docker.sock && test ! -w /opt/data/SOUL.md && cat /opt/data/local-marker && echo && cat /opt/data/SOUL.md")
        require(read.strip()==self.name+"\n"+expected,"State or knowledge crossed project boundaries")
    def work(self,save=False):
        cid=self.compose("ps","-q","work").strip()
        require(cid and docker("inspect",cid,"--format","{{.HostConfig.NetworkMode}}").strip()=="none","Work network must be sealed")
        scope=hashlib.sha256(b"same-qa-session").hexdigest()
        def ask(payload):
            client=("import socket,sys; s=socket.socket(socket.AF_UNIX); s.settimeout(25); "
                    "s.connect('/run/lab-work/command.sock'); s.sendall(sys.argv[1].encode()+b'\\n'); "
                    "print(s.makefile().readline())")
            return json.loads(docker("exec","--user","hermes",self.cid,PY,"-B","-c",client,json.dumps(dict(payload,scope=scope))))
        require("error" in ask({"command":"id"}),"Workspace allocator unexpectedly accepted shell input")
        uid=ask({"prepare":True})["uid"]
        require(20000<=uid<=59999,"Member scope did not receive a non-root uid")
        command="test ! -e /opt/data/.env && test ! -e /var/run/docker.sock && test -x /workspace/.venv/bin/pip && "
        command+='test "$(cat /references/selected.txt)" = '+self.name+' && ! (touch /references/probe 2>/dev/null) && '
        if save:command+="printf '%s' "+self.name+" > /workspace/test-marker && "
        data=self.job(scope,uid,command+"cat /workspace/test-marker",STEP)
        require(data.get("status")==0 and data.get("uid")==uid and data["output"].strip()==self.name,"Mixed work data "+json.dumps(data)[:900])
        require(ask({"file":"test-marker"})["data"]==base64.b64encode(self.name.encode()).decode(),"Artifact mismatch")
    def job(self,scope,uid,command,seconds):
        """A command of a member, as native/src/runner.rs starts it."""
        payload=json.dumps({"command":command,"timeout":seconds})
        def private(role,sub,dest,ro=False):
            return ["--mount",f"type=volume,source={self.name}_{role},destination={dest},volume-subpath={sub},volume-nocopy"+(",readonly" if ro else "")]
        args=["run","--rm","--pull","never","--network","none","-i","--user","0:0",
              "-e","LABTWIN_JOB_UID="+str(uid),"--security-opt=no-new-privileges",
              *private("workspace",f".labtwin-spaces/{scope}/work","/workspace"),
              *private("workspace",".labtwin-system/state","/.labtwin",True),
              *private("work-link",".labtwin-python","/.labtwin-python",True),
              "--mount",f"type=bind,source={self.root/'resources'},destination=/references,readonly",
              *(w for f in ("runner.py","layer.py") for w in ("--mount",f"type=bind,source={self.root/'policy'/f},destination=/opt/labrelay/root/{f},readonly")),
              "--entrypoint","/usr/bin/python3",TAG,"-IBS","/opt/labrelay/root/runner.py"]
        return json.loads(subprocess.check_output([DOCKER,*ENGINE,*args],input=payload.encode(),timeout=4*max(STEP,seconds)))
    def tell(self):
        """Why did it fail? The identity in these containers is made up."""
        for cid in docker("ps","-aq","--filter",f"label=com.docker.compose.project={self.name}").split():
            print(docker("inspect",cid,"--format",'== {{.Name}} {{.State.Status}}, exit {{.State.ExitCode}}, OOM {{.State.OOMKilled}}, {{.State.StartedAt}} to {{.State.FinishedAt}}').strip())
            r=subprocess.run([DOCKER,*ENGINE,"logs","--tail","60",cid],capture_output=True,encoding="utf-8",errors="replace",timeout=60,**HIDDEN)
            print("\n".join("  "+x[:260] for x in (r.stdout+r.stderr).splitlines()),flush=True)
    def close(self):
        if self.created:
            self.compose("down","--timeout","10","-v")

if __name__=="__main__":
    host=app("--check-host")
    require(host["next"]=="ready","Desktop engine unavailable")
    meta=app("--image-info")
    TAG=meta["tag"]
    require(docker("image","inspect",TAG,"--format",'{{index .Config.Labels "io.labrelay.runtime"}}').strip()==meta["label"],"Preload the pinned image first")
    require(app("--prepare-image","--confirmed")["ready"],"Missing verified image")
    print("PASS: EXE detects Docker Desktop, Compose and release image")
    parent=(Path.home() if MAC else Path(os.environ["LOCALAPPDATA"]))/"LabRelay-build"
    parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="runtime case ",dir=parent) as tmp:
        instances=[]
        try:
            bodies=["# QA\nSample R81 measured 37 ohm.", "# QA\nDifferent sample A91 measured 102 ohm."]
            for i in range(2):
                obj=Instance(Path(tmp)/("expert "+str(i)),bodies[i])
                instances.append(obj)
            a,b=instances
            # Credentials are intentionally synthetic. A single type of platform is configured.
            r=a.fixture(PY,"-B","/opt/data/binding.py")
            require("PASS: official" in r,"Pinned registration API missing")
            print("PASS: dedicated Feishu setup in the real image, six offline scenarios")
            a.check()
            orig=b.secrets.read_bytes()
            b.secrets.write_bytes(orig.replace(b"ou_permitted_fixture",b"*"))
            require("LABRELAY_ENV" in b.fixture(PY,"/opt/lab/policy/guard.py","--check",code=20),"Wildcard did not fail closed")
            b.secrets.write_bytes(orig)
            print("PASS: fresh-instance preflight and wildcard refusal")
            one=a.start()
            two=b.start()
            a.check_isolation(bodies[0])
            b.check_isolation(bodies[1])
            a.work(True);b.work(True);a.work();b.work()
            print("PASS: two independent work containers without a gateway credential or Docker socket")
            print("PASS: two running Hermes gateways have independent homes and read-only knowledge")
            replacement=b.soul.with_suffix(".next")
            replacement.write_text("A91 revision 2",encoding="utf8")
            os.replace(replacement,b.soul)
            require(b.start()!=two,"Second instance not recreated")
            b.work();a.work()
            b.check_isolation("A91 revision 2")
            a.check_isolation(bodies[0])
            require(a.compose("ps","-q","hermes").strip()==one,"First instance changed")
            print("PASS: cold reload after knowledge replacement, state persisted, first instance untouched")
        except BaseException:
            for obj in instances:obj.tell()
            raise
        finally:
            for obj in reversed(instances):obj.close()
    print("PASS: removed disposable projects only, no production tenant or model calls")
