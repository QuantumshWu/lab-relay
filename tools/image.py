"""Build an offline, credential-free runtime from digest-pinned public artifacts.
Usage: python tools/image.py --cache <external dir> [--archive <output.tar>]
Does not read project instances, user preferences, Git remotes or authentication.
"""
from __future__ import annotations
from pathlib import Path, PurePosixPath
import argparse,hashlib,io,gzip,json,tarfile,zipfile
ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/'assets/image'
LAYER_SHA='4a4c2c3597c64327f4ffb094ea46af35d9f989be0a52aa7de54c53311390ba49'
ARCHIVE_SHA='833faad8c1e3741933664477a43878eccc2e341f00ff328a553b6626a677216d'
MANIFEST_SHA='dbe67e017550e7d927cc581e4d178729ad66185c7400d7a87f298ca024d8ba48'
HERMES='d4d5a7ccb8970eb225a094b96e310c3ab72f7ce271d79e9c54e91b5e7bf2bd7b'
TAG="labrelay/hermes-feishu:1.0.4-2.0.1-r1"
COMMIT="4ddf7c2c7ed6d4664e7c17b24f17c20e94225116"
# Each wheel is platform-independent. The base image already contains
# requests, Crypto, httpx, websockets, pypng, and qrcode 7.4.2.
WHEELS={
 'lark_oapi-1.7.5-py3-none-any.whl':'ff70fd5cdf436e26d80bf903fdd7a80cbdbd71981b87ce4c2aa49bb95fc96020',
 'requests_toolbelt-1.0.0-py2.py3-none-any.whl':'cccfdd665f0a24fcf4726e690f65639d272bb0637b9b92dfd91a5568ccf6bd06'}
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
def overlay(cache):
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
    if digest!='89ebf0637ba70f24949775133253d6fab6a81fd786c6776251eb230967b8f687':raise ValueError('Plugin integrity '+digest)
    for name,h in WHEELS.items():
        w=cache/'wheels'/name
        if hash_file(w)!=h:raise ValueError("Wheel digest mismatch: "+name)
        with zipfile.ZipFile(w) as z:
            for f in z.namelist():
                if f.endswith('/'):continue
                path=safe(f)
                if not path.startswith(('lark_oapi/','requests_toolbelt/','lark_oapi-1.7.5.dist-info/','requests_toolbelt-1.0.0.dist-info/')):raise ValueError(path)
                data['opt/hermes/.venv/lib/python3.14/site-packages/'+path]=z.read(f)
    data['opt/labrelay/release.json']=encode({"image":TAG,"hermes":HERMES,"feishu":COMMIT,"wheels":WHEELS})
    raw=io.BytesIO()
    with tarfile.open(fileobj=raw,mode='w',format=tarfile.PAX_FORMAT) as t:
        for name,b in sorted(data.items()):add(t,name,b)
    raw=raw.getvalue()
    packed=gzip.compress(raw,compresslevel=6,mtime=0)
    OUT.mkdir(exist_ok=True)
    layer=OUT/'overlay.tar.gz'
    if sha(packed)!=LAYER_SHA:
        # gzip headers/zlib implementations can vary between Python releases.
        # Reuse only the *identical*, pinned and byte-for-byte verified payload.
        if not layer.is_file() or hash_file(layer)!=LAYER_SHA or gzip.decompress(layer.read_bytes())!=raw:
            raise ValueError("Overlay differs from the pinned release. Check dependencies or Python/zlib.")
        packed=layer.read_bytes()
    if not layer.exists() or layer.read_bytes()!=packed:
        layer.write_bytes(packed)
    recipe=(
        f'FROM nousresearch/hermes-agent:v1.0.4@sha256:{HERMES}\n'
        'ADD overlay.tar.gz /\n'
        'ENV HERMES_DISABLE_LAZY_INSTALLS=1\n'
        f'LABEL org.opencontainers.image.title="LabRelay Hermes Feishu" org.opencontainers.image.version="{TAG.split(":")[1]}" io.labrelay.runtime="{sha(raw)}"\n'
    )
    dockerfile=OUT/'Dockerfile'
    if not dockerfile.exists() or dockerfile.read_bytes()!=recipe.encode():
        dockerfile.write_bytes(recipe.encode())
    print("LabRelay layer",len(packed),"bytes, diff ID",sha(raw))
    return raw,packed

def archive(cache,out,raw,packed):
    idx=(cache/'index.json').read_bytes()
    if sha(idx)!=HERMES:raise ValueError("Base index mismatch")
    md=next(x['digest'] for x in json.loads(idx)['manifests'] if x['platform']['architecture']=='amd64')
    m=(cache/'manifest.json').read_bytes()
    if 'sha256:'+sha(m)!=md:raise ValueError("amd64 manifest mismatch")
    manifest=json.loads(m);base=cache/'oci/blobs/sha256'
    for layer in [manifest['config']]+manifest['layers']:
        f=base/layer['digest'][7:]
        if f.stat().st_size!=layer['size'] or hash_file(f)!=f.name:raise ValueError('Layer digest mismatch')
    cfg=json.loads((base/manifest['config']['digest'][7:]).read_bytes())
    if cfg['architecture']!='amd64' or cfg['os']!='linux':raise ValueError("Expected linux/amd64")
    cfg['config']['Env']=[e for e in cfg['config']['Env'] if not e.startswith('HERMES_DISABLE_LAZY_INSTALLS=')]+['HERMES_DISABLE_LAZY_INSTALLS=1']
    cfg['config'].setdefault('Labels',{}).update({'org.opencontainers.image.title':'LabRelay Hermes Feishu',
        'org.opencontainers.image.version':TAG.split(':')[1],'io.labrelay.runtime':sha(raw)})
    cfg['rootfs']['diff_ids'].append('sha256:'+sha(raw))
    cfg['history'].append({'created_by':'LabRelay: add pinned Feishu plugin and SDK files'})
    config=encode(cfg)
    manifest['config'].update(digest='sha256:'+sha(config),size=len(config))
    manifest['layers'].append(dict(digest='sha256:'+sha(packed),size=len(packed),mediaType='application/vnd.docker.image.rootfs.diff.tar.gzip'))
    manifest_bytes=encode(manifest)
    if sha(manifest_bytes)!=MANIFEST_SHA:raise ValueError("Release manifest mismatch")
    index={'schemaVersion':2,'mediaType':'application/vnd.oci.image.index.v1+json','manifests':[{
        'mediaType':manifest['mediaType'],'digest':'sha256:'+sha(manifest_bytes),'size':len(manifest_bytes),'platform':{'architecture':'amd64','os':'linux'},
        'annotations':{'io.containerd.image.name':'docker.io/'+TAG,'org.opencontainers.image.ref.name':TAG}}]}
    compat=[dict(Config='blobs/sha256/'+sha(config),RepoTags=[TAG],Layers=['blobs/sha256/'+l['digest'][7:] for l in manifest['layers']])]
    with tarfile.open(out,'x',format=tarfile.USTAR_FORMAT) as t:
        add(t,'index.json',encode(index));add(t,'oci-layout',encode({'imageLayoutVersion':'1.0.0'}));add(t,'manifest.json',encode(compat))
        for b in (config,manifest_bytes,packed):add(t,'blobs/sha256/'+sha(b),b)
        for key in sorted(set(l['digest'][7:] for l in manifest['layers'][:-1])):
            f=base/key
            with f.open('rb') as stream:t.addfile(info('blobs/sha256/'+key,f.stat().st_size),stream)
    digest=hash_file(out)
    if digest!=ARCHIVE_SHA:raise ValueError("Archive SHA mismatch. Do not distribute this file.")
    print("Archive",out,"SHA256",digest,"manifest",sha(manifest_bytes))
if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cache',type=Path,required=True)
    parser.add_argument('--archive',type=Path)
    a=parser.parse_args()
    raw,packed=overlay(a.cache)
    if a.archive:archive(a.cache,a.archive,raw,packed)
