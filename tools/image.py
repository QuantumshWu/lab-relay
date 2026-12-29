"""Build the container image of LabTwin and try it. assets/image/Dockerfile is the whole recipe.

  python -B tools/image.py build [name]     build it for this computer's processor and try it
  python -B tools/image.py pack <folder>    the same as the archive that gets published, with its part of channel.json
  python -B tools/image.py channel <folder> put both published parts under one tag and write channel.json

The workflow publish-runtime.yml runs pack on both kinds of processors, then channel.
"""
from pathlib import Path
import argparse
import base64
import hashlib
import json
import re
import subprocess
import tarfile

ROOT=Path(__file__).resolve().parents[1]
RECIPE=ROOT/"assets/image/Dockerfile"
REPOSITORY="ghcr.io/quantumshwu/labrelay-hermes-feishu"
VERSION=re.search(r"(?m)^ARG VERSION=(\S+)$",RECIPE.read_text("utf8"))[1]
TAG=REPOSITORY+":"+VERSION
PROCESSORS=("amd64","arm64")
# As tex.rs starts it for the PDF of an answer.
CLOSED=["--network=none","--read-only","--cap-drop=ALL","--security-opt=no-new-privileges","--user=65534:65534",
        "--tmpfs=/tmp:rw,nodev,nosuid,noexec,size=192m,mode=1777","--workdir=/tmp","--memory=1g","--pids-limit=96"]


def docker(*args,**more):
    return subprocess.run(["docker",*map(str,args)],check=True,**more)


def answer(*args):
    return docker(*args,stdout=subprocess.PIPE,timeout=300).stdout


def archive(folder,processor):
    return folder/f"labtwin-linux-{processor}-{VERSION}.tar"


def build(tag,*options):
    docker("buildx","build","--provenance=false","--sbom=false","--file",RECIPE,"--tag",tag,*options,ROOT)


def published():
    """The image that people have by now. Steps of the recipe that have not changed are taken from it, so that an
    update downloads only the others."""
    digest=json.loads((ROOT/"assets/image/channel.json").read_text("utf8"))["digest"]
    return [f"--cache-from=type=registry,ref={REPOSITORY}@{digest}"] if int(digest.removeprefix("sha256:"),16) else []


def attempt(tag):
    """What people and the other parts of LabTwin rely on, without a network. Gives the processor of the image."""
    image=json.loads(answer("image","inspect",tag))[0]
    labels=image["Config"]["Labels"]
    if (labels["org.opencontainers.image.title"],labels["org.opencontainers.image.version"])!=("LabTwin",VERSION):
        raise ValueError("Unexpected labels")
    if image["Config"].get("Entrypoint"):raise ValueError("The image must not start anything by itself")
    run=["run","--rm","-i","--pull=never"]
    docker(*run,"--network=none","--user=20000:20000","--env=HOME=/tmp","--entrypoint=/bin/bash",tag,"-euxc",TOOLS,timeout=300)
    docker(*run,*CLOSED,"--entrypoint=/usr/local/bin/python3",tag,"-IB","-c",DRAW,timeout=300)
    for name in ("short.tex","main.tex","plot.tex"):
        made=docker(*run,*CLOSED,"--entrypoint=/bin/sh",tag,"/opt/labrelay/tex/compile.sh",timeout=300,
                    input=(ROOT/"assets/tex"/name).read_bytes(),stdout=subprocess.PIPE).stdout
        pdf=base64.b64decode(made,validate=True)
        if not pdf.startswith(b"%PDF-") or not pdf.rstrip().endswith(b"%%EOF"):raise ValueError("Malformed PDF")
        print("Compiled",name,len(pdf),"bytes",flush=True)
    return image["Architecture"]


TOOLS='''
test "$(id -un) $(getent passwd 10000 | cut -d: -f1)" = "person robot"
for name in cmake curl ffmpeg ffprobe g++ gcc git lark-cli make node npm npx pdftotext pip python python3 rg ssh tmux xelatex xz; do
    command -v "$name" >/dev/null || { echo "Missing: $name" >&2; exit 1; }
done
# Whoever can read this file could read the access token in the environment of a running one.
test "$(stat -c %a:%U /usr/local/bin/lark-cli)" = 711:root
test ! -r /usr/local/bin/lark-cli
lark-cli --version
python3 -m pip check
python3 -c 'import lark_oapi,markdown_it,pillow_heif,pypdfium2,docx,openpyxl,pptx,pypdf,reportlab,scipy,xlsxwriter,tkinter'
# Environments that people made with an older image are bound to these two places.
test "$(python3 -c 'import sys;print(sys.executable,*sys.version_info[:2])')" = "/usr/local/bin/python3 3 14"
python3 -IBc 'import labplot;assert labplot.__file__=="/opt/labtwin/science/labplot.py"'
test -s /opt/labrelay/stock.db
'''
DRAW='''
import os,warnings
os.environ|={"HOME":"/tmp","MPLCONFIGDIR":"/tmp","MPLBACKEND":"Agg","MATPLOTLIBRC":"/opt/labtwin/science/labtwin.mplstyle"}
import labplot,matplotlib as mpl,matplotlib.pyplot as plt
from matplotlib.font_manager import findfont
warnings.simplefilter("error",UserWarning)
assert mpl.rcParams["xtick.direction"]=="in"
assert findfont("Helvetica Light",fallback_to_default=False).endswith("Helvetica-Light.ttf")
figure,ax=plt.subplots()
line,=ax.plot([0,1,2],[0,1,0])
assert line.get_color().lower()==labplot.cycle[0].lower()
ax.set_xlabel("脉冲时间 $t$ (μs)")
figure.savefig("/tmp/plot.png")
print("Drew a figure in the style of the lab")
'''


def pack(folder):
    folder.mkdir(parents=True,exist_ok=True)
    file=folder/"new.tar"
    build(TAG,"--cache-to=type=inline",*published(),f"--output=type=docker,dest={file}")
    docker("load","--input",file)
    processor=attempt(TAG)
    file=file.replace(archive(folder,processor))
    with tarfile.open(file) as tar:
        manifest,=json.load(tar.extractfile("index.json"))["manifests"]
        parts=json.load(tar.extractfile("blobs/sha256/"+manifest["digest"].removeprefix("sha256:")))
    with file.open("rb") as raw:whole=hashlib.file_digest(raw,"sha256").hexdigest()
    entry={"manifest":manifest["digest"],"config":parts["config"]["digest"],
           "bytes":sum(layer["size"] for layer in parts["layers"]),"archive_hash":whole}
    (folder/(processor+".json")).write_text(json.dumps(entry),encoding="utf8")
    print(file.name,json.dumps(entry,indent=2),flush=True)


def channel(folder):
    """A published tag is never replaced: every program out there names exactly what is behind it."""
    there=subprocess.run(["docker","buildx","imagetools","inspect",TAG],capture_output=True,text=True,timeout=300)
    if not there.returncode:raise SystemExit(TAG+" is published. A change of the image needs a new version in the Dockerfile.")
    if "not found" not in there.stderr:raise SystemExit("The registry does not answer: "+there.stderr)
    parts={name:json.loads((folder/(name+".json")).read_text("utf8")) for name in PROCESSORS}
    docker("buildx","imagetools","create","--tag",TAG,*(REPOSITORY+"@"+part["manifest"] for part in parts.values()))
    index=answer("buildx","imagetools","inspect","--raw",TAG)
    if {m["platform"]["architecture"]:m["digest"] for m in json.loads(index)["manifests"]}!={n:p["manifest"] for n,p in parts.items()}:
        raise ValueError("The registry holds something else")
    text=json.dumps({"repository":REPOSITORY,"digest":"sha256:"+hashlib.sha256(index).hexdigest(),**parts},indent=2)+"\n"
    (folder/"channel.json").write_text(text,encoding="utf8",newline="\n")
    print(text,flush=True)


if __name__=="__main__":
    cli=argparse.ArgumentParser(description=__doc__,formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("what",choices=("build","pack","channel"))
    cli.add_argument("where",nargs="?")
    args=cli.parse_args()
    if args.what=="build":
        name=args.where or "labtwin:trial"
        build(name,"--load")
        attempt(name)
    elif not args.where:cli.error("name the folder")
    else:(pack if args.what=="pack" else channel)(Path(args.where).resolve())
