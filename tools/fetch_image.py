"""Fetch the pinned public build inputs. Requires Python 3.11+ and requests.
No Docker daemon, repository access token, profiles or personal files are used.
"""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
import argparse
from pathlib import Path
import re
import tempfile
import time

import requests
from image import HERMES, COMMIT, WHEELS, SCIENCE, FONTS, hash_file

REPO="nousresearch/hermes-agent"
BASE="https://registry-1.docker.io/v2/"+REPO+"/"
TYPES=", ".join(["application/vnd.oci.image.index.v1+json","application/vnd.oci.image.manifest.v1+json",
                  "application/vnd.docker.distribution.manifest.v2+json","application/vnd.docker.distribution.manifest.list.v2+json"])

def token():
    r=requests.get("https://auth.docker.io/token",params={
        "service":"registry.docker.io","scope":"repository:"+REPO+":pull"},timeout=30)
    r.raise_for_status()
    return {"Authorization":"Bearer "+r.json()["token"],"Accept":TYPES}

def obtain(url,path,digest,size=None,registry=False):
    if path.is_file() and (size is None or path.stat().st_size==size) and (not digest or hash_file(path)==digest):
        return
    path.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=path.parent,prefix="verify-") as tmp:
        scratch=Path(tmp)/"stage"
        length=size or 0
        begin=0
        while True:
            end=min(length,begin+16*1024*1024)-1
            chunked=length>32*1024*1024
            for attempt in range(4):
                try:
                    headers=token() if registry else {}
                    if chunked:headers["Range"]=f"bytes={begin}-{end}"
                    with requests.get(url,headers=headers,timeout=(25,135),stream=True) as r:
                        if r.status_code==206:
                            if not chunked or r.headers.get("Content-Range")!=f"bytes {begin}-{end}/{length}":
                                raise ValueError("Unexpected byte range.")
                        elif r.status_code==200 and begin==0:
                            end=length-1
                        else:
                            raise OSError(f"HTTP status {r.status_code}")
                        with scratch.open("ab" if begin else "wb") as f:
                            f.seek(begin)
                            f.truncate()
                            for block in r.iter_content(1024*1024):
                                f.write(block)
                    if length and scratch.stat().st_size!=end+1:
                        raise OSError("Incomplete layer.")
                    break
                except (OSError,requests.RequestException,ValueError) as exc:
                    if attempt==3:raise RuntimeError(f"Could not fetch {path.name} ({type(exc).__name__}).") from None
                    time.sleep(2**attempt)
            begin=end+1
            if not length or begin>=length:break
        if digest and hash_file(scratch)!=digest: raise ValueError("Digest mismatch for "+path.name)
        scratch.replace(path)
        print("Fetched",path.name,flush=True)

def sha(descriptor):
    if not re.fullmatch("sha256:[0-9a-f]{64}",descriptor["digest"]):raise ValueError("Unexpected descriptor")
    return descriptor["digest"][7:]

def base_image(cache):
    import json
    idx=cache/"index.json"
    obtain(BASE+"manifests/sha256:"+HERMES,idx,HERMES,registry=True)
    amd=next(v for v in json.loads(idx.read_bytes())["manifests"] if v["platform"]["architecture"]=="amd64" and v["platform"]["os"]=="linux")
    manifest=cache/"manifest.json"
    obtain(BASE+"manifests/"+amd["digest"],manifest,sha(amd),amd["size"],True)
    data=json.loads(manifest.read_bytes())
    inputs={sha(d):d for d in [data["config"],*data["layers"]]}
    def download(item):
        h,d=item
        obtain(BASE+"blobs/"+d["digest"],cache/"oci/blobs/sha256"/h,h,d["size"],True)
    with ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(download,inputs.items()))

def dependencies(cache):
    obtain("https://github.com/larksuite/cli/releases/download/v1.0.101/lark-cli-1.0.101-linux-amd64.tar.gz",
           cache/"lark.tar.gz","39bdfb5e290bd81061117b66d994f2cdf160a23139ee7bb2e01301c4e3253334")
    # The release tool verifies the embedded commit and the selected Feishu file
    # tree, independent of nondeterministic GitHub ZIP timestamps and comments.
    obtain("https://codeload.github.com/NousResearch/hermes-official-plugins/zip/"+COMMIT,cache/"plugin.zip",None)
    for name,(path,checksum) in FONTS.items():
        obtain("https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004/"+path,cache/name,checksum)
    for filename,h in {**WHEELS,**SCIENCE}.items():
        p=cache/("science" if filename in SCIENCE else "wheels")/filename
        if p.is_file() and hash_file(p)==h:continue
        name,ver=filename.split("-")[:2]
        r=requests.get("https://pypi.org/pypi/"+name+"/"+ver+"/json",timeout=30)
        r.raise_for_status()
        item=next(f for f in r.json()["urls"] if f["filename"]==filename and f["digests"]["sha256"]==h)
        if not item["url"].startswith("https://files.pythonhosted.org/"):raise ValueError("Unexpected wheel source")
        obtain(item["url"],p,h)

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--cache",type=Path,required=True)
    parser.add_argument("--deps-only",action="store_true")
    args=parser.parse_args()
    cache=args.cache.resolve()
    from image import ROOT
    if cache==ROOT or cache.is_relative_to(ROOT):raise SystemExit("Choose a build cache outside the source tree.")
    if not args.deps_only:base_image(cache)
    dependencies(cache)
    print("Cache ready. Run tools/image.py to verify and assemble the archive.")
