"""Verify r7 single-session tools survive the first upgrade and stay private."""
import argparse
from root_jobs import Trial,docker
from root_upgrade import INSTALL

parser=argparse.ArgumentParser()
parser.add_argument("old")
parser.add_argument("new")
o=parser.parse_args()
with Trial(o.new) as t:
    # Reproduce r7's per-conversation absolute venv path and restrictive umask.
    old="/workspace/.labtwin-spaces/"+"c"*64+"/work"
    program="""set -eu
umask 077
/opt/hermes/.venv/bin/python -I -m venv .venv
echo 'legacy_value=200' >.venv/lib/python*/site-packages/legacy_module.py
printf '#!%s/.venv/bin/python\\nimport legacy_module; print(legacy_module.legacy_value)\\n' "$PWD" >.venv/bin/legacy-check
chmod 700 .venv/bin/legacy-check
echo old-notebook > original.txt
"""
    program=program.replace(">.venv/lib/python*/site-packages/",">.venv/lib/python3.14/site-packages/")
    docker("run","--rm","--network","none","--pull","never",*t.mount("a",old),
           "--workdir",old,"--entrypoint","/bin/bash",o.old,"-ec",program)
    for i in range(2):
        t.check("""test "$(id -u)" = 0
test "$(cat original.txt)" = old-notebook
test "$(legacy-check)" = 200
python -c 'import legacy_module; assert legacy_module.legacy_value == 200'
pip --version
test -f /workspace/.venv/lib/python3.14/site-packages/legacy_module.py""")
    t.check(INSTALL)
    t.check("""python -c 'import legacy_module,labtwin_verify; assert legacy_module.legacy_value==200 and labtwin_verify.number==10027'
test "$(cat original.txt)" = old-notebook""")
    t.check("""test "$(id -u)" != 0
python -c 'import importlib.util,labtwin_verify; assert labtwin_verify.number==10027 and importlib.util.find_spec("legacy_module") is None'
test ! -w /.labtwin-python/lib/python3.14/site-packages
test ! -e original.txt""","b")
    print("PASS: r7 private notebook, Python package and absolute launcher retained, new shared wheel is read-only to the member")
