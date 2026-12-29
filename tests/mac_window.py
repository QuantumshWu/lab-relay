"""The window of LabTwin on a Mac, read and used by a trial (mac_look.js does the work). APP and OUT, the folder for the pictures, come from the trial."""
import os,subprocess,time
from pathlib import Path

def look(*args):
    r=subprocess.run(["osascript","-l","JavaScript",str(Path(__file__).with_name("mac_look.js")),*args],capture_output=True,text=True,timeout=120)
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
def click(text):
    said=look("click",text);print("  "+said,flush=True)
    if not said.startswith("clicked"):shot("failed");raise AssertionError(look("tree")[:5000])
def opened():
    # As the Finder does it: next to nothing in the environment.
    subprocess.run(["open",str(APP)],check=True,env=dict({k:os.environ[k] for k in ("HOME","USER","LOGNAME","TMPDIR")},SHELL="/bin/zsh",PATH="/usr/bin:/bin:/usr/sbin:/sbin"))
    until("The page",lambda:any(map(seen,("管理","正在更新机器人"))),90)
