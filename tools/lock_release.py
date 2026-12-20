"""Prepare the portable EXE pin and offline archive from the published digest.

Requires a docker image save TAR with OCI blobs from a clean pull. Never
accept a repository name, download URL or build command from the TAR itself.
"""
import argparse
import hashlib
import json
import re
import tarfile
from pathlib import Path
import image

def pin(src,digest,output):
    if not re.fullmatch("sha256:[0-9a-f]{64}",digest):
        raise ValueError("Use the SHA256 manifest printed by the successful publisher")
    with tarfile.open(src,"r:") as t:
        def read(h):
            if not re.fullmatch("[0-9a-f]{64}",h):raise ValueError("Invalid blob ID")
            member=t.getmember("blobs/sha256/"+h)
            if not member.isfile():raise ValueError("Invalid OCI member")
            return t.extractfile(member)
        raw=read(digest[7:]).read()
        if "sha256:"+image.sha(raw)!=digest:raise ValueError("Wrong manifest")
        manifest=json.loads(raw)
        config=manifest["config"]["digest"]
        size=0
        for item in [manifest["config"],*manifest["layers"]]:
            h=item["digest"][7:]
            with read(h) as r:
                if hashlib.file_digest(r,"sha256").hexdigest()!=h or r.tell()!=item["size"]:
                    raise ValueError("Wrong content "+h)
            if item["digest"]!=config:size+=item["size"]
        cfg=json.loads(read(config[7:]).read())
        labels=cfg["config"]["Labels"]
        if (cfg["architecture"]!="amd64" or cfg["os"]!="linux" or
            labels["org.opencontainers.image.version"]!=image.TAG.rsplit(":",1)[1] or
            labels["io.labrelay.runtime"]!=image.LAYER_SHA or labels["io.labtwin.xelatex"]!="bundled-v1"):
            raise ValueError("Unexpected configuration")
        image.make_archive(output,raw,read)
    meta={"repository":image.TAG.rsplit(":",1)[0],"digest":digest,"config":config,
          "bytes":size,"archive_hash":image.hash_file(output)}
    print(json.dumps(meta,indent=2))
    return meta

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("input",type=Path)
    p.add_argument("--digest",required=True)
    p.add_argument("--output",required=True,type=Path)
    p.add_argument("--write-pin",action="store_true")
    args=p.parse_args()
    meta=pin(args.input,args.digest,args.output)
    if args.write_pin:
        (image.OUT/"channel.json").write_text(json.dumps(meta,indent=2)+"\n",encoding="utf8",newline="\n")
