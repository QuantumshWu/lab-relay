"""Assemble the public Feishu, science and template layers for the unified runtime.
The image has two halves. assets/image/base.Dockerfile is the full recipe of the
slow one: upstream Hermes, Debian packages and the locked dependencies below.
assets/image/Dockerfile adds the reviewed LabTwin files to its published digest,
so members only download that small layer. Uncompressed tar digests are verified,
independent of zlib versions.
No instance, developer profile or credential files are used as inputs.
"""
from __future__ import annotations
from pathlib import Path, PurePosixPath
import hashlib,io,gzip,json,tarfile,zipfile
ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/'assets/image'
LAYER_SHA='23e8e44924d59ee30b3d5fcbce4d3875cb811f55fe458a4d166835f22572bf5d'
HERMES='d4d5a7ccb8970eb225a094b96e310c3ab72f7ce271d79e9c54e91b5e7bf2bd7b'
TAG="ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-r13"
# The published base, and the locks() value it was built from. After any change
# to a lock or to base.Dockerfile, publish a new base under BASE_TAG first.
BASE="ghcr.io/quantumshwu/labrelay-hermes-feishu@sha256:11129de2183355e87b26ead928b76a3b9f2c399f7f23f5fff9e03d37d21ef57c"
BASE_LOCKS="85dcfa2b085325a943ff649338f069cc41464985340baa27e590eedba8171f1c"
BASE_TAG="ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-base1"
COMMIT="4ddf7c2c7ed6d4664e7c17b24f17c20e94225116"
PLUGIN='89ebf0637ba70f24949775133253d6fab6a81fd786c6776251eb230967b8f687'
LARK=('1.0.101','39bdfb5e290bd81061117b66d994f2cdf160a23139ee7bb2e01301c4e3253334')
# Each wheel is platform-independent. The base image already contains
# requests, Crypto, httpx, websockets, pypng, and qrcode 7.4.2.
WHEELS={
 'lark_oapi-1.7.5-py3-none-any.whl':'ff70fd5cdf436e26d80bf903fdd7a80cbdbd71981b87ce4c2aa49bb95fc96020',
 'requests_toolbelt-1.0.0-py2.py3-none-any.whl':'cccfdd665f0a24fcf4726e690f65639d272bb0637b9b92dfd91a5568ccf6bd06'}
SCIENCE=json.loads((OUT/'science.json').read_text(encoding='utf-8'))
DEBIAN=json.loads((OUT/'debian-packages.json').read_text(encoding='utf-8'))
FONTS={'NotoSansSC-Regular.otf':('Sans/SubsetOTF/SC/NotoSansSC-Regular.otf','faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9'),
       'OFL-NotoSansSC.txt':('LICENSE','6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2')}
def sha(data):return hashlib.sha256(data).hexdigest()
def hash_file(path):
    with path.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def encode(v):return json.dumps(v,separators=(",",":"),sort_keys=True).encode()
def info(name,size,mode=0o644):
    t=tarfile.TarInfo(name)
    t.mode=mode;t.size=size;t.mtime=0
    return t
def add(t,name,b):t.addfile(info(name,len(b)),io.BytesIO(b))
def safe(path):
    p=PurePosixPath(path)
    if p.is_absolute() or '..' in p.parts or '\\' in path or ':' in path:raise ValueError("Unexpected archive entry")
    return p.as_posix()
def locks():
    """One digest over every input of the base image, including its recipe."""
    recipe=[line for line in (OUT/'base.Dockerfile').read_text(encoding='utf-8').splitlines() if line and not line.startswith('#')]
    return sha(encode({"recipe":recipe,"hermes":HERMES,"debian":DEBIAN["packages"],"feishu":[COMMIT,PLUGIN],
                       "lark_cli":LARK,"wheels":WHEELS,"science":SCIENCE,"fonts":FONTS}))

def check_base():
    # Without this, an edited lock is silently ignored: the daily build only
    # adds files to whatever the pinned base already contains.
    if locks()!=BASE_LOCKS:
        raise ValueError("A dependency lock or base.Dockerfile differs from the published base. "
                         "Build and publish a new base, then update BASE and BASE_LOCKS (docs/image.md). Current locks: "+locks())

def dependencies(cache):
    # Verify the files by content, not a branch name or archive metadata.
    data={}
    with zipfile.ZipFile(cache/'plugin.zip') as z:
        if z.comment.decode()!=COMMIT:raise ValueError("Feishu revision mismatch")
        for n in sorted(z.namelist()):
            parts=n.split('/')[1:]
            if len(parts)<2 or parts[0]!='feishu' or 'tests' in parts or not parts[-1]:continue
            if parts[-1] in ['pytest.ini','.gitignore']:continue
            data['opt/hermes/plugins/'+safe('/'.join(parts))]=z.read(n)
    digest=sha(b"".join((n+"\n"+sha(b)+"\n").encode() for n,b in sorted(data.items())))
    if digest!=PLUGIN:raise ValueError('Plugin integrity '+digest)
    for name,h in WHEELS.items():
        w=cache/'wheels'/name
        if hash_file(w)!=h:raise ValueError("Wheel digest mismatch: "+name)
        with zipfile.ZipFile(w) as z:
            for f in z.namelist():
                if f.endswith('/'):continue
                path=safe(f)
                if not path.startswith(('lark_oapi/','requests_toolbelt/','lark_oapi-1.7.5.dist-info/','requests_toolbelt-1.0.0.dist-info/')):raise ValueError(path)
                data['opt/hermes/.venv/lib/python3.14/site-packages/'+path]=z.read(f)
    return office(data,cache/'lark.tar.gz')

def office(data,cli,scientific_cache=None):
    cache=scientific_cache or cli.parent
    for name,expected in SCIENCE.items():
        source=cache/'science'/name
        if hash_file(source)!=expected:raise ValueError("Scientific dependency checksum mismatch "+name)
        with zipfile.ZipFile(source) as z:
            for f in z.namelist():
                if f.endswith('/'):continue
                dest='opt/labtwin/science/'+safe(f)
                if dest in data:raise ValueError('Duplicate wheel file: '+dest)
                data[dest]=z.read(f)
    for name,(url,expected) in FONTS.items():
        font=cache/name
        if hash_file(font)!=expected:raise ValueError("Font source mismatch")
        data['usr/local/share/fonts/labtwin/'+name]=font.read_bytes()
    if hash_file(cli)!=LARK[1]:
        raise ValueError('Unverified official Linux x64 lark-cli '+LARK[0]+' release')
    with tarfile.open(cli) as src:
        data['usr/local/bin/lark-cli']=src.extractfile('lark-cli').read()
        data['opt/labrelay/LICENSE-lark-cli']=src.extractfile('LICENSE').read()
    return data

def overlay():
    # The base already holds the vendor runtime, science stack and Debian packages.
    # Only reviewed public software files are admitted to the incremental build.
    check_base()
    raw,packed=pack(managed_files())
    if sha(raw)!=LAYER_SHA:
        raise ValueError('Runtime layer content changed. Review the managed files before updating the pin: '+sha(raw))
    return raw,packed

def managed_files():
    data={}
    import export_plot
    theme=export_plot.THEME.read_bytes()
    data["opt/labtwin/science/zlc-plot.json"]=theme
    data["opt/labtwin/science/labplot.py"]=(ROOT/"assets/runner/labplot.py").read_bytes()
    data["opt/labtwin/science/labtwin.mplstyle"]=export_plot.matplotlibrc(json.loads(theme))
    data["opt/hermes/plugins/lab_shell/labtwin-plot.tex"]=export_plot.pgfplots(json.loads(theme))
    face=(ROOT/"assets/runner/Helvetica-Light.ttf").read_bytes()
    if sha(face)!="cd17c5157c4ab1fa2a6826338331ae14fedc687e2cc72bac95e1b94d8b933f94":
        raise ValueError("Unexpected ZLC figure font")
    data["usr/local/share/fonts/labtwin/Helvetica-Light.ttf"]=face
    data["usr/local/share/fonts/labtwin/NOTICE-LabTwin.txt"]=(ROOT/"THIRD-PARTY-NOTICES.txt").read_bytes()
    for file in ("runner/boot.py","runtime/policy/layer.py","runtime/policy/runner.py"):
        data["opt/labrelay/root/"+Path(file).name]=(ROOT/"assets"/file).read_bytes()
    data["usr/local/bin/labtwin"]=(ROOT/"assets/runner/labtwin").read_bytes()
    for name in ('feishu-scopes.json','FEISHU.md'):
        data['opt/labrelay/'+name]=(OUT/name).read_bytes()
    for name,out in {'delivery.py':'delivery.py','inbox.py':'inbox.py','cards.py':'cards.py','feishu_actions.py':'feishu_actions.py','lab_shell.py':'__init__.py',
                     'lab_shell.yaml':'plugin.yaml','feishu_link.py':'feishu_link.py',
                     'research.py':'research.py','audience.py':'audience.py','learning.py':'learning.py','live.py':'live.py','compile.sh':'compile.sh'}.items():
        data['opt/hermes/plugins/lab_shell/'+out]=(ROOT/'assets/runtime/policy'/name).read_bytes()
    data['opt/labrelay/tex/compile.sh']=(ROOT/'assets/runtime/policy/compile.sh').read_bytes()
    data['opt/hermes/plugins/lab_shell/labtwin.sty']=(ROOT/'assets/tex/labtwin.sty').read_bytes()
    for name in ('guard.py','bind_feishu.py','permission_batch.py','provider.py','worker.py','config.yaml','managed.env'):
        data['opt/labrelay/policy/'+name]=(ROOT/'assets/runtime/policy'/name).read_bytes()
    data['opt/labrelay/release.json']=encode({"image":TAG,"lark_cli":LARK[0],"science":SCIENCE,"fonts":FONTS,"hermes":HERMES,"feishu":COMMIT,"wheels":WHEELS})
    return data

def pack(data):
    raw=io.BytesIO()
    with tarfile.open(fileobj=raw,mode='w',format=tarfile.PAX_FORMAT) as t:
        for name,b in sorted(data.items()):t.addfile(info(name,len(b),0o755 if name in ("usr/local/bin/lark-cli","usr/local/bin/labtwin") else 0o644),io.BytesIO(b))
    raw=raw.getvalue()
    packed=gzip.compress(raw,compresslevel=6,mtime=0)
    return raw,packed

def make_archive(archive,raw,stream):
    tag=TAG
    manifest=json.loads(raw)
    digest="sha256:"+sha(raw)
    sizes={v["digest"][7:]:v["size"] for v in [manifest["config"],*manifest["layers"]]}
    # Reuse the compressed, verified blobs. A daemon-save tar with uncompressed
    # layers is too large for a single release asset.
    ref={"digest":digest,"mediaType":manifest["mediaType"],"size":len(raw),
         "annotations":{"io.containerd.image.name":tag,"org.opencontainers.image.ref.name":tag},
         "platform":{"os":"linux","architecture":"amd64"}}
    with tarfile.open(archive,"x",format=tarfile.USTAR_FORMAT) as t:
        add(t,"oci-layout",encode({"imageLayoutVersion":"1.0.0"}))
        add(t,"index.json",encode({"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[ref]}))
        add(t,"blobs/sha256/"+digest[7:],raw)
        folder="blobs/sha256/"
        add(t,"manifest.json",encode([{"Config":folder+manifest["config"]["digest"][7:],
            "RepoTags":[tag],"Layers":[folder+v["digest"][7:] for v in manifest["layers"]]}]))
        for key in sorted({v["digest"][7:] for v in [manifest["config"],*manifest["layers"]]}):
            with stream(key) as f:
                t.addfile(info(folder+key,sizes[key]),f)
