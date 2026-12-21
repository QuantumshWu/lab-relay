"""Verify real root installations, re-creation and a changed upstream Docker image.

Uses disposable containers and a unique named volume. The only network request
is an optional apt-get install of Debian hello. Never exports any user's state.
"""
from pathlib import Path
import argparse
import json
import os
import tempfile
import uuid
from root_jobs import docker, Trial, OWNER

UPSTREAM=r"""FROM {tag}
# Forward upgrade of an upstream module, plus a new package in the base.
RUN --network=none set -eu; \
    printf '\nPUBLIC_ADDITION = 99\n' >> /opt/hermes/agent/__init__.py; \
    sed -i '1s/Gateway configuration/Upstream gateway configuration/' /opt/hermes/gateway/config.py; \
    mkdir -p /tmp/fixture/DEBIAN /tmp/fixture/usr/local/bin; \
    printf 'Package: labtwin-new-base\nVersion: 1.0\nArchitecture: all\nMaintainer: LabTwin <test@example.invalid>\nDescription: Offline QA fixture\n' >/tmp/fixture/DEBIAN/control; \
    printf '#!/bin/sh\necho public-v2\n' >/tmp/fixture/usr/local/bin/labtwin-new-base; \
    chmod 755 /tmp/fixture/usr/local/bin/labtwin-new-base; \
    dpkg-deb --build /tmp/fixture /tmp/fixture.deb; dpkg -i /tmp/fixture.deb; \
    /usr/bin/python3 -IBS /opt/labrelay/root/layer.py --index test-successor
LABEL io.labtwin.fixture="{fixture}"
"""

INSTALL="""python - <<'PY'
from zipfile import ZipFile
with ZipFile('labtwin_verify-1.0-py3-none-any.whl','w') as z:
 z.writestr('labtwin_verify.py','number=37*271')
 prefix='labtwin_verify-1.0.dist-info/'
 z.writestr(prefix+'METADATA','Metadata-Version: 2.1\\nName: labtwin-verify\\nVersion: 1.0\\n')
 z.writestr(prefix+'WHEEL','Wheel-Version: 1.0\\nGenerator: LabTwin\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n')
 z.writestr(prefix+'RECORD','')
PY
python -m pip install -q --no-index --no-deps labtwin_verify-1.0-py3-none-any.whl
echo user-document >notes.txt
echo private > /root/owner-private.txt
echo 'local setting' >/etc/labtwin-sample.conf
echo 'echo test-binary' >/usr/local/bin/sample-script
chmod +x /usr/local/bin/sample-script
printf 'OWNER_ADDITION = 10027\\n'|cat - /opt/hermes/agent/__init__.py >/tmp/module
cp /tmp/module /opt/hermes/agent/__init__.py
labtwin apply
"""

CHECK="""test "$(id -u)" = 0
test "$(cat /root/owner-private.txt)" = private
test "$(cat notes.txt)" = user-document
test "$(cat /etc/labtwin-sample.conf)" = "local setting"
test "$(sample-script)" = test-binary
python -c "import labtwin_verify;assert labtwin_verify.number==10027"
grep -q OWNER_ADDITION /opt/hermes/agent/__init__.py
labtwin status
"""

def gateway(trial,upgraded):
    program="""import sys,os
sys.path.insert(0,'/opt/labrelay/root')
import layer,boot
stock=layer.stock()
plan,rev=boot.desired(stock)
assert len(plan)==1
boot.materialize(stock,plan)
sys.path.insert(0,'/opt/hermes')
import agent
assert agent.OWNER_ADDITION==10027
assert getattr(agent,'PUBLIC_ADDITION',None)=="""+("99" if upgraded else "None")
    docker("run","--rm","--pull","never","--network","none","-e","LABTWIN_OWNER_KEY="+OWNER,
            *trial.mount("source","/run/lab-work/.labtwin-hermes",True),
            "--entrypoint","/usr/bin/python3",trial.tag,"-IBS","-c",program)
    print("PASS: activated owner module imports in a fresh gateway, upstream edit present =",upgraded,flush=True)


def main(tag,apt):
    base=docker("image","inspect",tag,"--format","{{.Id}}")
    nonce=uuid.uuid4().hex
    candidate="labtwin/qa-successor:"+nonce
    try:
        with Trial(tag) as t:
            if apt:t.check("apt-get -o Acquire::Retries=1 -o Acquire::http::Timeout=15 update && apt-get install --no-install-recommends -y hello; hello",network=True,timeout=240)
            t.check(INSTALL)
            marker="dpkg-query -W hello; hello; " if apt else ""
            t.check(marker+CHECK)
            gateway(t,False)
            with tempfile.TemporaryDirectory() as d:
                (Path(d)/"Dockerfile").write_text(UPSTREAM.format(tag=tag,fixture=nonce),encoding="utf-8",newline="\n")
                docker("build","--network=none","--pull=false","--provenance=false","--sbom=false","-t",candidate,d)
            t.tag=candidate
            other=docker("image","inspect",candidate,"--format","{{.Id}}")
            assert base!=other
            print("Distinct images",base[:19],other[:19],flush=True)
            # The first arrival after an upgrade may be an ordinary member.
            use=marker+"""dpkg-query -W labtwin-new-base; labtwin-new-base
test -z "$(dpkg --audit)"
grep -q PUBLIC_ADDITION /opt/hermes/agent/__init__.py
python -c 'import labtwin_verify; print(labtwin_verify.number); assert labtwin_verify.number==10027'
"""
            t.check(use+"""test "$(id -u)" != 0
test ! -w /opt/hermes/agent/__init__.py
if grep -q OWNER_ADDITION /opt/hermes/agent/__init__.py; then exit 8;fi
test ! -e /root/owner-private.txt; test ! -e /workspace/notes.txt
if labtwin apply; then exit 6;fi""","b")
            proof=t.check(use+CHECK)
            assert not proof.get("conflicts"),proof.get("conflicts")
            t.check(use+CHECK)
            gateway(t,True)
            records=t.special("test -n \"$(ls /qa/state/versions)\"; head -c 500 /qa/state/current.json")
            assert records
            print("PASS: previous release retained, apt + pip, custom script, permissions, workspace and non-overlapping Hermes source edits survive different base",flush=True)
        # Same-line edits must not turn into Python with conflict markers or
        # silently replace the owner's source on public upgrade.
        with Trial(tag) as conflict:
            path="/opt/hermes/gateway/config.py"
            conflict.check("sed -i '1s/Gateway configuration/Local gateway configuration/' "+path+"; labtwin apply")
            conflict.tag=candidate
            result=conflict.check("grep -q 'Local gateway configuration' "+path+";labtwin status")
            assert path in result["conflicts"]
            refused=conflict.job("labtwin apply")
            assert refused["status"]!=0 and "冲突" in refused["output"]
            program="""import sys
sys.path.insert(0,'/opt/labrelay/root')
import boot,layer
try:boot.desired(layer.stock())
except ValueError:pass
else:raise RuntimeError("deployment with conflicting modules")
assert 'Upstream gateway configuration' in open('/opt/hermes/gateway/config.py').read()
"""
            docker("run","--rm","--pull","never","--network","none","-e","LABTWIN_OWNER_KEY="+OWNER,
                   *conflict.mount("source","/run/lab-work/.labtwin-hermes",True),
                   "--entrypoint","/usr/bin/python3",candidate,"-IBS","-c",program)
            resolved=conflict.check("sed -i '1s/Local gateway configuration/Resolved gateway configuration/' "+path+"; labtwin apply")
            assert not resolved.get("conflicts")
            assert resolved["hermes"]["staged"]==1
            print("PASS: conflict keeps local draft, prevents unsafe activation, clean resolution stages successfully",flush=True)
    finally:
        if docker("image","ls","--quiet","--filter","reference="+candidate):
            assert docker("image","inspect",candidate,"--format",'{{index .Config.Labels "io.labtwin.fixture"}}')==nonce
            docker("image","rm","--no-prune",candidate)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("tag")
    p.add_argument("--apt",action="store_true")
    a=p.parse_args()
    main(a.tag,a.apt)
