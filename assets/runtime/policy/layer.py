"""Keeps what an owner-level person has changed in the system of the desks (`sudo`), on a Docker volume.

A desk starts from the clean pinned image every time and gets these changes back, file by file. With a new image they are
merged. No tar extraction, command history replay or shell interpolation on restore.
"""
import base64
import contextlib
import errno
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import stat
import subprocess
import sys
import tempfile
import time
import zlib

STATE=Path("/.labtwin")
STOCK=Path("/opt/labrelay/stock.db")
MAX_TEXT=2*1024*1024
DPKG=("/var/lib/dpkg/status","/var/lib/apt/extended_states")
SKIP=("/proc","/sys","/dev","/run","/tmp","/var/tmp","/var/run","/var/lock","/var/log",
      "/var/cache/apt/archives","/workspace","/brain","/person","/knowledge","/references","/root","/.labtwin","/.labtwin-python",
      "/opt/data","/opt/hermes","/opt/labrelay","/opt/brains","/opt/labtwin/bin","/opt/labtwin/policy","/etc/hosts","/etc/hostname","/etc/resolv.conf",
      "/.dockerenv","/etc/mtab","/etc/machine-id","/var/lib/dpkg/status-old",
      "/var/lib/dpkg/available-old","/var/lib/dpkg/lock","/var/lib/dpkg/lock-frontend",
      "/var/lib/apt/lists/lock","/var/lib/apt/lists/partial")
ACCOUNTS=("/etc/passwd","/etc/group","/etc/shadow","/etc/gshadow")
HEX=re.compile("[a-f0-9]{64}")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def valid(path):
    return (isinstance(path,str) and len(path)>1 and path.startswith("/") and "\0" not in path
            and not any(p in ("",".","..") for p in path[1:].split("/"))
            and not any(path==p or path.startswith(p+"/") for p in SKIP))


def regular(path):
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):raise ValueError("Expected a regular file")
        return os.fdopen(fd,"rb")
    except BaseException:
        os.close(fd)
        raise


def catalog():
    # Use NUL delimiters even for filenames containing whitespace/newlines.
    # ctime + inode catch edits which preserve the original size and mtime.
    root=["/usr/bin/find","/","-xdev","("]
    for name in SKIP:
        root+=["-path",name,"-o"]
    root=root[:-1]+[")","-prune","-o","-mindepth","1","-printf",
                    r"%p\0%y %m %U %G %i %s %T@ %C@\0"]
    raw=subprocess.check_output(root,stderr=subprocess.DEVNULL,env={"LC_ALL":"C"}).split(b"\0")
    items={}
    for i in range(0,len(raw)-1,2):
        path=os.fsdecode(raw[i])
        val=raw[i+1]
        if val.startswith(b"d "):val=b" ".join(val.split(b" ",4)[:4])
        if val[:1] in (b"d",b"f",b"l"):items[path]=val
    return items


def index(image_version):
    """Build once, in a clean public image. Keep hashes and text for merging."""
    STOCK.unlink(missing_ok=True)
    db=sqlite3.connect(STOCK)
    db.executescript("""PRAGMA journal_mode=off;
        CREATE TABLE release(version TEXT);
        CREATE TABLE stock(path BLOB PRIMARY KEY,fingerprint TEXT,original BLOB) WITHOUT ROWID;""")
    db.execute("INSERT INTO release VALUES(?)",(image_version,))
    count=0
    for path,value in catalog().items():
        kind=value[:1]
        original=None
        if kind==b"f":
            with regular(path) as src:
                fingerprint=hashlib.file_digest(src,"sha256").hexdigest()
                if (path.startswith("/etc/") or path in DPKG) and src.tell()<=MAX_TEXT:
                    src.seek(0)
                    contents=src.read()
                    if b"\0" not in contents:original=zlib.compress(contents,3)
        elif kind==b"l":
            fingerprint="link:"+digest(os.fsencode(os.readlink(path)))
        else:fingerprint="directory"
        db.execute("INSERT INTO stock VALUES(?,?,?)",(os.fsencode(path),fingerprint,original))
        count+=1
    db.commit()
    db.close()
    print("Indexed public filesystem",image_version,count,flush=True)


def stock():
    return sqlite3.connect("file:"+str(STOCK)+"?mode=ro&immutable=1",uri=True)


def origin(db,path):
    row=db.execute("SELECT fingerprint,original FROM stock WHERE path=?",(os.fsencode(path),)).fetchone()
    return (row[0],zlib.decompress(row[1]) if row[1] is not None else None) if row else ("missing",None)


def atomic(path,data,mode=0o600):
    fd,file=tempfile.mkstemp(dir=path.parent,prefix=".pending-")
    try:
        with os.fdopen(fd,"wb") as stream:
            stream.write(data)
            os.fchmod(stream.fileno(),mode)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(file,path)
        directory=os.open(path.parent,os.O_DIRECTORY|os.O_RDONLY)
        try:os.fsync(directory)
        finally:os.close(directory)
    finally:
        try:os.unlink(file)
        except FileNotFoundError:pass


def write_json(path,value,mode=0o600):
    atomic(path,json.dumps(value,separators=(",",":"),sort_keys=True).encode(),mode)


def read_json(path,limit=64*1024*1024):
    with regular(path) as f:
        data=f.read(limit+1)
    if len(data)>limit:raise ValueError("Oversize snapshot")
    return json.loads(data)


def merge_packages(base,local,upstream):
    """Debian control files are records, not a monolithic local override."""
    def paragraphs(data):
        out={}
        for body in data.split(b"\n\n"):
            if not body.strip():continue
            pkg=re.search(rb"(?m)^Package: (.+)$",body)
            arch=re.search(rb"(?m)^Architecture: (.+)$",body)
            if not pkg:raise ValueError("Bad package index")
            k=(pkg[1],arch[1] if arch else b"")
            if k in out:raise ValueError("Duplicate package key")
            out[k]=body.strip()
        return out
    b,l,u=map(paragraphs,(base,local,upstream))
    conflicts=[]
    for key in b.keys()|l.keys():
        if b.get(key)==l.get(key):continue
        if u.get(key)!=b.get(key) and u.get(key)!=l.get(key):
            conflicts.append(b":".join(key).decode("ascii","replace"))
        if key in l:u[key]=l[key]
        else:u.pop(key,None)
    return b"".join(u[k]+b"\n\n" for k in sorted(u)),conflicts


def merge_text(base,local,upstream):
    """Never emit conflict markers as runnable source code."""
    if local==upstream or upstream==base:return local
    if local==base:return upstream
    if any(data is None or len(data)>MAX_TEXT or b"\0" in data for data in (base,local,upstream)):return None
    with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
        for name,value in zip(("ours","old","new"),(local,base,upstream)):
            (Path(tmp)/name).write_bytes(value)
        result=subprocess.run(["/usr/bin/git","merge-file","-p","ours","old","new"],
                              cwd=tmp,env={"PATH":"/usr/bin:/bin","HOME":tmp,"GIT_CONFIG_NOSYSTEM":"1"},
                              capture_output=True,timeout=15)
        return result.stdout if result.returncode==0 else None


def check_parents(path,create=False):
    # Only operate on literal image paths, never follow a parent symlink.
    p=Path(path)
    for folder in reversed(p.parents):
        try:mode=folder.lstat().st_mode
        except FileNotFoundError:
            if not create:return False
            folder.mkdir(mode=0o755)
            continue
        if not stat.S_ISDIR(mode):raise ValueError("Unexpected path parent")
    return True


def fingerprint(entry):
    if entry["kind"]=="file":return entry["hash"]
    if entry["kind"]=="link":return "link:"+digest(os.fsencode(entry["link"]))
    return entry["kind"]


class Changes:
    def __init__(self,root=STATE,readonly=False):
        self.root=root
        self.readonly=readonly
        self.shadow=Path(tempfile.mkdtemp(dir="/tmp")) if readonly else None
        self.files=root/"objects"
        if not readonly:self.files.mkdir(mode=0o700,exist_ok=True)
        self.db=stock()
        self.release=self.db.execute("SELECT version FROM release").fetchone()[0]
        self.path=root/"current.json"
        self.before=None
        self.load()

    @contextlib.contextmanager
    def alone(self):
        """For the moment of a change, never for the length of a command. Commands of the same owner run side by side."""
        with (self.root/"lock").open("a") as gate:
            fcntl.flock(gate.fileno(),fcntl.LOCK_EX)
            yield

    def load(self):
        """The last manifest. It is replaced as a whole and its objects never change, so reading needs no lock."""
        try:self.data=read_json(self.path)
        except FileNotFoundError:self.data={"format":1,"release":self.release,"tree":{},"conflicts":{}}
        if self.data.get("format")!=1:raise ValueError("Unsupported checkpoint")
        # What an older image had and this one does not is left out, such as the changes of Hermes.
        self.tree=self.data["tree"]={path:item for path,item in self.data["tree"].items() if valid(path)}
        self.conflicts=self.data["conflicts"]={path:why for path,why in self.data["conflicts"].items() if path in self.tree}
        self.old=self.data["release"]

    def blob(self,key):
        if not isinstance(key,str) or not HEX.fullmatch(key):raise ValueError("Invalid object id")
        if self.shadow and not (self.files/key).is_file():return self.shadow/key
        return self.files/key

    def store(self,body):
        key=digest(body)
        if not self.blob(key).exists():atomic(self.blob(key),body)
        return key

    def capture(self,path):
        try:st=os.lstat(path)
        except FileNotFoundError:return {"kind":"missing"}
        record={"mode":stat.S_IMODE(st.st_mode),"uid":st.st_uid,"gid":st.st_gid,"mtime":st.st_mtime_ns}
        if stat.S_ISLNK(st.st_mode):
            record.update(kind="link",link=os.readlink(path))
        elif stat.S_ISDIR(st.st_mode):record["kind"]="directory"
        elif stat.S_ISREG(st.st_mode):
            with regular(path) as src:
                key=hashlib.file_digest(src,"sha256").hexdigest()
                dest=self.blob(key)
                if not dest.exists():
                    src.seek(0)
                    with tempfile.NamedTemporaryFile(dir=self.files,delete=False) as staged:
                        shutil.copyfileobj(src,staged,1024*1024)
                        staged.flush()
                        os.fsync(staged.fileno())
                    os.replace(staged.name,dest)
                record.update(kind="file",hash=key)
        else:raise ValueError("Unsupported file type")
        if record["kind"]!="link":
            attrs={k:base64.b64encode(os.getxattr(path,k)).decode()
                   for k in os.listxattr(path) if k.startswith("user.") or k=="security.capability"}
            if attrs:record["attrs"]=attrs
        return record

    def text(self,item,original):
        if item is None:return original
        if item["kind"]!="file" or self.blob(item["hash"]).stat().st_size>MAX_TEXT:return None
        return self.blob(item["hash"]).read_bytes()

    def change(self,path,entry,began):
        """`began` is what the command found there when it started."""
        if not valid(path):raise ValueError("Invalid path")
        original,text=origin(self.db,path)
        stored=self.tree.get(path)
        if stored!=began and entry["kind"]=="file":
            # Another command has changed the same file meanwhile. Without a clean merge the last one counts.
            base,mine,theirs=(self.text(item,text) for item in (began,entry,stored))
            if None not in (base,mine,theirs):
                merged=merge_packages(base,mine,theirs)[0] if path in DPKG else merge_text(base,mine,theirs)
                if merged is not None:entry["hash"]=self.store(merged)
        if entry["kind"]=="missing" and original=="missing":
            self.tree.pop(path,None)
        else:
            entry["base"]=original
            if text is not None:entry["origin"]=self.store(text)
            self.tree[path]=entry
        # A deliberate edit of a conflicting path resolves that one conflict.
        self.conflicts.pop(path,None)

    def rebase(self):
        if self.old==self.release:return
        for path,item in list(self.tree.items()):
            upstream,text=origin(self.db,path)
            if upstream==item["base"]:continue
            mine=fingerprint(item)
            if mine==upstream or (mine==item["base"] and item["kind"]=="file"):
                # If the maintainer also adopted our edit, follow upstream.
                self.tree.pop(path)
                self.conflicts.pop(path,None)
                continue
            merged=None
            # Nobody edits what is no text of the image. The lists of the users, and their copies, get what they lack in restore.
            reason="" if text is None or path.rstrip("-") in ACCOUNTS else "文件同时变更，保留本地版"
            previous=item.get("origin")
            if previous and text is not None and item["kind"]=="file" and self.blob(mine).stat().st_size<=MAX_TEXT:
                base=self.blob(previous).read_bytes()
                local=self.blob(mine).read_bytes()
                if path in DPKG:
                    merged,packages=merge_packages(base,local,text)
                    if packages:reason="软件包版本冲突："+", ".join(packages[:12])
                    else:reason=""
                else:
                    merged=merge_text(base,local,text)
                    if merged is not None:reason=""
            if merged is not None:item["hash"]=self.store(merged)
            if reason:
                self.conflicts[path]={"reason":reason,"previous":item["base"],"upstream":upstream}
            item["base"]=upstream
            if text is None:item.pop("origin",None)
            else:item["origin"]=self.store(text)
        self.data["release"]=self.release

    def restore(self):
        self.rebase()
        # Tombstones are applied deepest first, directories shallowest first.
        gone=sorted((p for p,r in self.tree.items() if r["kind"]=="missing"),key=lambda p:-p.count("/"))
        for path in gone:
            if not check_parents(path):continue
            try:
                if stat.S_ISDIR(os.lstat(path).st_mode):os.rmdir(path)
                else:os.unlink(path)
            except FileNotFoundError:pass
            except OSError as exc:
                if exc.errno!=errno.ENOTEMPTY:raise
                self.conflicts[path]={"reason":"新版目录非空，保留新增文件"}
        for path,item in sorted(self.tree.items(),key=lambda x:x[0].count("/")):
            if item["kind"]=="missing":continue
            # One that has no place in this image does not keep the others back, nor `sudo`, by which it can be repaired.
            try:self.bring(path,item)
            except (OSError,ValueError) as e:self.conflicts[path]={"reason":f"没有放回：{e}"}
        # A package with a user of its own changes these lists. The users of this image are in them all the same.
        for path in ACCOUNTS:
            lines=Path(path).read_bytes().splitlines()
            known={line.split(b":")[0] for line in lines}
            missing=[line for line in origin(self.db,path)[1].splitlines() if line.split(b":")[0] not in known]
            if missing:Path(path).write_bytes(b"\n".join(lines+missing)+b"\n")
        # Which libraries and TeX files there are is in lists of their own. They are written anew, for this image with these changes.
        if self.tree:
            for program in ("ldconfig","mktexlsr"):
                # An owner may have taken one of them away.
                try:subprocess.run([program],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=60)
                except (OSError,subprocess.SubprocessError):pass

    def bring(self,path,item):
        kind=item["kind"]
        check_parents(path,True)
        try:directory=stat.S_ISDIR(os.lstat(path).st_mode)
        except FileNotFoundError:directory=False
        if directory and kind!="directory":os.rmdir(path)
        if not directory:
            try:os.unlink(path)
            except FileNotFoundError:pass
        if kind=="directory":
            if not directory:os.mkdir(path)
        elif kind=="link":os.symlink(item["link"],path)
        elif kind=="file":
            with regular(self.blob(item["hash"])) as src,open(path,"xb") as dst:
                shutil.copyfileobj(src,dst,1024*1024)
        else:raise ValueError("Unsupported checkpoint entry")
        os.chown(path,item["uid"],item["gid"],follow_symlinks=False)
        if kind!="link":
            os.chmod(path,item["mode"])
            for key,val in item.get("attrs",{}).items():
                if key.startswith("user.") or key=="security.capability":
                    os.setxattr(path,key,base64.b64decode(val,validate=True))
        os.utime(path,ns=(item["mtime"],item["mtime"]),follow_symlinks=False)

    def look(self):
        """How the system is now. What differs from it later is a change."""
        self.before=catalog()

    def save(self):
        """What has been changed goes on top of what is stored by now. Another desk may have saved in between."""
        if self.readonly:raise PermissionError
        before,after=self.before,catalog()
        changed={p:self.capture(p) for p in before.keys()|after.keys() if before.get(p)!=after.get(p)}
        began,known=self.tree,self.conflicts
        with self.alone():
            self.load()
            if self.old!=self.release:
                backup=self.root/"versions"
                backup.mkdir(exist_ok=True,mode=0o700)
                write_json(backup/(str(time.time_ns())+".json"),self.data)
            self.rebase()
            for path,why in known.items():
                if path in began and self.tree.get(path)==began[path]:self.conflicts.setdefault(path,why)
            for path,entry in changed.items():self.change(path,entry,began.get(path))
            if changed or self.old!=self.release or not self.path.exists():
                if self.path.exists():atomic(self.root/"previous.json",self.path.read_bytes())
                write_json(self.path,self.data)
        self.before=after


if __name__=="__main__" and len(sys.argv)==3 and sys.argv[1]=="--index":
    index(sys.argv[2])
