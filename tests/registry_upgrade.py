"""Exercise an owner environment across two actual, distinct GHCR digests.

Only an isolated, freshly created volume is used. apt uses official Debian
metadata inside the old image. The upgrade and all readback are offline.
"""
import argparse
import re
from root_jobs import docker,Trial
from root_upgrade import INSTALL,CHECK,gateway


def manifest(ref):
    if not re.fullmatch(r"ghcr\.io/quantumshwu/labrelay-hermes-feishu@sha256:[a-f0-9]{64}",ref):
        raise ValueError("Specify the two exact registry references, not mutable tags")
    return docker("image","inspect",ref,"--format",'{{index .Config.Labels "org.opencontainers.image.version"}}')


def exercise(old,new):
    a,b=manifest(old),manifest(new)
    assert a!=b and old!=new
    print("Public image transition",a,old.split("@")[1],"->",b,new.split("@")[1],flush=True)
    with Trial(old) as t:
        t.check("apt-get -o Acquire::Retries=2 -o Acquire::http::Timeout=18 update && apt-get install --no-install-recommends -y hello;hello",network=True,timeout=300)
        t.check(INSTALL)
        check="dpkg-query -W hello; test -z \"$(dpkg --audit)\";hello; "+CHECK
        t.check(check)
        gateway(t,False)
        t.tag=new
        t.check("""test "$(id -u)" != 0
test ! -e /root/owner-private.txt
test ! -e /workspace/notes.txt
test ! -w /opt/hermes/gateway/config.py
test ! -w /.labtwin-python
hello
python -c 'import labtwin_verify;assert labtwin_verify.number==10027'
if labtwin apply;then exit 5;fi""","b")
        result=t.check(check)
        assert result["persistent"] and not result.get("conflicts") and b in result["output"]
        gateway(t,False)
        t.check(check)
        assert t.special('test -n "$(ls /qa/state/versions)" && echo retained')=="retained"
        print("PASS: Debian installation, pip import, source bytes and import, executable mode, private home, notebook, old snapshot and owner-only permissions all survived the registry upgrade")


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("old")
    parser.add_argument("new")
    opts=parser.parse_args()
    exercise(opts.old,opts.new)
