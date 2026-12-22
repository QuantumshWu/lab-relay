"""Disposable Docker jobs, never mounted to real users, credentials or Docker API."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import subprocess
import time
import uuid

ROOT=Path(__file__).resolve().parents[1]
OWNER=hashlib.sha256(b"qa-owner").hexdigest()
def docker(*args,stdin=None,timeout=400):
    out=subprocess.run(["docker",*args],input=stdin,capture_output=True,timeout=timeout)
    if out.returncode:raise RuntimeError(out.stderr.decode(errors="replace")[-700:])
    return out.stdout.decode("utf8","replace").strip()


class Trial:
    def __init__(self,tag):
        self.tag=tag
        self.code=uuid.uuid4().hex
        self.volume="labtwin-root-qa-"+self.code

    def __enter__(self):
        assert not docker("volume","ls","--quiet","--filter","name="+self.volume)
        assert docker("volume","create","--label","io.labtwin.scratch="+self.code,self.volume)==self.volume
        a=self.special("set -eu; mkdir -p /qa/{a,b,c,state/objects,python,home,source}; chmod 700 /qa/{home,state,source}; chown 20001:20001 /qa/b; chown 20002:20002 /qa/c; touch /qa/state/lock; echo READY")
        assert a=="READY",a
        return self

    def __exit__(self,*args):
        assert docker("volume","inspect",self.volume,"--format",'{{index .Labels "io.labtwin.scratch"}}')==self.code
        docker("volume","rm",self.volume)

    def special(self,command):
        return docker("run","--rm","--pull","never","--network","none","--volume",self.volume+":/qa",
                      "--entrypoint","/bin/bash",self.tag,"-ec",command)

    def mount(self,name,target,ro=False):
        return ["--mount",f"type=volume,source={self.volume},destination={target},volume-subpath={name},volume-nocopy"+(",readonly" if ro else "")]

    def job(self,command,member="a",network=False,timeout=120):
        owner=member=="a"
        uid={"a":0,"b":20001,"c":20002}[member]
        args=["run","--rm","--pull","never","-i","--init","--network","bridge" if network else "none",
              "--user","0:0","--security-opt","no-new-privileges","--cap-drop","NET_RAW",
              "--pids-limit","256","--memory","2g","--cpus","2","--tmpfs","/opt/data:rw,nosuid,nodev,size=16m",
              "-e","LABTWIN_JOB_UID="+str(uid),*self.mount(member,"/workspace"),
              *self.mount("state","/.labtwin",not owner),*self.mount("python","/.labtwin-python",not owner)]
        for name in ("runner.py","layer.py"):
            args+=["--mount",f"type=bind,source={ROOT/'assets/runtime/policy'/name},destination=/opt/labrelay/root/{name},readonly"]
        if owner:args.extend(["-e","LABTWIN_OWNER_KEY="+OWNER,*self.mount("home","/root"),*self.mount("source","/.labtwin-source")])
        begin=time.monotonic()
        raw=docker(*args,"--entrypoint","/usr/bin/timeout",self.tag,"-k","5",str(timeout+180),
              "/usr/bin/python3","-IBS","/opt/labrelay/root/runner.py",
              stdin=json.dumps({"command":"set -eu\n"+command,"timeout":timeout}).encode(),timeout=timeout+205)
        value=json.loads(raw)
        print(member,value.get("status"),"changes",value.get("system_changes"),"time",round(time.monotonic()-begin,2),
              (value.get("output") or value.get("error") or "")[-520:],flush=True)
        return value

    def check(self,*args,**kwargs):
        r=self.job(*args,**kwargs)
        assert r.get("status")==0 and not r.get("timed_out"),r
        return r

def together(t):
    """Commands of the owner run side by side. What each has changed in the system is kept, also in the same file."""
    package="printf 'Package: %s\\nStatus: install ok installed\\nArchitecture: all\\n\\n' {} >> /var/lib/dpkg/status"
    t.check("printf '%s\\n' one two three four five > /etc/lt-list")
    with ThreadPoolExecutor(1) as pool:
        slow=pool.submit(t.check,"sed -i s/one/ONE/ /etc/lt-list;echo a > /opt/lt-slow;"+package.format("lt-slow")+";sleep 16")
        time.sleep(5)
        t.check("sed -i s/five/FIVE/ /etc/lt-list;echo b > /opt/lt-quick;"+package.format("lt-quick"))
        assert not slow.done(),"The second command had to wait for the first."
        slow.result()
    t.check("""cat /etc/lt-list;test "$(head -1 /etc/lt-list)" = ONE;test "$(tail -1 /etc/lt-list)" = FIVE
test -f /opt/lt-slow;test -f /opt/lt-quick;grep -c '^Package: lt-' /var/lib/dpkg/status
rm /etc/lt-list /opt/lt-slow /opt/lt-quick""")


def main():
    cli=argparse.ArgumentParser()
    cli.add_argument("tag")
    cli.add_argument("--apt",action="store_true")
    flags=cli.parse_args()
    with Trial(flags.tag) as t:
        t.check("""test "$(id -u)" = 0; test ! -S /var/run/docker.sock; test ! -e /opt/data/.env
test ! -S /run/lab-work/command.sock; test ! -e /workspace/.labtwin-spaces
echo 'own' > /root/private;echo mydata > /workspace/file;mkdir -p /usr/local/share/lt-qa
echo shared > /usr/local/share/lt-qa/setting;echo 'print(37*271)' > /opt/hermes/smoke_probe.py
python /opt/hermes/smoke_probe.py;python -m pip --version; python -c 'import numpy,scipy,matplotlib'
echo "internal" >$LABTWIN_OUTPUT_DIR/data.txt
labtwin apply""")
        t.check("""test "$(cat /root/private)" = own; test "$(cat file)" = mydata
test "$(python /opt/hermes/smoke_probe.py)" = 10027;test -f /usr/local/share/lt-qa/setting
echo changed >/usr/local/share/lt-qa/setting; ln -s /usr/local/share/lt-qa/setting /opt/lt-check
labtwin status""")
        t.check("""test "$(id -u)" = 20001;test ! -f /workspace/file;test ! -e /root/private
test ! -e /.labtwin-source;test ! -w /opt/hermes/smoke_probe.py;test ! -w /usr/local/bin
test "$(cat /opt/lt-check)" = changed; python -c 'import numpy,matplotlib';echo own-file > file
if labtwin apply; then exit 7; fi; echo member-ok""","b")
        t.check("""test "$(cat file)" = mydata; test "$(cat /opt/lt-check)" = changed
rm /opt/lt-check; rm /opt/hermes/smoke_probe.py;labtwin rollback""")
        t.check("""test ! -e /opt/lt-check; test ! -e /opt/hermes/smoke_probe.py; test "$(cat file)" = own-file; id -u""","b")
        together(t)
        if flags.apt:
            t.check("apt-get -o Acquire::Retries=1 -o Acquire::http::Timeout=15 update && apt-get -y --no-install-recommends install hello && hello",network=True,timeout=220)
            t.check("dpkg-query -W hello;hello;dpkg --audit")
            t.check("hello","b")
        print("PASS: owner root, real filesystem persistence, no cross-user data, ordinary member cannot activate code")
if __name__=="__main__":main()
