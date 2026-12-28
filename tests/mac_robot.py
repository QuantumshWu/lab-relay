"""A robot on its whole way on a Mac: the window makes it and starts it in a real Linux engine, and somebody gets an answer from the desk of their conversation.
python3 -B tests/mac_robot.py <LabTwin.app> <folder for the pictures> <folder with codex>
Made up are Feishu, which runs in a container beside the robot (made_up_feishu.py), and the model behind the real Codex (scripted.py). tests/mac_docker.sh starts this.
"""
import hashlib,json,os,re,shutil,subprocess,sys,time,urllib.request
from pathlib import Path
import scripted

HERE,HOME=Path(__file__).resolve().parent,Path.home()
ROBOTS=HOME/"Library/Application Support/LabTwin/robots"
DOCKER=["/Applications/Docker.app/Contents/Resources/bin/docker","--host",f"unix://{HOME}/.docker/run/docker.sock"]
IMAGE=os.getenv("LABTWIN_TRIAL_IMAGE") or re.search(r"image: (\S+)",(HERE.parent/"assets/runtime/compose.yaml").read_text("utf8"))[1]
FEISHU="lt-t-feishu"

# --- The window. mac_update.py uses these too. ---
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
    if "稍后点「刷新」再看" in tree:click("刷新")
    return all(w in tree for w in words)
def click(text):
    said=look("click",text);print("  "+said,flush=True)
    if not said.startswith("clicked"):shot("failed");raise AssertionError(look("tree")[:5000])
def opened():
    # As the Finder does it: next to nothing in the environment.
    subprocess.run(["open",str(APP)],check=True,env=dict({k:os.environ[k] for k in ("HOME","USER","LOGNAME","TMPDIR")},SHELL="/bin/zsh",PATH="/usr/bin:/bin:/usr/sbin:/sbin"))
    until("The page",lambda:any(map(seen,("管理","正在更新机器人"))),90)
def quit():
    look("key","q","command")
    until("The closed window",lambda:not subprocess.run(["pgrep","-x","LabTwin"],capture_output=True).stdout,60)

# --- The robot ---
def docker(*args):
    r=subprocess.run([*DOCKER,*args],capture_output=True,text=True,encoding="utf8",errors="replace",timeout=300);return (r.stdout+(r.stderr if r.returncode or args[0]=="logs" else "")).strip()
# The window knows only the two addresses of Feishu. Its lines end at \n, so the last one is a comment to it. For the robot a line ends at \r too,
# and it takes the last address.
APP_LINES="\nFEISHU_APP_ID=cli_madeup\nFEISHU_APP_SECRET=not-a-secret\nFEISHU_ALLOWED_USERS=ou_anna\nFEISHU_DOMAIN=feishu\n# The trial\rFEISHU_DOMAIN=http://feishu:8790\n"
def bind(root):
    """In the place of the scan with a phone. The made-up Feishu comes into the network of the robot."""
    owner=hashlib.sha256(b"LabTwin-owner-v1\0cli_madeup\0ou_anna").hexdigest();project="labrelay-"+root.name;net=project+"_default"
    with (root/"state/.env").open("a",newline="\n") as env:env.write(APP_LINES)
    (root/".labtwin-owner").write_text(owner);(root/"access").mkdir(exist_ok=True)
    (root/"access/members.json").write_text(json.dumps(dict(users=[],groups=[],operators=[],admins=[],blocked=[],tenant="",sandbox=False,computer=True,issuer=owner)))
    docker("network","create","--label","com.docker.compose.project="+project,"--label","com.docker.compose.network=default",net)
    print(docker("run","-d","--rm","--pull","never","--name",FEISHU,"--network",net,"--network-alias","feishu","-p","127.0.0.1:8790:8790","-v",f"{HERE}:/tests:ro","--entrypoint","python3",IMAGE,"-uB","/tests/made_up_feishu.py","8790"),flush=True)
    return project
def linked(root):
    """The desktop program serves the robot, and the robot has its long connection to Feishu."""
    link=root/"state/.labrelay-link.json";return (root/"model.ready").is_file() and link.is_file() and '"connected"' in link.read_text()
def feishu(what,**body):
    with urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:8790/trial/"+what,json.dumps(body).encode() if body else None,{"Content-Type":"application/json"}),timeout=60) as r:return json.load(r)
def answer(mid):
    """The card under a message, as soon as it is finished."""
    for m in feishu("state")["messages"]:
        if m.get("parent_id")==mid and m["msg_type"]=="interactive" and json.loads(m["body"]["content"])["config"].get("streaming_mode") is False:return m["body"]["content"]
def ask(model):
    # The Linux of GitHub's Mac is a virtual machine in another one, where a program crashes now and then, also with nothing of LabTwin in it.
    # The robot has to come back by itself then, so the question may be asked again.
    for n in range(3):
        start=time.monotonic();mid=feishu("say",who="ou_anna",chat="oc_anna",text='!!tool Bash {"command":"echo $((6*7)) $(id -un) $(uname -s)"}\n!!say 做完了。')["id"]
        said=until("An answer",lambda:answer(mid),900)
        if "做完了。" in said and any("42 person Linux" in q["raw"] for q in model.asked):return time.monotonic()-start
        print(f"  no good answer: {said[:600]}",flush=True)
    raise AssertionError("Three questions without a good answer")


def main():
    with scripted.Model() as model:
        lines={k:v for k,v in model.env().items() if "PROXY" not in k}|{"PATH":f"{TOOLS}:{Path(shutil.which('node')).parent}:$PATH"}
        with (HOME/".zshrc").open("a") as rc:rc.write("\n"+"".join(f'export {k}="{v}"\n' for k,v in lines.items()))
        opened();print(look("deny"));click("机器人模型");click("Codex");click("保存")
        subprocess.run(["pbcopy"],input="机器人名称：测试助手",text=True,check=True,env=dict(os.environ,LANG="en_US.UTF-8"));click("对话");look("key","v","command");shot("11-before")
        start=time.monotonic();click("部署");busy=0
        def made():
            # Docker is slow here, and the window tells a person to wait a little and go on.
            nonlocal busy
            tree=look("tree")
            if (now:=tree.count("请稍等一会儿再试"))>busy:busy=now;time.sleep(30);click("续办")
            return "复用已有应用" in tree
        until("The choice of a Feishu app",made,4200);print(f"PASS: the window made a robot in {time.monotonic()-start:.0f} s",flush=True)
        shot("12-binding");click("稍后绑定");until("The saved robot",lambda:seen("续办"),40)
        root=next(p for p in ROBOTS.iterdir() if (p/"compose.yaml").is_file());project=bind(root)
        click("管理");until("The robot in the list",lambda:listed(root.name,"启动"),600);shot("13-stopped")
        start=time.monotonic();click("启动");until("The robot's connections",lambda:linked(root),1200);print(f"PASS: 启动 in the window, robot ready in {time.monotonic()-start:.0f} s",flush=True)
        time.sleep(8);shot("14-running");print(look("tree")[:2500]);quit()
        print(f"PASS: with the window closed, an answer from Codex and a command at the desk in {ask(model):.0f} s",flush=True)
        opened();click("管理");until("The running robot in the list",lambda:listed(root.name,"停止"),300);click("停止")
        until("The question before the stop",lambda:seen("停止期间不会回复"),120);shot("15-stop");click("停止")
        until("The end of the robot",lambda:not (root/"model.ready").exists() and not docker("ps","-q","--filter","label=com.docker.compose.project="+project) and not docker("ps","-q","--filter","label=io.labtwin.job="+project),600)
        print("PASS: 停止 in the window ends the robot and its desks");docker("rm","-f",FEISHU)
        until("The stopped robot in the list",lambda:listed(root.name,"启动"),300);click(next(re.search(r"删除机器人 [^|]*?"+re.escape(root.name),l)[0] for l in look("tree").splitlines() if "删除机器人" in l and root.name in l))
        until("The question before it is removed",lambda:seen("确认删除"),300);shot("16-remove");click("确认删除");until("The end of its files",lambda:not root.exists(),600);time.sleep(3);shot("17-removed")
        left=[docker(*words,"--filter","label=com.docker.compose.project="+project) for words in (["ps","-aq"],["volume","ls","-q"],["network","ls","-q"])];assert left==["","",""],left
        print("PASS: the window removes the robot with its containers, volumes and network");quit()


if __name__=="__main__":
    assert os.environ.get("GITHUB_ACTIONS")=="true","Only for a Mac that is thrown away afterwards."
    APP,OUT,TOOLS=(Path(p).resolve() for p in sys.argv[1:4])
    try:main()
    except BaseException:
        print(docker("ps","-a"));[print("== "+name+"\n"+docker("logs","--tail","60",name),flush=True) for name in docker("ps","-a","--format","{{.Names}}").split()];raise
