"""Build one private Windows EXE from a Feishu organization invitation.

Maintainer only. The downloaded poster stays outside the project. Only the
validated QR content, display name, expiry and optional phone prefix enter the
private build. The public application, web assets and container stay generic.
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from urllib.parse import parse_qsl, urlsplit
import uuid

ROOT = Path(__file__).resolve().parents[1]
CHINA = dt.timezone(dt.timedelta(hours=8))


def invitation(url: str, expires: str, phone: str = "") -> dict:
    if not re.fullmatch(r"https://[a-z0-9][a-z0-9-]{0,62}\.feishu\.cn/invite/[a-zA-Z0-9_-]{1,128}\?[!-~]{1,768}", url):
        raise ValueError("需要飞书生成的机构邀请，不能使用群聊二维码或应用授权码。")
    u = urlsplit(url)
    if "#" in url or "\\" in url or re.search(r"%(?![a-fA-F0-9]{2})", url):
        raise ValueError("机构邀请格式异常。")
    args = parse_qsl(u.query, keep_blank_values=True, errors="strict", max_num_fields=2)
    params = dict(args)
    name = params.get("team_name", "")
    if len(args) != 2 or params.get("join") != "1" or not 1 <= len(name) <= 64 or not name.isprintable() or name.strip()!=name:
        raise ValueError("无法确认机构名称和加入标记。")
    if phone and not re.fullmatch(r"\+[1-9]\d{0,3}", phone):
        raise ValueError("请使用海报上的手机区号，例如 +86。")
    day = dt.date.fromisoformat(expires)
    if day.isoformat() != expires or day <= dt.datetime.now(CHINA).date():
        raise ValueError("请按海报填写还未到期的失效日期，格式为 YYYY-MM-DD。")
    return dict(format="LT.TeamInvite.v1", name=name, url=url, expires=expires, phone=phone)


def read_poster(path: Path, expires: str, phone: str) -> dict:
    from PIL import Image
    import zxingcpp
    with Image.open(path) as doc:
        if doc.width * doc.height > 32_000_000:
            raise ValueError("邀请海报过大。")
        codes = zxingcpp.read_barcodes(doc, formats=zxingcpp.BarcodeFormat.QRCode)
    if len(codes) != 1 or not codes[0].valid:
        raise ValueError("请提供只包含一个清晰机构二维码的飞书邀请海报。")
    return invitation(codes[0].text, expires, phone)


def build(profile: dict) -> None:
    cache = Path(os.environ["LOCALAPPDATA"]) / "LabRelay-build"
    cache.mkdir(parents=True, exist_ok=True)
    if cache.resolve().is_relative_to(ROOT):
        raise ValueError("私有构建目录必须位于源码库之外。")
    dest = ROOT / "dist" / "LabTwin.exe"
    version = json.loads((ROOT / "package.json").read_text(encoding="utf8"))["version"]
    if not re.fullmatch(r"\d+\.\d+\.\d+",version):
        raise ValueError("无效的版本号。")
    share=dest.with_name(f"LabTwin-{version}.exe")
    dest.parent.mkdir(parents=True, exist_ok=True)
    clean = {k:v for k,v in os.environ.items() if k not in {"LABRELAY_STAGE_DIR","LABTWIN_TEAM_FILE"}}
    subprocess.run(["node","tools/ui.mjs"], cwd=ROOT, env=clean, check=True)
    with tempfile.TemporaryDirectory(dir=cache, prefix="team-") as folder:
        tmp = Path(folder)
        source = tmp / "invite.json"
        source.write_text(json.dumps(profile,ensure_ascii=False,separators=(",",":")),encoding="utf8")
        env = dict(clean, LABTWIN_TEAM_FILE=str(source), LABRELAY_STAGE_DIR=folder)
        subprocess.run(["pwsh","-NoProfile","-File","tools/native.ps1","-Team"],cwd=ROOT,env=env,check=True)
        app = tmp / "LabTwin.exe"
        data = app.read_bytes()
        meta = json.loads(subprocess.check_output([app,"--image-info"],env=clean,timeout=20))
        if meta.get("teamInvite") is not True or source.read_bytes() not in data:
            raise RuntimeError("未能核实内置邀请，当前 EXE 保持不变。")
        if any(profile["url"].encode() in p.read_bytes() for p in (ROOT / "build/web").iterdir() if p.is_file()):
            raise RuntimeError("公共界面资源出现邀请地址，已停止。")
        subprocess.run([app,"--self-test"],cwd=tmp,env=clean,check=True,timeout=60,
                       creationflags=subprocess.CREATE_NO_WINDOW)
        staged = dest.with_name("LabTwin-" + uuid.uuid4().hex + ".tmp")
        try:
            shutil.copyfile(app, staged)
            if staged.read_bytes() != data:
                raise RuntimeError("复制失败。")
            os.replace(staged, dest)
            shutil.copyfile(dest,staged)
            os.replace(staged,share)
            digest=hashlib.sha256(data).hexdigest()
            checks="".join(f"{digest}  {item.name}\n" for item in (share,dest))
            (dest.parent/"SHA256SUMS.txt").write_text(checks,encoding="ascii")
        finally:
            staged.unlink(missing_ok=True)
    print("已生成实验室内部版",share,"·",profile["name"],"·",profile["expires"],"失效。请勿公开上传。")


def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("poster",type=Path)
    cli.add_argument("--expires",required=True,help="失效日期 YYYY-MM-DD")
    cli.add_argument("--phone",default="",help="仅在海报明确限制时填写，如 +86")
    args=cli.parse_args()
    try:
        file=args.poster.resolve(strict=True)
        if file.is_relative_to(ROOT):
            raise ValueError("请把邀请海报保存在源码库外。")
        profile=read_poster(file,args.expires,args.phone)
        build(profile)
    except ImportError:
        cli.error("打包机请先安装 Pillow 和 zxing-cpp。")
    except (UnicodeError, ValueError):
        cli.error("无法核实飞书机构邀请，请检查原始海报、有效期和手机号区号。")
    except (OSError, RuntimeError, subprocess.SubprocessError):
        cli.error("无法生成内部版本，请检查工具链和输出文件占用。")


if __name__=="__main__":
    main()
