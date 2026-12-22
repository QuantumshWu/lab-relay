"""Trusted allocator and file broker. Shell programs never run in this service."""
import base64
import json
import os
from pathlib import Path
import re
import secrets
import socket
import socketserver
import stat
import threading
import time

LINK = Path("/run/lab-work")
WORK = Path("/workspace")
SOCK = LINK / "command.sock"
slots = threading.BoundedSemaphore(4)
BOOK = threading.Lock()
SPACES = WORK / ".labtwin-spaces"
SHARES = WORK / ".labtwin-shares"
SYSTEM = WORK / ".labtwin-system"
SERVICE = LINK / ".labtwin-hermes"
MAX_FILE = 16*1024*1024
MAX_WHOLE = 110*1024*1024  # A large file arrives in parts of MAX_FILE.
UID_MIN,UID_MAX = 20000,59999
NEXT = UID_MIN


def _managed_dir(path,mode,group=0):
    """Only called on immediate children of a root-controlled directory."""
    try:path.mkdir(mode=0o700)
    except FileExistsError:pass
    info=path.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid!=0:raise ValueError("unmanaged directory")
    os.chown(path,0,group)
    os.chmod(path,mode)


def _initialize():
    global NEXT
    # Only fixed subdirectories are mounted in the disposable runners. The
    # workspace ledger and controller socket are never visible to shell jobs.
    os.chown(LINK,0,10000)
    os.chmod(LINK,0o770)
    os.chown(WORK,0,0)
    os.chmod(WORK,0o711)
    _managed_dir(SPACES,0o711)
    _managed_dir(SHARES,0o700)
    _managed_dir(SYSTEM,0o700)
    for name,mode in (("state",0o700),("home",0o700)):
        _managed_dir(SYSTEM/name,mode)
    _managed_dir(LINK/".labtwin-python",0o755)
    state=SYSTEM/"state"
    _managed_dir(state/"objects",0o700)
    fd=os.open(state/"lock",os.O_CREAT|os.O_NOFOLLOW|os.O_NONBLOCK|os.O_RDWR,0o600)
    os.close(fd)
    _managed_dir(SERVICE,0o700)
    # Keep legacy files in place in case the original image is restored.
    # The old worker ran as 10000:10000. It keeps access to its own files,
    # while new UIDs cannot reach them, even by guessing the old pathname.
    for item in WORK.iterdir():
        if item in (SPACES,SHARES,SYSTEM):continue
        mode=item.lstat().st_mode
        if not stat.S_ISLNK(mode) and mode&0o007:
            os.chmod(item,stat.S_IMODE(mode)&~0o007,follow_symlinks=False)
    assigned=set()
    for folder in SPACES.iterdir():
        entry=folder.lstat()
        if (not re.fullmatch(r"[a-f0-9]{64}",folder.name) or not stat.S_ISDIR(entry.st_mode)
                or entry.st_uid!=0 or not UID_MIN<=entry.st_gid<=UID_MAX or entry.st_gid in assigned):
            raise ValueError("Invalid workspace owner table")
        assigned.add(entry.st_gid)
    NEXT=max(assigned,default=UID_MIN-1)+1


def _space(scope):
    global NEXT
    if not isinstance(scope,str) or not re.fullmatch(r"[a-f0-9]{64}",scope):raise ValueError
    with BOOK:
        outer=SPACES/scope
        if not outer.exists():
            if NEXT>UID_MAX:raise ValueError("No more workspace IDs")
            uid=NEXT
            NEXT+=1
            _managed_dir(outer,0o710,uid)
        uid=outer.lstat().st_gid
        # The root-owned parent is not writable by its occupant, so even
        # chmod 777 on a file or its entire working tree cannot open it up.
        if not UID_MIN<=uid<=UID_MAX:raise ValueError
        directory=outer/"work"
        if not directory.exists():
            directory.mkdir(mode=0o700)
            os.chown(directory,uid,uid)
        info=directory.lstat()
        if not stat.S_ISDIR(info.st_mode):raise ValueError
        if info.st_uid!=uid:os.chown(directory,uid,uid,follow_symlinks=False)
        return directory,uid


def transfer(task,directory,uid):
    # Walk from an already allocated root using descriptors. A concurrent
    # rename or link cannot redirect a transfer into another user's tree.
    path=Path(task["file"])
    if path.is_relative_to("/workspace"):path=path.relative_to("/workspace")
    if path.is_absolute() or not path.parts or ".." in path.parts:raise ValueError
    flags=os.O_NOFOLLOW|os.O_DIRECTORY|os.O_RDONLY
    fd=os.open(directory,flags)
    try:
        for name in path.parts[:-1]:
            try:sub=os.open(name,flags,dir_fd=fd)
            except FileNotFoundError:
                if "put" not in task:raise
                os.mkdir(name,0o700,dir_fd=fd)
                os.chown(name,uid,uid,dir_fd=fd,follow_symlinks=False)
                sub=os.open(name,flags,dir_fd=fd)
            os.close(fd)
            fd=sub
        if "put" in task:
            data=base64.b64decode(task["put"],validate=True)
            if len(data)>MAX_FILE:raise ValueError
            more=task.get("more") is True
            how=os.O_APPEND|os.O_NONBLOCK if more else os.O_CREAT|os.O_EXCL
            out=os.open(path.name,how|os.O_NOFOLLOW|os.O_WRONLY,0o600,dir_fd=fd)
            with os.fdopen(out,"ab" if more else "wb") as file:
                info=os.fstat(file.fileno())
                if not stat.S_ISREG(info.st_mode) or info.st_uid not in (0,uid) or info.st_size+len(data)>MAX_WHOLE:raise ValueError
                file.write(data)
                os.fchown(file.fileno(),uid,uid)
            return {"file":str(Path("/workspace")/path),"bytes":len(data)}
        inp=os.open(path.name,os.O_RDONLY|os.O_NONBLOCK|os.O_NOFOLLOW,dir_fd=fd)
        with os.fdopen(inp,"rb") as file:
            if not stat.S_ISREG(os.fstat(file.fileno()).st_mode):raise ValueError
            data=file.read(MAX_FILE+1)
        if len(data)>MAX_FILE:return {"error":"size"}
        return {"data":base64.b64encode(data).decode()}
    finally:os.close(fd)


def _share(value):
    # Expose no directory of files. A user must deliberately give the
    # unguessable receipt to the other user, who gets a separate copy.
    data=base64.b64decode(value,validate=True)
    if len(data)>MAX_FILE:raise ValueError
    with BOOK:
        now=time.time()
        count=0
        for entry in SHARES.iterdir():
            if now-entry.stat().st_mtime>86400:entry.unlink()
            else:count+=1
        if count>=128:return {"error":"Too many shares. Wait for old receipts to expire."}
        token=secrets.token_hex(16)
        with (SHARES/token).open("xb") as f:f.write(data)
    return {"token":token,"bytes":len(data),"expires_in":86400}


def _request(task):
    task=dict(task)
    directory,uid=_space(task.pop("scope"))
    share=task.pop("share",False)
    token=task.pop("token",None)
    if share or token is not None:
        if "file" not in task or "put" in task or (share and token is not None):raise ValueError
        if token is not None:
            if not isinstance(token,str) or not re.fullmatch(r"[a-f0-9]{32}",token):raise ValueError
            with (SHARES/token).open("rb") as f:
                if time.time()-os.fstat(f.fileno()).st_mtime>86400:raise ValueError
                task["put"]=base64.b64encode(f.read(MAX_FILE+1)).decode()
    if task.get("prepare") is True and set(task)=={"prepare"}:
        return {"uid":uid}
    if "file" not in task or "command" in task:raise ValueError
    result=transfer(task,directory,uid)
    if share and "data" in result:return _share(result["data"])
    return result


class Job(socketserver.StreamRequestHandler):
    def handle(self):
        self.request.settimeout(15)
        try:
            task = json.loads(self.rfile.readline(24 * 1024 * 1024))
            if not slots.acquire(timeout=10):
                result = {"error": "Workspace busy. Retry after the running jobs finish."}
            else:
                try:
                    result = _request(task)
                finally:
                    slots.release()
        except Exception:
            result = {"error": "The work container could not execute this request."}
        self.wfile.write((json.dumps(result, ensure_ascii=False)+"\n").encode())


class Server(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True


def main():
    os.umask(0o077)
    _initialize()
    SOCK.unlink(missing_ok=True)
    with Server(str(SOCK), Job) as server:
        os.chown(SOCK,0,10000)
        os.chmod(SOCK,0o660)
        os.chmod(LINK,0o750)
        print("LABRELAY_WORK_READY", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
