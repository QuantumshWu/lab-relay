"""Create a single, public Linux runtime from a closed set of verified inputs.

By default this adds LabTwin's own files to the published base. With --base it
rebuilds that base from upstream Hermes and the locks, and checks it by running
the daily layer on top. Only a recipe, the offline packages directory and the
public overlay can enter a build context. Do not send a source checkout or robot
directory to the builder. The archive and dir: layout are for the manual GitHub
publisher. Use --local to build and check on your own PC without exporting.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path, PurePosixPath
import argparse
import base64
import hashlib
import json
import re
import shutil
import subprocess
import tempfile
import time
import requests

import image
from fetch_image import dependencies

TRIAL="labtwin-base-check:latest"


def debs(cache, target):
    lock = image.DEBIAN["packages"]
    stamp = image.DEBIAN["snapshot"]
    if not lock or not re.fullmatch(r"\d{8}T\d{6}Z",stamp):
        raise ValueError("No pinned Debian packages")
    target.mkdir()
    cache.mkdir(exist_ok=True,parents=True)

    def fetch(rel):
        path=PurePosixPath(rel)
        if not re.fullmatch(r"(?:security/)?pool/(?:updates/)?main/[a-zA-Z0-9_+./~-]+\.deb",rel) or ".." in path.parts:
            raise ValueError("Bad Debian path")
        size=lock[rel]["size"]
        sha=lock[rel]["sha256"]
        if not (0<size<200_000_000 and re.fullmatch("[0-9a-f]{64}",sha)):
            raise ValueError("Bad Debian descriptor")
        src=cache/rel
        if not (src.is_file() and src.stat().st_size==size and image.hash_file(src)==sha):
            src.parent.mkdir(exist_ok=True,parents=True)
            archive,file=("debian-security",rel[9:]) if rel.startswith("security/") else ("debian",rel)
            # Mirrors drop superseded versions. The dated archive keeps them.
            old=f"https://snapshot.debian.org/archive/{archive}/{stamp}/"
            for base in ("https://deb.debian.org/"+archive+"/",old,"https://mirrors.kernel.org/"+archive+"/",old):
                try:
                    with requests.get(base+file,stream=True,timeout=(15,90)) as r:
                        r.raise_for_status()
                        with tempfile.TemporaryDirectory(dir=src.parent) as td:
                            temp=Path(td)/"download"
                            with temp.open("xb") as f:
                                for chunk in r.iter_content(1024*1024):
                                    if f.write(chunk) and f.tell()>size:raise ValueError("oversize package")
                            if temp.stat().st_size==size and image.hash_file(temp)==sha:
                                temp.replace(src)
                                break
                except (requests.RequestException,OSError):
                    time.sleep(1)
            else:raise ValueError("No matching Debian package for "+rel)
        dest=target/path.name
        if dest.exists():raise ValueError("Repeated package name")
        shutil.copyfile(src,dest)
        return sha+"  "+dest.name+"\n"

    with ThreadPoolExecutor(max_workers=6) as pool:
        manifest=list(pool.map(fetch,sorted(lock)))
    (target/"SHA256SUMS").write_text("".join(manifest),encoding="ascii",newline="\n")
    print("Verified",len(lock),"Debian packages.",flush=True)


def prepare_base(cache,context):
    if context.exists():raise ValueError("Need an empty build context")
    context.mkdir()
    recipe=(image.OUT/"base.Dockerfile").read_bytes()
    if not re.search(rb"(?m)^FROM nousresearch/hermes-agent:\S+@sha256:"+image.HERMES.encode()+b"$",recipe):
        raise ValueError("Upstream image does not match the approved reference")
    dependencies(cache)
    (context/"Dockerfile").write_bytes(recipe)
    (context/"dependencies.tar.gz").write_bytes(image.pack(image.dependencies(cache))[1])
    debs(cache/"debian",context/"packages")


def prepare(context):
    if context.exists():raise ValueError("Need an empty build context")
    context.mkdir()
    recipe=(image.OUT/"Dockerfile").read_bytes()
    if not recipe.startswith(("FROM "+image.BASE+"\n").encode()):
        raise ValueError("Base image does not match the approved reference")
    if image.LAYER_SHA.encode() not in recipe or image.TAG.rsplit(":",1)[1].encode() not in recipe:
        raise ValueError("Review the image tag or runtime label")
    raw,packed=image.overlay()
    if hashlib.sha256(raw).hexdigest()!=image.LAYER_SHA:raise ValueError("Runtime layer digest mismatch")
    (context/"Dockerfile").write_bytes(recipe)
    (context/"overlay.tar.gz").write_bytes(packed)
    del raw,packed


def build(context,tag,label=None):
    subprocess.run(["docker","build","--network=none","--platform","linux/amd64","--provenance=false","--sbom=false",
                    *(["--label",label] if label else []),"--tag",tag,str(context)],check=True,timeout=1500)


def installed(tag):
    """A lock only means something if the image really contains that version."""
    probe='''
import json,subprocess
from importlib.metadata import distributions
debian=subprocess.check_output(["dpkg-query","-W","-f","${Package}_${Version}_${Architecture}\\n"],text=True).split()
python=[d.metadata["Name"]+"-"+d.version for d in distributions(path=["/opt/labtwin/science","/opt/hermes/.venv/lib/python3.14/site-packages"])]
print(json.dumps([debian,python,subprocess.check_output(["lark-cli","--version"],text=True,env={"HOME":"/tmp","PATH":"/usr/local/bin"})]))
'''
    debian,python,lark=json.loads(subprocess.run(["docker","run","--rm","-i","--pull=never","--network=none","--read-only",
        "--cap-drop=ALL","--user=65534:65534","--tmpfs","/tmp","--entrypoint=/usr/local/bin/python3",tag,"-"],
        input=probe.encode(),stdout=subprocess.PIPE,check=True,timeout=120).stdout)
    # A Debian file name leaves out the epoch of its version.
    have={re.sub(r"_\d+:","_",v) for v in debian}|{v.lower().replace("_","-") for v in python}
    want={rel.rsplit("/",1)[1][:-4] for rel in image.DEBIAN["packages"]}
    want|={"-".join(name.split("-")[:2]).lower().replace("_","-") for name in {**image.WHEELS,**image.SCIENCE}}
    missing=sorted(want-have)
    if image.LARK[0] not in lark:missing.append("lark-cli "+image.LARK[0])
    if missing:raise ValueError("The image does not contain the locked versions: "+", ".join(missing))
    print("Verified",len(want)+1,"locked dependencies in",tag,flush=True)


def validate(tag):
    config=json.loads(subprocess.check_output(["docker","image","inspect",tag]))[0]
    labels=config["Config"]["Labels"]
    if (config["Os"]!="linux" or config["Architecture"]!="amd64" or
        labels.get("io.labrelay.runtime")!=image.LAYER_SHA or labels.get("io.labtwin.xelatex")!="bundled-v1" or
        labels.get("org.opencontainers.image.version")!=image.TAG.rsplit(":",1)[1]):
        raise ValueError("Runtime metadata failed validation")
    installed(tag)
    run=["docker","run","--rm","-i","--pull=never","--network=none","--read-only",
         "--security-opt=no-new-privileges","--cap-drop=ALL","--user=65534:65534",
         "--tmpfs","/tmp:rw,nodev,nosuid,noexec,size=192m,mode=1777","--workdir=/tmp",
         "--pids-limit=96","--cpus=2","--memory=1g","--entrypoint=/bin/sh",tag]
    style=image.hash_file(image.ROOT/"assets/tex/labtwin.sty")
    script=image.hash_file(image.ROOT/"assets/runtime/policy/compile.sh")
    subprocess.run([*run,"-ec",f"""
        test ! -f /opt/data/.env
        test ! -S /var/run/docker.sock
        test -f /opt/hermes/plugins/lab_shell/research.py
        test -f /opt/hermes/plugins/feishu/plugin.yaml
        test -s /opt/labrelay/stock.db
        test -x /usr/local/bin/labtwin
        test -f /opt/labrelay/root/runner.py
        test -f /opt/labrelay/root/boot.py
        printf '%s\\n' '{style}  /opt/hermes/plugins/lab_shell/labtwin.sty' '{script}  /opt/labrelay/tex/compile.sh' | sha256sum -c -
        export HOME=/tmp PYTHONPATH=/opt/labtwin/science MPLBACKEND=Agg MATPLOTLIBRC=/opt/labtwin/science/labtwin.mplstyle
        # What the model is told about its environment (ROLE in native/src/model.rs).
        /opt/hermes/.venv/bin/python -B -c 'import lark_oapi, numpy, scipy, matplotlib, pypdf, openpyxl, docx, pptx, lxml, requests'
        for tool in xelatex ffmpeg gcc g++ make git node npm; do command -v "$tool" >/dev/null; done
        test -x /opt/hermes/tools/chromium-*/chrome-linux64/chrome
        /usr/local/bin/python3 -B - <<'PY'
import labplot, matplotlib as mpl, matplotlib.pyplot as plt, warnings
from matplotlib.font_manager import findfont
warnings.simplefilter("error", UserWarning)
assert mpl.rcParams["xtick.direction"]=="in"
assert findfont("Helvetica Light",fallback_to_default=False).endswith("Helvetica-Light.ttf")
fig,ax=plt.subplots()
line,=ax.plot([0,1,2],[0,1,0])
assert line.get_color().lower()==labplot.cycle[0].lower()
ax.set_xlabel("脉冲时间 $t$ (μs)")
fig.savefig("/tmp/plot.png")
PY
    """],check=True,timeout=120)
    for name in ["short.tex","main.tex","plot.tex"]:
        result=subprocess.run([*run,"/opt/labrelay/tex/compile.sh"],check=True,
             input=(image.ROOT/"assets/tex"/name).read_bytes(),stdout=subprocess.PIPE,timeout=155)
        pdf=base64.b64decode(result.stdout,validate=True)
        if not pdf.startswith(b"%PDF-") or not pdf.rstrip().endswith(b"%%EOF"):
            raise ValueError("Malformed PDF")
        print("Verified offline XeLaTeX",name,len(pdf),"bytes",flush=True)


def published(tag):
    found=subprocess.run(["docker","buildx","imagetools","inspect","--raw",tag],capture_output=True,text=True,timeout=120)
    if found.returncode and "not found" not in found.stderr:
        raise RuntimeError("Could not ask the registry about "+tag)
    return not found.returncode


def trial(tag,context):
    """Run today's LabTwin layer on a new base before anyone publishes it."""
    context.mkdir()
    recipe=(image.OUT/"Dockerfile").read_text("utf8")
    (context/"Dockerfile").write_text(recipe.replace("FROM "+image.BASE+"\n","FROM "+tag+"\n",1),encoding="utf8",newline="\n")
    (context/"overlay.tar.gz").write_bytes(image.pack(image.managed_files())[1])
    try:
        build(context,TRIAL)
        validate(TRIAL)
    finally:subprocess.run(["docker","image","rm",TRIAL],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)


def stage(cache,output,base=False,local=False,prepare_only=False,reuse=False):
    cache,output=cache.resolve(),output.resolve()
    for directory in [cache,output]:
        if directory.is_relative_to(image.ROOT):
            raise ValueError("Keep staging areas outside the source tree")
    output.mkdir(parents=True,exist_ok=True)
    tag=image.BASE_TAG if base else image.TAG
    exists=not local and not prepare_only and published(tag)
    if exists and (base or not reuse):
        raise SystemExit(tag+" is already published. Every image change needs a new tag.")
    if exists:
        # An offline TAR for a release must hold the manifest the EXE already pins.
        source=["--preserve-digests","docker://"+tag]
    else:
        context=output/"context"
        if base:prepare_base(cache,context)
        else:prepare(context)
        if prepare_only:return
        build(context,tag,"io.labrelay.locks="+image.locks() if base else None)
        if base:trial(tag,output/"trial")
        else:validate(tag)
        if local:return
        source=["--format","v2s2","--dest-compress","docker-daemon:"+tag]
    layout=output/"manifest"
    subprocess.run(["skopeo","copy",*source,"dir:"+str(layout)],check=True,timeout=900)
    raw=(layout/"manifest.json").read_bytes()
    manifest=json.loads(raw)
    for entry in [manifest["config"],*manifest["layers"]]:
        key=entry["digest"].removeprefix("sha256:")
        if not re.fullmatch("[0-9a-f]{64}",key):raise ValueError("Invalid SHA-256")
        file=layout/key
        if file.stat().st_size!=entry["size"] or image.hash_file(file)!=key:
            raise ValueError("Unexpected layer "+key)
    digest="sha256:"+image.sha(raw)
    (output/"digest").write_text(digest,encoding="ascii")
    (output/"tag").write_text(tag.rsplit(":",1)[1],encoding="ascii")
    if base:
        print(f'Pin this base in tools/image.py and as the first line of assets/image/Dockerfile:\n'
              f'BASE="{tag.rsplit(":",1)[0]}@{digest}"\nBASE_LOCKS="{image.locks()}"',flush=True)
        return
    # GitHub's existing workflow expects this exact basename in a draft release.
    archive=output/"labrelay-hermes-amd64.tar"
    image.make_archive(archive,raw,lambda key:(layout/key).open("rb"))
    (output/"runtime.sha256").write_text(f"{image.hash_file(archive)}  {archive.name}\n",encoding="ascii",newline="\n")
    print("Verified release",tag,digest,"config",manifest["config"]["digest"],flush=True)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--cache",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--base",action="store_true",help="Rebuild the base from upstream Hermes and the locks")
    p.add_argument("--local",action="store_true",help="Build and check here, without exporting a manifest")
    p.add_argument("--reuse-published",action="store_true",help="Make the offline TAR from an existing tag")
    p.add_argument("--prepare-only",action="store_true")
    args=p.parse_args()
    stage(args.cache,args.output,args.base,args.local,args.prepare_only,args.reuse_published)
