"""One question on its whole way on a Mac: the window, a robot in a real Linux engine, the real Codex and Claude Code.
python3 -B tests/mac_robot.py <LabTwin.app> <folder for the pictures> <folder with codex and claude>
The Feishu account and the model are made up, and the robot has no way out to the network. tests/mac_docker.sh starts this.
"""
import hashlib,json,os,shutil,subprocess,sys,time
from pathlib import Path
from model_client import Server
from windows_runtime import DOCKER,ENGINE,PY,docker

HERE,HOME=Path(__file__).resolve().parent,Path.home()
ROBOTS=HOME/"Library/Application Support/LabTwin/robots"
APP_ID,PERSON="cli_fixture_pilot","ou_permitted_fixture"

def look(*args):
    r=subprocess.run(["osascript","-l","JavaScript",str(HERE/"mac_look.js"),*args],capture_output=True,text=True,timeout=120)
    return (r.stdout+r.stderr).strip()
def shot(name):
    time.sleep(1);place=look("bounds")
    subprocess.run(["screencapture","-x",*(["-R",place] if place.count(",")==3 else []),str(OUT/(name+".png"))])
def until(what,test,seconds):
    start=time.monotonic()
    while (waited:=time.monotonic()-start)<seconds:
        value=test()
        if value:return value
        # Reading the whole window is work for this Mac too.
        time.sleep(min(15,1+waited/20))
    shot("failed");raise AssertionError(f"{what} did not come in {seconds} s.\n{look('tree')[:5000]}")
def seen(*words):
    tree=look("tree");return all(w in tree for w in words)
def listed(*words):
    """The list of the robots looks again by itself while Docker is slow. After two minutes it leaves that to the person."""
    tree=look("tree")
    if "稍后点「刷新」再看" in tree:speed();click("刷新")
    return all(w in tree for w in words)
def click(text):
    said=look("click",text);print("  "+said,flush=True)
    if not said.startswith("clicked"):shot("failed");raise AssertionError(look("tree")[:5000])
def opened(*args):
    # As the Finder does it: next to nothing in the environment.
    subprocess.run(["open",*(["-n"] if args else []),str(APP),*(["--args",*args] if args else [])],check=True,env=dict({k:os.environ[k] for k in ("HOME","USER","LOGNAME","TMPDIR")},SHELL="/bin/zsh",PATH="/usr/bin:/bin:/usr/sbin:/sbin"))
    until("The page",lambda:any(map(seen,("管理","正在更新机器人"))),90)
def quit():
    look("key","q","command")
    until("The closed window",lambda:not subprocess.run(["pgrep","-x","LabTwin"],capture_output=True).stdout,60)
def speed():
    print("  "+subprocess.run(["uptime"],capture_output=True,text=True).stdout.strip())
    for words in (["info","--format","{{.OSType}}"],["compose","version","--short"],["ps","-q"]):
        start=time.monotonic();docker(*words);print(f"  docker {words[0]}: {time.monotonic()-start:.1f} s",flush=True)
def hosts():return subprocess.run(["pgrep","-f","--","--model-host"],capture_output=True,text=True).stdout.split()

def material(server,tools):
    """What a person has on this Mac: a memory, a skill, and the settings of the clients in the profile of the shell."""
    for file,text in {
        ".agents/skills/demo/SKILL.md":"---\nname: R81 procedure\ndescription: R81 procedure card\n---\nAPPROVED_SKILL_QA\n",
        ".claude/projects/demo/memory/profile.md":"# R81 reference\nRead the card for details.\n\n## Record\nCheck the units.\nConfirm the specimen.\nHERMES_VERIFIED_VALUE\n",
    }.items():(HOME/file).parent.mkdir(parents=True,exist_ok=True);(HOME/file).write_text(text)
    lines=dict(CODEX_API_KEY="test-only",OPENAI_BASE_URL=server.base+"/v1",OPENAI_MODEL="gpt-5.4",ANTHROPIC_BASE_URL=server.base,
        ANTHROPIC_API_KEY="test-only",CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",DISABLE_AUTOUPDATER="1",
        PATH=f"{tools}:{Path(shutil.which('node')).parent}:$PATH")
    with (HOME/".zshrc").open("a") as rc:rc.write("\n"+"".join(f'export {k}="{v}"\n' for k,v in lines.items()))

def deploy():
    click("机器人模型");click("Codex");click("保存")
    click("选择记忆与技能");click("原始资料");click("R81 reference");click("R81 procedure");shot("10-choice");click("确认选择 · 2")
    until("The choice",lambda:seen("已选 2 项"),30)
    subprocess.run(["pbcopy"],input="机器人名称：R81 助手\nSample R81 measured 37 ohm.",text=True,check=True,env=dict(os.environ,LANG="en_US.UTF-8"))
    click("对话");look("key","v","command");shot("11-before")
    start=time.monotonic();click("部署");time.sleep(20);shot("12-image");busy=0
    def answered():
        # Without a kept engine the window also fetches the image. A Mac of GitHub is many times slower than one on a desk,
        # so it does what the window tells a person to do: wait a little and go on.
        nonlocal busy
        tree=look("tree");now=tree.count("请稍等一会儿再试")
        if now>busy:
            busy=now;print(f"  after {time.monotonic()-start:.0f} s: Docker took longer than the window waits",flush=True);speed()
            time.sleep(30);click("续办")
        return "复用已有应用" in tree
    until("The choice of a Feishu app",answered,4200)
    print(f"PASS: the window made a robot in {time.monotonic()-start:.0f} s",flush=True)
    shot("12-binding");click("稍后绑定");until("The saved robot",lambda:seen("续办"),40)
    return next(p for p in ROBOTS.iterdir() if (p/"compose.yaml").is_file())

def bind(root):
    """Instead of the scan with a phone. The network of this robot leads nowhere."""
    key=hashlib.sha256(f"LabTwin-owner-v1\0{APP_ID}\0{PERSON}".encode()).hexdigest()
    with (root/"state/.env").open("a") as env:env.write(f"\nFEISHU_APP_ID={APP_ID}\nFEISHU_APP_SECRET=local_qa_only\nFEISHU_ALLOWED_USERS={PERSON}\n"
        # Hermes ends after some minutes without Feishu, and Docker starts it again. Here that would only cut a question in two.
        # It takes this from the environment, not from config.yaml.
        "GATEWAY_ON_ALL_ADAPTERS_DOWN=stay_alive\n")
    (root/".labtwin-owner").write_text(key)
    (root/"access/members.json").write_text(json.dumps(dict(users=[],groups=["oc_qa_test"],operators=[],admins=[],blocked=[],
        tenant="",sandbox=True,computer=True,issuer=key)))
    shutil.copyfile(HERE/"hermes_live.py",root/"state/hermes_live.py")
    project="labrelay-"+root.name;net=project+"_default"
    if net in docker("network","ls","--format","{{.Name}}").split():docker("network","rm",net)
    docker("network","create","--internal","--label","com.docker.compose.project="+project,"--label","com.docker.compose.network=default",net)
    return project

def container(project,service):
    return docker("ps","-q","--filter","label=com.docker.compose.project="+project,"--filter","label=com.docker.compose.service="+service).strip()

def ask(server,root,project,name):
    """The exact adapter and model of the running robot. Only the message and what goes back to Feishu are made up."""
    start=time.monotonic();sheet=OUT/"answer.txt"
    for crash in range(5):
        server.office=server.references=server.command=server.returned=server.other=0;server.visual_started=server.visual_ok=False
        until("The channel to the model",lambda:len(hosts())==1 and (root/"model.ready").is_file() and container(project,"hermes"),600)
        cid=container(project,"hermes")
        with sheet.open("w") as sink:
            p=subprocess.Popen([str(DOCKER),*ENGINE,"exec","-u","hermes","-e","LABTWIN_PLOT_QA=yes","-e","HOME=/opt/data","-e","HERMES_MANAGED_DIR=/opt/lab/managed",
                "-e","LABRELAY_TEST_ONLY=sealed-fixture","-e","PYTHONFAULTHANDLER=1",cid,PY,"-B","-u","/opt/data/hermes_live.py"],stdout=sink,stderr=subprocess.STDOUT)
            try:p.wait(1200)
            except subprocess.TimeoutExpired:
                waiting(cid);p.wait(60);break
        # The Linux of GitHub's Mac is a virtual machine in another one. Its cache of addresses is not always emptied between two programs,
        # so one reads the memory of the other and crashes, also with nothing of LabTwin in it. The robot has to come back by itself then.
        if p.returncode not in (137,139) and "own gateway has started again" not in sheet.read_text(errors="replace"):break
        print(f"  a program crashed, {'this question' if p.returncode==139 else 'the robot'} (exit {p.returncode}). Once more.",flush=True);time.sleep(5)
    said=sheet.read_text(errors="replace");counts=(server.office,server.identity,server.references,server.command,server.returned,server.other,server.bad_tools,server.visual_ok)
    if p.returncode or "PASS: every message has one answer" not in said or "PASS: Rabi plot" not in said or counts!=(1,True,2,1,1,0,[],True):
        print("\n".join("  "+x[:260] for x in said.splitlines()[-150:]));raise AssertionError(f"exit {p.returncode}, asked the model {counts}")
    print("\n".join("  "+x for x in said.splitlines() if x.startswith("PASS:")))
    print(f"PASS: {name} answers a question from Feishu with Python, its files and a plot, {time.monotonic()-start:.0f} s",flush=True)

def waiting(cid):
    """What everybody waits for, on this Mac and in the container of the robot."""
    print(subprocess.run("ps -axo pid,ppid,etime,time,stat,command | grep -iE 'labtwin|codex|claude|bin/docker' | grep -v grep | cut -c1-240",shell=True,capture_output=True,text=True).stdout)
    for pid in hosts():print(subprocess.run(["sample",pid,"1","-mayDie"],capture_output=True,text=True).stdout[:9000])
    print(docker("ps","-a","--format","{{.Names}} {{.Status}}"),docker("top",cid,"-eo","pid,ppid,etime,time,stat,args"),flush=True)
    # Python says where each of its threads is, and ends.
    docker("exec","-u","hermes",cid,PY,"-c","""import os,signal
for n in os.listdir('/proc'):
    if n.isdigit() and int(n)!=os.getpid():
        try:
            if 'hermes_live.py' in open('/proc/'+n+'/cmdline').read():os.kill(int(n),signal.SIGABRT)
        except OSError:pass""")

if __name__=="__main__":
    assert os.environ.get("GITHUB_ACTIONS")=="true","Only for a Mac that is thrown away afterwards."
    APP,OUT,TOOLS=(Path(p).resolve() for p in sys.argv[1:4])
    def tell():
        # What ended, with its exit code, and what the Linux of the engine says about programs that crashed.
        print(docker("events","--since","60m","--until",str(int(time.time())+5),"--filter","event=die","--format","died: {{.Time}} {{.Actor.Attributes.name}} exit {{.Actor.Attributes.exitCode}}"))
        said=subprocess.run(["colima","ssh","--","sudo","dmesg","--ctime"],capture_output=True,text=True).stdout.splitlines()
        print("\n".join("  "+x[:260] for x in said if any(w in x.lower() for w in ("segfault","trap","killed","oom","code:","fuse","error"))) or "  no crash in the log of the kernel",flush=True)
        for cid in docker("ps","-aq").split():
            print(docker("inspect",cid,"--format","== {{.Name}} {{.State.Status}}, exit {{.State.ExitCode}}, OOM {{.State.OOMKilled}}, {{.State.StartedAt}} to {{.State.FinishedAt}}").strip())
            r=subprocess.run([str(DOCKER),*ENGINE,"logs","--tail","60",cid],capture_output=True,text=True,timeout=60)
            print("\n".join("  "+x[:260] for x in (r.stdout+r.stderr).splitlines()),flush=True)
        for log in sorted(ROBOTS.glob("*/state/logs/*.log")):
            print("== "+log.name,*log.read_text(errors="replace").splitlines()[-25:],sep="\n  ",flush=True)
    with Server() as server:
      try:
        speed();material(server,TOOLS);opened();print(look("deny"))
        root=deploy();project=bind(root)
        click("管理");until("The robot in the list",lambda:listed("R81 助手","启动"),600);shot("13-stopped")
        start=time.monotonic();click("启动");until("The channel to the model",lambda:(root/"model.ready").is_file(),900)
        print(f"PASS: 启动 in the window, robot ready in {time.monotonic()-start:.0f} s",flush=True)
        time.sleep(8);shot("14-running");print(look("tree")[:2500])
        quit();assert len(hosts())==1,hosts()
        ask(server,root,project,"Codex, with the window closed,")
        assert (root/"state/state.db").read_bytes()[18:20]==b"\x01\x01" and not (root/"state/state.db-wal").exists(),"write-ahead log"
        print("PASS: the database of Hermes is written without a write-ahead log")
        # The second half of an update. The robot has the files of an earlier version and runs, and nobody clicks anything.
        compose,mark=root/"compose.yaml","# Files of an earlier version\n";compose.write_text(mark+compose.read_text())
        started=lambda:docker("inspect","-f","{{.State.StartedAt}}",container(project,"hermes"));before=started()
        note=lambda:json.loads((root/"runtime.json").read_text())
        start=time.monotonic();opened("--updated-all")
        until("The renewed robot",lambda:mark not in compose.read_text() and note().get("start") is False and (root/"model.ready").is_file(),1200)
        until("The page after the update",lambda:seen("管理"),300);shot("14-updated");print(look("tree")[:1200])
        assert started()!=before
        print(f"PASS: the new version renews the running robot by itself in {time.monotonic()-start:.0f} s",flush=True)
        quit()
        # After a restart of the Mac the containers come back by themselves, and the channel with the window.
        subprocess.run(["pkill","-f","--","--model-host"]);until("The end of the channel",lambda:not hosts(),30)
        choice=json.loads((root/"assistant.json").read_text());choice.update(kind="claude",settings={})
        (root/"assistant.json").write_text(json.dumps(choice))
        start=time.monotonic();opened();until("The channel after a restart",lambda:len(hosts())==1 and (root/"model.ready").is_file(),600)
        print(f"PASS: opening the window brings the channel back in {time.monotonic()-start:.0f} s",flush=True)
        ask(server,root,project,"Claude Code");click("管理")
        until("The running robot in the list",lambda:listed("R81 助手","停止"),300);shot("15-again");click("停止")
        until("The question before the stop",lambda:seen("停止期间不会回复"),120);shot("16-stop");click("停止")
        until("The end of the channel",lambda:not hosts() and not (root/"model.ready").exists() and not container(project,"hermes"),600)
        until("The stopped robot in the list",lambda:listed("R81 助手","启动"),300)
        print("PASS: 停止 in the window, and the channel ends with the robot")
        # Everything of the robot goes with it.
        click("删除机器人 R81 助手 "+root.name);until("The question before it is removed",lambda:seen("确认删除"),300);shot("17-remove");click("确认删除")
        until("The end of the robot",lambda:not root.exists(),600);time.sleep(3);shot("18-removed")
        left=[docker(*words,"--filter","label=com.docker.compose.project="+project).split() for words in (["ps","-aq"],["volume","ls","-q"],["network","ls","-q"])]
        assert left==[[],[],[]],left
        print("PASS: the window removes the robot with its containers, volumes and network")
        quit()
      except BaseException:
        tell();raise
