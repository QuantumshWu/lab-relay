"""Refresh assets/image/debian-packages.json: XeLaTeX plus pending security updates.

apt resolves the packages inside the pinned upstream Hermes image, against one
snapshot of Debian's archive, so every locked file stays downloadable after it
is superseded on the mirrors. Nothing is installed and no image is changed.
Run it after changing HERMES in image.py, or when Debian ships security fixes.
"""
import argparse
import json
import subprocess
import time

import image

UPSTREAM="nousresearch/hermes-agent@sha256:"+image.HERMES
RESOLVE=r'''
import glob,json,re,subprocess,sys,urllib.parse
stamp,names=json.loads(sys.argv[1])
site="http://snapshot.debian.org/archive/"
option="[check-valid-until=no signed-by=/usr/share/keyrings/debian-archive-keyring.pgp]"
suite=re.search(r"VERSION_CODENAME=(\w+)",open("/etc/os-release").read())[1]
fixes=f"deb {option} {site}debian-security/{stamp} {suite}-security main\n"
subprocess.check_call("rm -rf /etc/apt/sources.list.d/*",shell=True)
open("/etc/apt/security.list","w").write(fixes)
open("/etc/apt/sources.list","w").write(fixes+"".join(f"deb {option} {site}debian/{stamp} {s} main\n" for s in (suite,suite+"-updates")))
apt=["apt-get","-qq","-y","--no-install-recommends","-o","Acquire::Retries=4"]
subprocess.check_call([*apt,"update"],stdout=sys.stderr)
known={}
for path in glob.glob("/var/lib/apt/lists/*_Packages*"):
    text=subprocess.check_output(["/usr/lib/apt/apt-helper","cat-file",path],text=True)
    for record in text.split("\n\n"):
        field=dict(re.findall(r"(?m)^(Filename|Size|SHA256): (.+)$",record))
        if field:known[field["Filename"]]={"sha256":field["SHA256"],"size":int(field["Size"])}
packages={}
# Only the security suite may replace what the upstream image already contains.
for command in (["-o","Dir::Etc::sourcelist=/etc/apt/security.list","dist-upgrade"],["install",*names]):
    for url in re.findall(r"(?m)^'([^']+)'",subprocess.check_output([*apt,"--print-uris",*command],text=True)):
        archive,rel=re.fullmatch(re.escape(site)+r"(debian|debian-security)/\w+/(.+)",urllib.parse.unquote(url)).groups()
        packages[("security/" if archive=="debian-security" else "")+rel]=known[rel]
print(json.dumps(packages))
'''


def resolve(stamp,names):
    raw=subprocess.run(["docker","run","--rm","-i","--user=0:0","--entrypoint=/usr/bin/python3",UPSTREAM,
                        "-",json.dumps([stamp,names])],input=RESOLVE.encode(),stdout=subprocess.PIPE,check=True,timeout=600).stdout
    return json.loads(raw)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--snapshot",default=time.strftime("%Y%m%dT%H%M%SZ",time.gmtime()),help="UTC time in Debian's archive")
    args=p.parse_args()
    old=image.DEBIAN["packages"]
    new=resolve(args.snapshot,image.DEBIAN["requested"])
    lock={"snapshot":args.snapshot,"requested":image.DEBIAN["requested"],"packages":new}
    (image.OUT/"debian-packages.json").write_text(json.dumps(lock,indent=2,sort_keys=True)+"\n",encoding="utf8",newline="\n")
    for sign,rows in (("+",new.keys()-old.keys()),("-",old.keys()-new.keys())):
        for rel in sorted(rows):print(sign,rel.rsplit("/",1)[1])
    print(len(new),"packages locked. Publish a new base before the next runtime image (docs/image.md).")
