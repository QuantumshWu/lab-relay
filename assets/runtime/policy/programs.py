"""Install Claude Code into the volume labtwin-programs, mounted here at /opt/brains.

LabTwin runs this as root in a container of its own image. npm installs the unmodified
package of the publisher, in the version and with the hashes of brains/package-lock.json.
The folder is named by the hash of that file, so a desk finds the version it was made for.
One JSON line for each step goes to the window.
"""
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import threading
import time
import urllib.request

HOME=Path("/opt/brains")
NEW=HOME/".new"
SOURCE=Path(__file__).with_name("brains")
PACKAGE="@anthropic-ai/claude-code"
# The hashes of the lock hold for both. The mirror is in China and is asked without the PC's proxy,
# so one broken way does not close the other.
REGISTRIES={"https://registry.npmjs.org/":" npm 官方源","https://registry.npmmirror.com/":"国内镜像"}
DIRECT="npmmirror.com"
STALLED=60


def say(on,**more):
    print(json.dumps({"on":on,**more},ensure_ascii=False),flush=True)


def installed(folder):
    """A folder gets its name only when it is complete and Claude Code has started from it."""
    with contextlib.suppress(FileNotFoundError):
        return json.loads((folder/"node_modules"/PACKAGE/"package.json").read_bytes())["version"]


def speed(registry,address,found):
    """Bytes a second at the start of the big package, 10 seconds at most, and the size of the package."""
    with contextlib.suppress(OSError,ValueError):
        start=time.monotonic()
        with urllib.request.urlopen(address.replace(next(iter(REGISTRIES)),registry),timeout=10) as answer:
            size,have=int(answer.headers["Content-Length"]),0
            while have<2_000_000 and time.monotonic()-start<10 and (piece:=answer.read1(65536)):have+=len(piece)
            if have:found[registry]=(have/(time.monotonic()-start),size)


def choose(lock):
    """The registries that answer, the fastest first, and the size of the package."""
    chip={"x86_64":"x64","aarch64":"arm64"}[platform.machine()]
    address=lock["packages"][f"node_modules/{PACKAGE}-linux-{chip}"]["resolved"]
    found={}
    tests=[threading.Thread(target=speed,args=(r,address,found),daemon=True) for r in REGISTRIES]
    for test in tests:test.start()
    for test in tests:test.join(15)
    if not found:raise RuntimeError("连不上 npm 官方源，也连不上国内镜像。请检查这台电脑的网络和代理，然后重试。")
    found=dict(found)
    return sorted(found,key=lambda r:-found[r][0]),max(size for _,size in found.values())


def loaded():
    return sum(file.stat().st_size for file in (NEW/"cache").rglob("*") if file.is_file())


def download(registry,version,size):
    """Run npm. Gives None, or in npm's words why it did not work."""
    npm=subprocess.Popen(["npm","ci","--registry="+registry,"--cache="+str(NEW/"cache"),
                          "--no-audit","--no-fund","--no-update-notifier"],
                         cwd=NEW,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
    words=[]
    listen=threading.Thread(target=lambda:words.extend(npm.stderr),daemon=True)
    listen.start()
    have,moved=0,time.monotonic()
    while True:
        with contextlib.suppress(subprocess.TimeoutExpired):
            npm.wait(2)
            break
        with contextlib.suppress(FileNotFoundError):  # npm renames its files while we count
            now=loaded()
            if now!=have:have,moved=now,time.monotonic()
        if time.monotonic()-moved>STALLED:
            npm.kill()
            npm.wait()
            return "ETIMEDOUT"
        say("progress",text=f"正在从{REGISTRIES[registry]}下载 Claude Code {version}："
            f"{have/1e6:.0f} / {size/1e6:.0f} MB")
    listen.join(5)
    if npm.returncode:
        code=re.search(r"npm error code (\S+)","".join(words))
        return code[1] if code else "npm "+str(npm.returncode)


def install(folder,lock):
    version=lock["packages"]["node_modules/"+PACKAGE]["version"]
    say("progress",text="正在准备下载 Claude Code "+version)
    registries,size=choose(lock)
    for registry in registries:
        shutil.rmtree(NEW/"node_modules",ignore_errors=True)
        why=download(registry,version,size)
        if not why:break
    else:raise RuntimeError(f"Claude Code 没有下载成功（{why}）。请检查这台电脑的网络和代理，然后重试。")
    say("progress",text="正在检查 Claude Code 能否启动")
    program=subprocess.run([NEW/"node_modules/.bin/claude","--version"],capture_output=True,text=True,timeout=120,
                           env={"PATH":os.environ["PATH"],"HOME":str(NEW/"cache"),"DISABLE_AUTOUPDATER":"1"})
    if program.returncode or version not in program.stdout:
        raise RuntimeError(f"Claude Code 已下载，但在这台电脑上启动不了（{program.returncode}）。")
    shutil.rmtree(NEW/"cache")
    os.sync()  # a power cut must not leave a complete name on incomplete files
    NEW.rename(folder)


def main():
    raw=(SOURCE/"package-lock.json").read_bytes()
    folder=HOME/hashlib.sha256(raw).hexdigest()
    if not installed(folder):
        with (HOME/".lock").open("w") as gate:
            try:fcntl.flock(gate,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:
                say("progress",text="另一处正在安装 Claude Code，等它完成")
                fcntl.flock(gate,fcntl.LOCK_EX)
            if not installed(folder):
                shutil.rmtree(NEW,ignore_errors=True)
                NEW.mkdir()
                for name in ("package.json","package-lock.json"):shutil.copyfile(SOURCE/name,NEW/name)
                try:install(folder,json.loads(raw))
                finally:shutil.rmtree(NEW,ignore_errors=True)
            # Desks that still run may use the version before this one. Older ones go.
            others=[f for f in HOME.iterdir() if re.fullmatch("[0-9a-f]{64}",f.name) and f!=folder]
            for old in sorted(others,key=lambda f:f.stat().st_mtime)[:-1]:shutil.rmtree(old)
    say("installed",hash=folder.name,claude=installed(folder))


if __name__=="__main__":
    os.environ["NO_PROXY"]=",".join(filter(None,(os.environ.get("NO_PROXY"),DIRECT)))
    try:main()
    except Exception as wrong:
        say("failed",text=str(wrong) if isinstance(wrong,RuntimeError) else f"Claude Code 没有装好：{wrong}")
        sys.exit(1)
