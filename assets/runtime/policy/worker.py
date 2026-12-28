"""Keeps the folders of all conversations and carries files in and out. No program of a person ever runs here."""
import base64
from collections import defaultdict
import json
import os
from pathlib import Path
import re
import secrets
import socketserver
import stat
import threading
import time

LINK=Path("/run/lab-work")
WORK=Path("/workspace")
SOCK=LINK/"command.sock"
SPACES,PEOPLE,SHARES,SYSTEM=(WORK/(".labtwin-"+name) for name in ("spaces","people","shares","system"))
PERSON=20000  # Owns the files in every desk. Each desk is only given its own folders.
BRAIN=19999  # The group of the brain in a desk.
ROBOT=10000
ARM="-arm64" if os.uname().machine=="aarch64" else ""  # What `sudo` has added only runs on the kind of machine it was made for.
MOST=30*1024*1024  # Of one transfer. Feishu takes no larger file from a robot.
WHOLE=110*1024*1024  # A large file comes in several transfers.
LOCKS=defaultdict(threading.Lock)
SLOTS=threading.BoundedSemaphore(4)  # Transfers that are in memory at the same time.


def folder(path,mode,uid=0,gid=0):
    """What it lies in belongs to root, so nobody else can have put a link in its place."""
    path.mkdir(mode=0o700,exist_ok=True)
    if not stat.S_ISDIR(path.lstat().st_mode):raise ValueError("not a folder")
    os.chown(path,uid,gid,follow_symlinks=False)
    os.chmod(path,mode)
    return path


def initialize():
    folder(LINK,0o750,0,ROBOT)
    folder(WORK,0o711)
    folder(SPACES,0o711)
    folder(PEOPLE,0o711)
    folder(SHARES,0o700)
    folder(SYSTEM,0o700)
    folder(SYSTEM/("home"+ARM),0o700)
    state=folder(SYSTEM/("state"+ARM),0o700)
    folder(state/"objects",0o700)
    os.close(os.open(state/"lock",os.O_CREAT|os.O_NOFOLLOW|os.O_NONBLOCK|os.O_RDWR,0o600))
    folder(LINK/(".labtwin-python"+ARM),0o755)
    folder(LINK/".labtwin-knowledge",0o755,ROBOT,ROBOT)  # The robot writes it, every desk reads it.


def key(value):
    if not isinstance(value,str) or not re.fullmatch(r"[a-f0-9]{64}",value):raise ValueError("bad key")
    return value


def hand_over(top):
    """Before 2.0 everybody had a number of their own. All of it belongs to the one person of the desk now, a link as a link."""
    for _,folders,files,at in os.fwalk(top,follow_symlinks=False):
        for name in (*folders,*files):os.chown(name,PERSON,PERSON,dir_fd=at,follow_symlinks=False)
    os.chown(top,PERSON,PERSON,follow_symlinks=False)


def space(scope):
    """The folder of one conversation, with the transcripts of its brain beside it."""
    outer=SPACES/key(scope)
    with LOCKS[scope]:
        if not outer.exists() or outer.lstat().st_gid!=PERSON:
            folder(outer,0o700)
            hand_over(folder(outer/"work",0o700))
            folder(outer,0o710,0,PERSON)  # Last. It says that the rest is done.
        folder(outer/"brain",0o770,0,BRAIN)  # The oldest folder had this number already, but no brain.
    return outer/"work"


def person(actor):
    """What the robot keeps about one person, in all their conversations."""
    return folder(PEOPLE/key(actor),0o700,PERSON,PERSON)


def transfer(task,top):
    """By descriptors from the folder on, so that nobody can lead it elsewhere by a link or a new name."""
    path=Path(task["file"])
    if path.is_relative_to("/workspace"):path=path.relative_to("/workspace")
    if path.is_absolute() or not path.parts or ".." in path.parts:raise ValueError("bad path")
    flags=os.O_NOFOLLOW|os.O_DIRECTORY|os.O_RDONLY
    fd=os.open(top,flags)
    try:
        for name in path.parts[:-1]:
            try:sub=os.open(name,flags,dir_fd=fd)
            except FileNotFoundError:
                if "put" not in task:raise
                os.mkdir(name,0o700,dir_fd=fd)
                os.chown(name,PERSON,PERSON,dir_fd=fd,follow_symlinks=False)
                sub=os.open(name,flags,dir_fd=fd)
            os.close(fd)
            fd=sub
        if "put" in task:
            data=base64.b64decode(task["put"],validate=True)
            more=task.get("more") is True
            how=os.O_APPEND|os.O_NONBLOCK if more else os.O_CREAT|os.O_EXCL
            with os.fdopen(os.open(path.name,how|os.O_NOFOLLOW|os.O_WRONLY,0o600,dir_fd=fd),"ab" if more else "wb") as file:
                info=os.fstat(file.fileno())
                if not stat.S_ISREG(info.st_mode) or info.st_size+len(data)>WHOLE:return {"error":"size"}
                file.write(data)
                os.fchown(file.fileno(),PERSON,PERSON)
            return {"file":str(path)}
        with os.fdopen(os.open(path.name,os.O_RDONLY|os.O_NONBLOCK|os.O_NOFOLLOW,dir_fd=fd),"rb") as file:
            info=os.fstat(file.fileno())
            if not stat.S_ISREG(info.st_mode):return {"error":"missing"}
            if info.st_size>MOST:return {"error":"size"}
            return {"data":base64.b64encode(file.read(MOST)).decode()}
    finally:os.close(fd)


def share(data):
    """Nobody can list what is shared. Whoever is given the code gets a copy."""
    now=time.time()
    kept=[p for p in SHARES.iterdir() if now-p.stat().st_mtime<=86400 or p.unlink(missing_ok=True)]
    if len(kept)>=128:return {"error":"full"}
    token=secrets.token_hex(16)
    (SHARES/token).write_bytes(base64.b64decode(data))
    return {"token":token}


def shared(token):
    if not isinstance(token,str) or not re.fullmatch(r"[a-f0-9]{32}",token):raise FileNotFoundError
    path=SHARES/token
    if time.time()-path.stat().st_mtime>86400:raise FileNotFoundError
    return base64.b64encode(path.read_bytes()).decode()


def request(task):
    if task.get("prepare"):
        space(task["scope"])
        person(task["actor"])
        return {"ok":True}
    top=person(task["person"]) if "person" in task else space(task["scope"])
    with SLOTS:
        if "token" in task:task={**task,"put":shared(task["token"])}
        result=transfer(task,top)
        return share(result["data"]) if task.get("share") and "data" in result else result


class Job(socketserver.StreamRequestHandler):
    def handle(self):
        self.request.settimeout(60)
        try:result=request(json.loads(self.rfile.readline(2*MOST)))
        except FileNotFoundError:result={"error":"missing"}
        except FileExistsError:result={"error":"exists"}
        except Exception:result={"error":"refused"}
        self.wfile.write((json.dumps(result)+"\n").encode())


class Server(socketserver.ThreadingMixIn,socketserver.UnixStreamServer):
    daemon_threads=True
    request_queue_size=128  # Many people can write at the same moment.


def main():
    os.umask(0o077)
    initialize()
    SOCK.unlink(missing_ok=True)
    with Server(str(SOCK),Job) as server:
        os.chown(SOCK,0,ROBOT)
        os.chmod(SOCK,0o660)
        print("LABRELAY_WORK_READY",flush=True)
        server.serve_forever()


if __name__=="__main__":main()
