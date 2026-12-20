"""Create a single, public Linux runtime from a closed set of verified inputs.

Only the Dockerfile, the offline packages directory and the public overlay can
enter the build context. Do not send a source checkout or robot directory to
the builder. The archive and dir: layout are for the manual GitHub publisher.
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
import tarfile
import time
import requests

import image
from fetch_image import dependencies


def debs(cache, target):
    lock = json.loads((image.OUT / "tex-packages.json").read_text("utf8"))
    if not lock:
        raise ValueError("No pinned TeX packages")
    target.mkdir()
    cache.mkdir(exist_ok=True,parents=True)

    def fetch(rel):
        path=PurePosixPath(rel)
        if not re.fullmatch(r"(?:security/)?pool/main/[a-zA-Z0-9_+./~-]+\.deb",rel) or ".." in path.parts:
            raise ValueError("Bad Debian path")
        size=lock[rel]["size"]
        sha=lock[rel]["sha256"]
        if not (0<size<200_000_000 and re.fullmatch("[0-9a-f]{64}",sha)):
            raise ValueError("Bad Debian descriptor")
        src=cache/rel
        if not (src.is_file() and src.stat().st_size==size and image.hash_file(src)==sha):
            src.parent.mkdir(exist_ok=True,parents=True)
            sub="debian-security/"+rel[9:] if rel.startswith("security/") else "debian/"+rel
            for base in ("https://deb.debian.org/","https://ftp.debian.org/",
                         "https://mirrors.kernel.org/","https://deb.debian.org/"):
                try:
                    with requests.get(base+sub,stream=True,timeout=(15,90)) as r:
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
    print("Verified",len(lock),"TeX packages.",flush=True)


def prepare(cache,context):
    if context.exists():raise ValueError("Need an empty build context")
    context.mkdir()
    recipe=(image.OUT/"Dockerfile").read_bytes()
    if not recipe.startswith(("FROM nousresearch/hermes-agent:v1.0.4@sha256:"+image.HERMES+"\n").encode()):
        raise ValueError("Base image does not match the approved reference")
    if image.LAYER_SHA.encode() not in recipe or image.TAG.rsplit(":",1)[1].encode() not in recipe:
        raise ValueError("Review the image tag or runtime label")
    dependencies(cache)
    raw,packed=image.overlay(cache)
    if hashlib.sha256(raw).hexdigest()!=image.LAYER_SHA:raise ValueError("Runtime layer digest mismatch")
    (context/"Dockerfile").write_bytes(recipe)
    (context/"overlay.tar.gz").write_bytes(packed)
    del raw,packed
    debs(cache/"debian",context/"packages")


def validate(tag):
    config=json.loads(subprocess.check_output(["docker","image","inspect",tag]))[0]
    labels=config["Config"]["Labels"]
    if (config["Os"]!="linux" or config["Architecture"]!="amd64" or
        labels.get("io.labrelay.runtime")!=image.LAYER_SHA or labels.get("io.labtwin.xelatex")!="bundled-v1" or
        labels.get("org.opencontainers.image.version")!=image.TAG.rsplit(":",1)[1]):
        raise ValueError("Runtime metadata failed validation")
    run=["docker","run","--rm","-i","--pull=never","--network=none","--read-only",
         "--security-opt=no-new-privileges","--cap-drop=ALL","--user=65534:65534",
         "--tmpfs","/tmp:rw,nodev,nosuid,noexec,size=192m,mode=1777","--workdir=/tmp",
         "--pids-limit=96","--cpus=2","--memory=1g","--entrypoint=/bin/sh",tag]
    style=image.hash_file(image.ROOT/"assets/tex/labtwin.sty")
    script=image.hash_file(image.ROOT/"assets/tex/compile.sh")
    subprocess.run([*run,"-ec",f"""
        test ! -f /opt/data/.env
        test ! -S /var/run/docker.sock
        test -f /opt/hermes/plugins/lab_shell/research.py
        test -f /opt/hermes/plugins/feishu/plugin.yaml
        printf '%s\\n' '{style}  /opt/hermes/plugins/lab_shell/labtwin.sty' '{script}  /opt/labrelay/tex/compile.sh' | sha256sum -c -
        HOME=/tmp PYTHONPATH=/opt/labtwin/science /opt/hermes/.venv/bin/python -B -c 'import lark_oapi, numpy, scipy, matplotlib'
    """],check=True,timeout=120)
    for name in ["short.tex","main.tex"]:
        result=subprocess.run([*run,"/opt/labrelay/tex/compile.sh"],check=True,
             input=(image.ROOT/"assets/tex"/name).read_bytes(),stdout=subprocess.PIPE,timeout=155)
        pdf=base64.b64decode(result.stdout,validate=True)
        if not pdf.startswith(b"%PDF-") or not pdf.rstrip().endswith(b"%%EOF"):
            raise ValueError("Malformed PDF")
        print("Verified offline XeLaTeX",name,len(pdf),"bytes",flush=True)


def stage(cache,output,prepare_only=False):
    cache,output=cache.resolve(),output.resolve()
    for directory in [cache,output]:
        if directory.is_relative_to(image.ROOT):
            raise ValueError("Keep staging areas outside the source tree")
    output.mkdir(parents=True,exist_ok=True)
    context=output/"context"
    prepare(cache,context)
    if prepare_only:return
    tag=image.TAG
    subprocess.run(["docker","build","--network=none","--platform","linux/amd64",
                    "--provenance=false","--sbom=false","--tag",tag,str(context)],check=True,timeout=1500)
    validate(tag)
    layout=output/"manifest"
    subprocess.run(["skopeo","copy","--format","v2s2","--dest-compress",
                    "docker-daemon:"+tag,"dir:"+str(layout)],check=True,timeout=900)
    raw=(layout/"manifest.json").read_bytes()
    manifest=json.loads(raw)
    for entry in [manifest["config"],*manifest["layers"]]:
        key=entry["digest"].removeprefix("sha256:")
        if not re.fullmatch("[0-9a-f]{64}",key):raise ValueError("Invalid SHA-256")
        file=layout/key
        if file.stat().st_size!=entry["size"] or image.hash_file(file)!=key:
            raise ValueError("Unexpected layer "+key)
    # GitHub's existing workflow expects this exact basename in a draft release.
    archive=output/"labrelay-hermes-amd64.tar"
    digest="sha256:"+image.sha(raw)
    # Reuse the compressed, verified blobs. A daemon-save tar with uncompressed
    # layers is too large for a single release asset.
    ref={"digest":digest,"mediaType":manifest["mediaType"],"size":len(raw),
         "annotations":{"io.containerd.image.name":tag,"org.opencontainers.image.ref.name":tag},
         "platform":{"os":"linux","architecture":"amd64"}}
    with tarfile.open(archive,"x",format=tarfile.USTAR_FORMAT) as t:
        image.add(t,"oci-layout",image.encode({"imageLayoutVersion":"1.0.0"}))
        image.add(t,"index.json",image.encode({"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[ref]}))
        image.add(t,"blobs/sha256/"+digest[7:],raw)
        folder="blobs/sha256/"
        image.add(t,"manifest.json",image.encode([{"Config":folder+manifest["config"]["digest"][7:],
            "RepoTags":[tag],"Layers":[folder+v["digest"][7:] for v in manifest["layers"]]}]))
        for key in sorted({v["digest"][7:] for v in [manifest["config"],*manifest["layers"]]}):
            with (layout/key).open("rb") as f:
                t.addfile(image.info(folder+key,(layout/key).stat().st_size),f)
    (output/"digest").write_text(digest,encoding="ascii")
    (output/"tag").write_text(tag.rsplit(":",1)[1],encoding="ascii")
    (output/"runtime.sha256").write_text(f"{image.hash_file(archive)}  {archive.name}\n",encoding="ascii",newline="\n")
    print("Verified release",tag,digest,"config",manifest["config"]["digest"],flush=True)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--cache",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--prepare-only",action="store_true")
    args=p.parse_args()
    stage(args.cache,args.output,args.prepare_only)
