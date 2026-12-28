"""Entry point for one root job. The only protocol is a single JSON stdin/stdout frame, and on stderr the output so far."""
import base64
import fcntl
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time
sys.path.insert(0,str(Path(__file__).parent))
import layer

WORK=Path("/workspace")
HOME=Path("/root")
SERVICE=Path("/.labtwin-source")
LIMIT=64*1024
SO_FAR=4000  # Characters of a running script that are shown on the way, as for one on the PC (machine.rs).
SOURCE_LIMIT=12*1024*1024


SHARED=Path("/.labtwin-python")
PRIVATE=Path("/root/.labtwin-legacy")


def read_only(path):
    # From the kernel's own list. What translates Intel programs for an ARM chip may leave this out of statvfs.
    with open("/proc/self/mountinfo") as rows:
        return any(row[4]==str(path) and "ro" in row[5].split(",") for row in map(str.split,rows))


def repair_launchers(venv):
    for script in (venv/"bin").iterdir():
        if script.is_symlink() or not script.is_file():continue
        with script.open("rb") as stream:head=stream.readline(4096)
        if head.startswith(b"#!/workspace/.labtwin-spaces/") and b"/work/.venv/bin/" in head:
            content=script.read_bytes()
            script.write_bytes(b"#!"+os.fsencode(venv)+b"/bin/"+content.split(b"/work/.venv/bin/",1)[1])


def keep_private_venv(legacy):
    # r7 created venv trees with a private umask. Never copy these into
    # the public site-packages tree or relax permissions on existing files.
    if PRIVATE.exists() or legacy.is_symlink() or not (legacy/"pyvenv.cfg").is_file():return
    if not (legacy/"bin/python").is_file():return
    with tempfile.TemporaryDirectory(dir=HOME) as tmp:
        copy=Path(tmp)/"venv"
        shutil.copytree(legacy,copy,symlinks=True)
        copy.rename(PRIVATE)
    repair_launchers(PRIVATE)


def initialize(owner):
    # The owner's pip environment is writable in the owner's DM only. Other
    # sessions may import it after their own packages without changing it.
    HOME.mkdir(parents=True,exist_ok=True)
    (HOME/"tmp").mkdir(exist_ok=True)
    legacy=WORK/".venv"
    venv=SHARED if owner else legacy
    if owner:keep_private_venv(legacy)
    if not (venv/"bin/python").is_file() or not (venv/"pyvenv.cfg").is_file():
        venv.parent.mkdir(parents=True,exist_ok=True)
        subprocess.run(["/usr/local/bin/python3","-IB","-m","venv",str(venv)],
            timeout=90,check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,
            env={"HOME":str(HOME),"PATH":"/usr/local/bin:/usr/bin:/bin","PIP_NO_INDEX":"1"})
    repair_launchers(venv)
    for site in venv.glob("lib/python*/site-packages"):
        # The user's pip packages should take precedence over the bundled ones.
        pth=site/"labtwin-science.pth"
        paths=[str((PRIVATE if owner else SHARED)/"lib"/site.parent.name/"site-packages")]
        paths.append("/opt/labtwin/science")
        pth.write_text("\n".join(paths)+"\n")
    if owner and not legacy.exists() and not legacy.is_symlink():legacy.symlink_to(venv)
    (HOME/".matplotlib").mkdir(exist_ok=True)
    return venv


def both_ends(output):
    """What a command has printed. The end says how it went, so of more than fits the middle is left out."""
    size=output.seek(0,2)
    output.seek(0)
    if size<=LIMIT:return output.read().decode("utf8","replace")
    first=output.read(LIMIT//4)
    output.seek(size-LIMIT*3//4)
    return first.decode("utf8","replace")+f"\n〔这里省略了约 {(size-LIMIT)//1024+1} KB。需要全部时让命令写进工作文件〕\n"+output.read().decode("utf8","replace")


def ending(output):
    """The last that a running script has printed. The place in the file belongs to the script, so it is not moved."""
    most=4*SO_FAR
    return os.pread(output.fileno(),most,max(0,os.fstat(output.fileno()).st_size-most)).decode("utf8","replace")[-SO_FAR:]


def attend(proc,output,seconds,shows):
    """Whether it has ended in time. Meanwhile the PC hears once a second what is new, if it wants to."""
    until=time.monotonic()+seconds
    said=""
    while True:
        try:
            proc.wait(timeout=max(0,min(1,until-time.monotonic())))
            return True
        except subprocess.TimeoutExpired:
            if time.monotonic()>=until:return False
        if shows and (now:=ending(output))!=said:
            said=now
            sys.stderr.buffer.write(json.dumps({"shown":{"output":now}}).encode()+b"\n")
            sys.stderr.buffer.flush()


def execute(task,venv,ticket):
    command=task["command"]
    if not isinstance(command,str) or not command.strip() or len(command.encode())>256*1024 or "\0" in command:
        raise ValueError("Invalid shell input")
    username="root" if os.geteuid()==0 else "member"
    env={"HOME":str(HOME),"USER":username,"LOGNAME":username,"SHELL":"/bin/bash","TZ":os.environ.get("TZ",""),
         "LANG":"C.UTF-8","LC_ALL":"C.UTF-8","TERM":"dumb","DEBIAN_FRONTEND":"noninteractive",
         "PATH":f"{venv}/bin:{HOME}/.local/bin:{PRIVATE if username=='root' else SHARED}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/opt/hermes/.venv/bin",
         "LABTWIN_WORKSPACE":str(WORK),"LABTWIN_REQUEST":str(ticket),
         "LABTWIN_HERMES_ADMIN":"1" if SERVICE.is_mount() else "0",
         "VIRTUAL_ENV":str(venv),"PYTHONUNBUFFERED":"1","PYTHONDONTWRITEBYTECODE":"1",
         "PIP_DISABLE_PIP_VERSION_CHECK":"1","MPLBACKEND":"Agg","MPLCONFIGDIR":str(HOME/".matplotlib"),"TMPDIR":str(HOME/"tmp"),
         "OPENBLAS_NUM_THREADS":"1","OMP_NUM_THREADS":"1"}
    results=WORK/("output-"+secrets.token_hex(8))
    results.mkdir(mode=0o700)
    env["LABTWIN_OUTPUT_DIR"]=str(results)
    # Keep user-edited rc files. The old four-line generated default is not
    # a personal choice. A job-local style or rc_context takes precedence.
    config=HOME/".matplotlib/matplotlibrc"
    legacy=b"font.family : Noto Sans SC, DejaVu Sans\naxes.unicode_minus : True\nfigure.dpi : 125\nsavefig.dpi : 160\n"
    if not config.exists() or (config.is_file() and not config.is_symlink() and
                               config.stat().st_size==len(legacy) and config.read_bytes()==legacy):
        env["MATPLOTLIBRC"]="/opt/labtwin/science/labtwin.mplstyle"
    with tempfile.TemporaryFile() as output,tempfile.TemporaryFile() as script:
        script.write(command.encode())
        script.seek(0)
        proc=subprocess.Popen(["/bin/bash","--noprofile","--norc","-s"],stdin=script,
            stdout=output,stderr=subprocess.STDOUT,cwd=WORK,env=env,start_new_session=True)
        try:expired=not attend(proc,output,max(1,min(int(task.get("timeout",180)),3600)),task.get("shows"))
        finally:
            try:os.killpg(proc.pid,signal.SIGKILL)
            except ProcessLookupError:pass
            proc.wait()
        said=both_ends(output)
    result={"status":proc.returncode,"output":said,"timed_out":expired,"uid":os.geteuid()}
    if not expired and proc.returncode==0 and results.is_dir() and not results.is_symlink():
        files=[]
        for p in results.iterdir():
            if not p.name.startswith(".") and not p.is_symlink() and p.is_file():files.append(str(p))
            if len(files)>8:break
        if files:result["artifacts"]=sorted(files)[:8]
        if len(files)>8:result["artifact_warning"]="一次最多交付 8 份文件，请合并其余文件。"
    try:results.rmdir()
    except OSError:pass
    return result


def pack_source(changes):
    payload={}
    size=0
    for path,item in changes.tree.items():
        if not layer.eligible_source(path):continue
        if path in changes.conflicts:raise ValueError("请先处理 Hermes 源码冲突。")
        if item["kind"] not in ("file","missing"):raise ValueError("正式源码必须是普通 Python 文件。")
        record={}
        for key in ("origin","hash"):
            if key not in item:continue
            with layer.regular(changes.blob(item[key])) as stream:body=stream.read(layer.MAX_TEXT+1)
            size+=len(body)
            if len(body)>layer.MAX_TEXT or size>SOURCE_LIMIT:raise ValueError("待启用的源码过大。")
            if layer.digest(body)!=item[key]:raise ValueError("源码校验未通过。")
            if key=="hash":
                proc=subprocess.run(["/usr/local/bin/python3","-IBS","-c",
                    "import sys; compile(sys.stdin.buffer.read(),'<module>','exec')"],
                    input=body,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=15)
                if proc.returncode:raise ValueError("Python 语法检查失败："+path)
            record[key]=base64.b64encode(body).decode()
        if item["base"]!="missing" and "origin" not in record:raise ValueError("找不到源码原版："+path)
        if record.get("origin")!=record.get("hash"):payload[path]=record
    return payload


def service_action(changes,ticket,result):
    names=sorted(path for path in changes.tree if layer.eligible_source(path))
    result["hermes"]={"local_edits":len(names),"can_apply":SERVICE.is_mount()}
    if not ticket.is_file():return
    with layer.regular(ticket) as request:action=request.read(128).decode().strip()
    if action=="status":
        result["output"]+="\n运行环境 "+changes.release+" · 容器 root\n本地 Hermes 修改 "+str(len(names))+" 个"
        if names:result["output"]+="\n"+"\n".join(names[:80])
        if changes.conflicts:result["output"]+="\n仍有冲突，修改并核对对应文件后重新应用。"
        return
    if not SERVICE.is_mount():raise ValueError("当前环境只能修改自己的 Hermes。")
    if action not in ("apply","rollback","reload"):raise ValueError("未知的源码操作。")
    if result["status"] or result["timed_out"]:raise ValueError("本轮未成功，未更改正式源码。")
    if action=="reload":
        layer.write_json(SERVICE/"reload.json",{"owner":os.environ["LABTWIN_OWNER_KEY"],
            "token":secrets.token_hex(16)},0o644)
        result["output"]+="已排队重新载入 Hermes，当前连接会短暂中断。恢复后发送 !hermes status 核对。"
        return
    source=pack_source(changes) if action=="apply" else {}
    active=SERVICE/"active.json"
    if active.exists():layer.write_json(SERVICE/"previous.json",layer.read_json(active),0o644)
    revision=secrets.token_hex(12)
    layer.write_json(active,{"revision":revision,"owner":os.environ["LABTWIN_OWNER_KEY"],"release":changes.release,"files":source},0o644)
    result["hermes"].update(revision=revision,staged=len(source))
    result["output"]+="\n已保存 "+str(len(source))+" 个正式源码改动。下次启动生效，Owner 级成员可发送 !hermes reload 立即载入。"


def run(task):
    global HOME
    if os.geteuid()!=0 or not all(p.is_mount() for p in (WORK,layer.STATE,SHARED)):
        raise RuntimeError("Missing private mounts")
    uid=int(os.environ["LABTWIN_JOB_UID"])
    owner=uid==0
    if owner:
        if not (HOME.is_mount() and SERVICE.is_mount() and
                layer.HEX.fullmatch(os.environ.get("LABTWIN_OWNER_KEY",""))):raise PermissionError
    elif not (20000<=uid<=59999 and not SERVICE.is_mount() and
              all(map(read_only,(SHARED,layer.STATE)))):
        raise PermissionError
    os.umask(0o022)
    changes=layer.Changes(readonly=not owner)
    changes.restore()
    if not owner:
        changes.db.close()
        if changes.shadow is not None:shutil.rmtree(changes.shadow)
        os.setgroups([])
        os.setresgid(uid,uid,uid)
        os.setresuid(uid,uid,uid)
        if os.getresuid()!=(uid,uid,uid) or os.getgroups():raise PermissionError
        os.umask(0o077)
        HOME=WORK/".home"
        with (WORK/".setup.lock").open("a") as gate:
            fcntl.flock(gate.fileno(),fcntl.LOCK_EX)
            venv=initialize(False)
        result=execute(task,venv,Path("/dev/null"))
        result["hermes"]={"can_apply":False}
        return result
    with changes.alone():venv=initialize(True)
    before=layer.catalog()
    ticket=Path("/tmp")/("lt-action-"+secrets.token_hex(12))
    result=execute(task,venv,ticket)
    try:
        changed=changes.save(before)
        result["persistent"]=True
        result["system_changes"]=len(changed)
        if changes.conflicts:
            result["conflicts"]=list(changes.conflicts)[:24]
            result["output"]+="\n公共镜像与个人修改有冲突，已保留个人版和升级前的记录。请核对："+", ".join(result["conflicts"])
        try:
            with changes.alone():service_action(changes,ticket,result)
        except (ValueError, OSError, subprocess.SubprocessError) as exc:
            result["status"]=1
            result["output"]+="\n未启用正式源码。"+str(exc)[:240]
    except Exception as exc:
        result.update(persistent=False,status=1)
        result["output"]+="\n系统改动未完整保存，原快照保留。请检查工作卷和磁盘空间。"+type(exc).__name__
    result["output"]=result["output"][:LIMIT+1024]
    return result


if __name__=="__main__":
    os.umask(0o022)
    try:
        result=run(json.loads(sys.stdin.buffer.readline(2_000_001)))
    except Exception as exc:
        result={"error":"启动独立计算环境失败，已保留已有数据。"+type(exc).__name__}
    print(json.dumps(result,ensure_ascii=True,separators=(",",":")),flush=True)
