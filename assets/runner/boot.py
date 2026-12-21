"""Boot the pinned Hermes gateway with an optional owner-published Python patch.

Runs before the vendor's normal UID drop. Only regular Python source paths
inside the gateway image can be replaced. Never import or run a patch as root.
The activation volume is read-only here. Failed upgrades keep its data intact.
"""
import base64
import json
import os
from pathlib import Path
import re
import signal
import stat
import subprocess
import sys
import time
sys.path.insert(0,str(Path(__file__).parent))
import layer

ENTRY="/opt/hermes/docker/entrypoint-dispatch.sh"
GATEWAY=["/opt/hermes/.venv/bin/python","/opt/lab/policy/guard.py"]
PUBLISHED=Path("/run/lab-work/.labtwin-hermes")
LEDGER=Path("/var/lib/labtwin-source.json")
STATE=Path("/run/labtwin")
OWNER=os.environ.get("LABTWIN_OWNER_KEY","")
STOP=False


def notice(state,count=0,revision=""):
    layer.write_json(STATE/"gateway-status.json",dict(state=state,count=count,revision=revision),0o644)


def safe_path(path):
    if not layer.eligible_source(path) or not layer.valid(path):
        raise ValueError("Not a Hermes module")
    if layer.check_parents(path):
        try:mode=os.lstat(path).st_mode
        except FileNotFoundError:return
        if not stat.S_ISREG(mode):raise ValueError("Invalid module target")


def read_source(record,name):
    if name not in record:return None
    data=base64.b64decode(record[name],validate=True)
    if len(data)>layer.MAX_TEXT or b"\0" in data:raise ValueError("Invalid Python file")
    return data


def desired(stock):
    if not layer.HEX.fullmatch(OWNER):return {},""
    try:release=layer.read_json(PUBLISHED/"active.json",20*1024*1024)
    except FileNotFoundError:return {},""
    if release.get("owner")!=OWNER:raise ValueError("Owner pin mismatch")
    revision=release["revision"]
    if not re.fullmatch("[a-f0-9]{24}",revision):raise ValueError("Missing revision")
    changes={}
    for path,record in release["files"].items():
        safe_path(path)
        origin,local=read_source(record,"origin"),read_source(record,"hash")
        fingerprint,upstream=layer.origin(stock,path)
        if fingerprint!="missing" and upstream is None:raise ValueError("Unknown original")
        if upstream!=origin and local!=upstream:
            local=layer.merge_text(origin,local,upstream)
            if local is None:raise ValueError("Conflicting upstream edit")
        if local!=upstream:changes[path]=local
    return changes,revision


def materialize(stock,changes):
    # On docker restart the writable layer still exists. On recreate it is
    # empty. Restore any old files not present in the new approved revision.
    try:previous=layer.read_json(LEDGER)
    except FileNotFoundError:previous=[]
    paths=set(previous)|set(changes)
    if not paths:return
    plan={}
    for path in paths:
        safe_path(path)
        original,body=layer.origin(stock,path)
        if original!="missing" and body is None:raise ValueError("Missing stock source")
        plan[path]=changes.get(path,body)
    layer.write_json(LEDGER,sorted(paths))
    for path,data in plan.items():
        if data is None:
            Path(path).unlink(missing_ok=True)
        else:
            layer.check_parents(path,True)
            layer.atomic(Path(path),data,0o644)
    layer.write_json(LEDGER,sorted(changes))


def ticket():
    if not layer.HEX.fullmatch(OWNER):return None
    try:
        req=layer.read_json(PUBLISHED/"reload.json",1024)
        if req.get("owner")==OWNER and re.fullmatch("[a-f0-9]{32}",req["token"]):return req["token"]
    except (ValueError,OSError,KeyError,TypeError):pass
    return None


def terminate(child):
    if child.poll() is not None:return
    child.terminate()
    try:child.wait(42)
    except subprocess.TimeoutExpired:
        try:os.killpg(child.pid,signal.SIGKILL)
        except ProcessLookupError:pass
        child.wait()


def stop(*_):
    global STOP
    STOP=True


def has_connected(started):
    try:
        path=Path("/opt/data/.labrelay-link.json")
        value=layer.read_json(path,8192)
        return (value.get("container")==os.getenv("HOSTNAME") and
                value.get("state")=="connected" and path.stat().st_mtime>=started-1)
    except (OSError,ValueError,TypeError,AttributeError):return False


def gateway():
    os.umask(0o022)
    signal.signal(signal.SIGTERM,stop)
    signal.signal(signal.SIGINT,stop)
    STATE.mkdir(exist_ok=True,mode=0o755)
    stock=layer.stock()
    seen=ticket()
    restore=False
    while not STOP:
        if restore:
            changes,revision={},""
            materialize(stock,{})
            state="自定义启动失败，已回退至公共源码"
            print("LABTWIN_STOCK_RECOVERY",flush=True)
        else:
            try:
                changes,revision=desired(stock)
                materialize(stock,changes)
                state="已加载所有者源码" if changes else "公共源码"
            except Exception:
                changes,revision={},""
                materialize(stock,{})
                state="源码合并或校验失败，保留本地修改并使用公共源码"
                print("LABTWIN_SOURCE_CONFLICT",flush=True)
        notice(state,len(changes),revision)
        # Suppress old .pyc even for same-length edits and quick reloads.
        env=dict(os.environ,PYTHONPYCACHEPREFIX="/tmp/labtwin-pyc-"+str(time.time_ns()))
        if changes:env["LABTWIN_CUSTOM_HERMES"]="1"
        started=time.time()
        deadline=time.monotonic()+150
        waiting=bool(changes)
        child=subprocess.Popen([ENTRY,*GATEWAY],env=env,start_new_session=True)
        restart=False
        try:
            while not STOP and child.poll() is None:
                time.sleep(.6)
                if waiting and has_connected(started):waiting=False
                if waiting and time.monotonic()>=deadline:break
                latest=ticket()
                if latest and latest!=seen:
                    seen=latest
                    # Give the adapter time to deliver the command receipt.
                    for _ in range(12):
                        if STOP:break
                        time.sleep(.25)
                    restart=True
                    break
        finally:terminate(child)
        if STOP:return 0
        if restart:
            restore=False
            continue
        if changes:
            restore=True
            continue
        return child.returncode or 0
    return 0


if __name__=="__main__":
    if os.geteuid()!=0 or sys.argv[1:]!=GATEWAY:
        os.execv(ENTRY,[ENTRY,*sys.argv[1:]])
    raise SystemExit(gateway())
