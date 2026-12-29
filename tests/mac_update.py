"""An update on its whole way on a Mac: the window finds a newer version, that one takes its place and opens.
python3 -B tests/mac_update.py <folder for the pictures>
Makes this version and a later one with a key of its own, and answers in the place of GitHub.
"""
import functools,http.server,json,os,plistlib,re,shutil,ssl,subprocess,sys,threading,time,uuid
from pathlib import Path
import mac_window as window

REPO=Path(__file__).resolve().parents[1]
def run(*args,**more):return subprocess.run([str(a) for a in args],check=True,cwd=REPO,**more)
def swap(file,old,new,count=1):
    path=REPO/file;text=path.read_text("utf-8");assert text.count(old)>=count,(file,old);path.write_text(text.replace(old,new,count),"utf-8")
def running():
    lines=subprocess.run(["pgrep","-fl","LabTwin.app/Contents/MacOS/LabTwin"],capture_output=True,text=True).stdout.splitlines()
    return {int(x.split()[0]):x.split(" ",1)[1] for x in lines}
def installed(app):
    # For a moment there is none, while the new one takes its place.
    try:return plistlib.loads((app/"Contents/Info.plist").read_bytes())["CFBundleShortVersionString"]
    except FileNotFoundError:return ""

def releases(work):
    """Both versions as they are published, and where the program looks for the later one."""
    run("node","tools/release.mjs","init","QuantumshWu/lab-relay",work/"keys")
    source=(REPO/"native/src/update.rs").read_text("utf-8")
    swap("native/src/update.rs",re.search(r'const KEY:&str = "([^"]+)"',source)[1],json.loads((work/"keys/channel.json").read_text())["publicKey"])
    run("node","tools/mac.mjs",work/"old")
    old=json.loads((REPO/"package.json").read_text("utf-8"))["version"];new=old[:old.rindex(".")+1]+str(int(old.rpartition(".")[2])+1)
    swap("package.json",f'"version": "{old}"',f'"version": "{new}"');swap("native/Cargo.toml",f'version = "{old}"',f'version = "{new}"')
    swap("native/Cargo.lock",f'name = "lab-relay"\nversion = "{old}"',f'name = "lab-relay"\nversion = "{new}"')
    run("node","tools/mac.mjs",work/"new")
    run("node","tools/release.mjs","sign",work/"keys",work/"new/LabTwin-macos.zip",work/"signed")
    root=work/"site/QuantumshWu/lab-relay/releases"
    for folder,file in ((root/"latest/download","labrelay-macos.json"),(root/f"download/v{new}","LabTwin-macos.zip")):
        folder.mkdir(parents=True);shutil.copy(work/"signed"/file,folder)
    return old,new

def site(work):
    run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","2","-subj","/CN=github.com","-addext","subjectAltName=DNS:github.com",
        "-keyout",work/"site.key","-out",work/"site.pem",stderr=subprocess.DEVNULL)
    class Page(http.server.SimpleHTTPRequestHandler):
        def log_message(self,form,*args):print("  asked: "+form%args,flush=True)
    server=http.server.ThreadingHTTPServer(("",443),functools.partial(Page,directory=str(work/"site")))
    secure=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);secure.load_cert_chain(work/"site.pem",work/"site.key")
    server.socket=secure.wrap_socket(server.socket,server_side=True)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    run("sudo","sh","-c",'cat "$1" >> /etc/ssl/cert.pem; echo "127.0.0.1 github.com" >> /etc/hosts',"sh",work/"site.pem")
    said=run("/usr/bin/curl","-q","-sSf","https://github.com/QuantumshWu/lab-relay/releases/latest/download/labrelay-macos.json",env={},capture_output=True,text=True).stdout
    print("the page answers: version "+json.loads(said)["version"],flush=True)

def renew(name,folder,work,old,new):
    app=window.APP=folder/"LabTwin.app";shutil.rmtree(app,ignore_errors=True)
    run("ditto","-x","-k",work/"old/LabTwin-macos.zip",folder);before=set(os.listdir(folder));assert installed(app)==old
    if name=="downloaded":
        # It came through the browser and the person has allowed it, but nobody has moved it.
        run("xattr","-w","com.apple.quarantine",f"00c1;{int(time.time()):x};Safari;{str(uuid.uuid4()).upper()}",app)
    print(window.look("deny"));window.opened();print(window.look("deny"));first=running();print(first)
    # Then macOS runs it from a place that cannot be written to.
    assert all(("/AppTranslocation/" in x)==(name=="downloaded") for x in first.values()),first
    window.until("The button in the bar",lambda:window.seen("v"+new),60);window.shot(name+"-1-offer")
    window.click(next(w.strip() for line in window.look("tree").splitlines() if "v"+new in line for w in line.split("  ",1)[1].split(" | ") if "v"+new in w))
    # macOS may ask whether Python, here the place of GitHub, may reach the network. Until then nothing arrives.
    window.until("The question",lambda:window.look("allow") and window.seen("全部更新"),60);window.shot(name+"-2-question")
    start=time.monotonic();window.click("全部更新")
    def renewed():
        said=window.look("allow")
        if said!="no question":print("  macOS asks: "+said,flush=True)
        now=running();return installed(app)==new and now and not set(now)&set(first)
    try:window.until("The new version",renewed,120)
    finally:
        # What macOS itself asks is not in the picture of the window.
        subprocess.run(["screencapture","-x",str(window.OUT/(name+"-3-desktop.png"))]);print(window.look("front"));print(running(),installed(app))
    window.until("Its page",lambda:window.seen("管理"),60)
    print(f"PASS, {name}: v{old} became v{new} and opened again in {time.monotonic()-start:.0f} s",flush=True)
    assert all("/AppTranslocation/" not in x for x in running().values()),running()
    window.click("管理");window.until("The version in the window",lambda:window.seen("LabTwin v"+new),30);window.click("检查更新")
    window.until("Nothing newer",lambda:window.seen("已是最新版本"),30);window.shot(name+"-4-new")
    run("codesign","--verify","--strict",app);assert set(os.listdir(folder))==before,os.listdir(folder)
    assert not list((Path.home()/"Library/Logs/DiagnosticReports").glob("LabTwin*"))
    print(f"PASS, {name}: nothing is left beside it, the signature fits, no crash",flush=True)
    window.look("close");window.look("key","q","command");window.until("The end",lambda:not running(),30)

def main():
    assert os.environ.get("GITHUB_ACTIONS")=="true","Only for a Mac that is thrown away afterwards."
    window.OUT=Path(sys.argv[1]).resolve();window.OUT.mkdir(parents=True,exist_ok=True)
    work=Path(os.environ["RUNNER_TEMP"])/"update";work.mkdir()
    old,new=releases(work);site(work)
    renew("moved",Path("/Applications"),work,old,new);renew("downloaded",Path.home()/"Downloads",work,old,new)
if __name__=="__main__":main()
