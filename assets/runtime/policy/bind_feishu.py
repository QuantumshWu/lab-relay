"""Interactive setup for one dedicated home. Never run through the agent's pipes."""
from __future__ import annotations
import base64
import getpass
import gzip
import contextlib
import io
import json
import urllib.parse
import logging
import os
from pathlib import Path
import re
import sys
import tempfile
import warnings

import guard


class SetupError(Exception):
    """Only constant, non-sensitive messages may cross this boundary."""


def existing(path):
    if path.is_symlink() or not path.is_file():
        raise SetupError("请检查此实例的本地配置文件。")
    raw = path.read_bytes()
    values = guard.read_env(path, 20)
    if any("\n" in v or "\r" in v for v in values.values()):
        raise SetupError("配置有多行值，请先在本机核对。")
    if values.get("FEISHU_GROUP_POLICY", "").lower() not in ("", "allowlist", "open"):
        raise SetupError("本实例有自定义群策略。请先核对是否允许启用群内点名。")
    return raw, values


def save(path, before, previous, credentials):
    app = credentials.get("app_id") or ""
    secret = credentials.get("app_secret") or ""
    domain = credentials.get("domain", "feishu")
    if not re.fullmatch(r"cli_[A-Za-z0-9_-]{1,120}", app) or domain not in ("feishu", "lark"):
        raise SetupError("应用 ID 或区域无效。请核对原应用。")
    if not re.fullmatch(r"[A-Za-z0-9_./+=~-]{1,512}", secret):
        raise SetupError("请核对应用凭据格式。")
    if previous.get("FEISHU_APP_ID") not in (None, "", app):
        raise SetupError("当前实例已绑定其他应用。请核对原应用，或为新应用单独建档。")
    values = {"FEISHU_APP_ID": app, "FEISHU_APP_SECRET": secret, "FEISHU_DOMAIN": domain,
              "FEISHU_CONNECTION_MODE": "websocket", "FEISHU_GROUP_POLICY": "allowlist",
              "FEISHU_REQUIRE_MENTION": "true", "FEISHU_ALLOW_BOTS": "none",
              "FEISHU_ALLOW_ALL_USERS": "false", "GATEWAY_ALLOW_ALL_USERS": "false"}
    # The official QR response carries the registering *user's* app-specific
    # Open ID. Never use the bot ID. The owner reviews the list in LabRelay.
    member = credentials.get("open_id") or ""
    if (not previous.get("FEISHU_ALLOWED_USERS") and member != credentials.get("bot_open_id")
            and re.fullmatch(r"ou_[a-zA-Z0-9_-]{1,125}", member)):
        values["FEISHU_ALLOWED_USERS"] = member
    from dotenv.parser import parse_stream
    old = before.decode("utf-8-sig")
    preserved = []
    for item in parse_stream(io.StringIO(old)):
        if item.error or (item.value is not None and ("\r" in item.value or "\n" in item.value)):
            raise SetupError("已有配置需要先在本机核对。")
        if item.key not in values:
            preserved.append(item.original.string)
    prefix = "".join(preserved)
    if prefix and not prefix.endswith("\n"):
        prefix += "\n"
    new = prefix + "".join(k + "=" + v + "\n" for k, v in values.items())
    stage = None
    try:
        with tempfile.NamedTemporaryFile(mode="wb", prefix=".feishu-", dir=path.parent, delete=False) as stream:
            stage = Path(stream.name)
            stream.write(new.encode("utf8"))
            stream.flush()
            os.fsync(stream.fileno())
        verified = guard.read_env(stage, 20)
        if any(verified.get(k) != v for k, v in {**previous, **values}.items()):
            raise SetupError("配置复核失败，已有文件保持不变。")
        if path.is_symlink() or path.read_bytes() != before:
            raise SetupError("已有配置发生变化。请核对后继续。")
        os.replace(stage, path)
    finally:
        if stage is not None:
            stage.unlink(missing_ok=True)


def bind(path, register, probe, ask=input, hidden=getpass.getpass):
    raw, values = existing(path)
    app = values.get("FEISHU_APP_ID")
    print("\nLabRelay · 飞书绑定\n凭据仅写入当前实例。请核对机构，绑定后仍需在窗口确认成员名单。")
    if app:
        print("此实例已有应用。按回车保留绑定，输入 1 可更新同一应用的凭据。")
    else:
        print("1  复用已有飞书应用\n2  扫码创建新应用（请先确认尚未创建）\n回车退出")
    mode = ask("选择 > ").strip()
    if mode == "1":
        key = app or ask("App ID > ").strip()
        if not re.fullmatch(r"cli_[A-Za-z0-9_-]{1,120}", key):
            raise SetupError("请核对飞书 App ID。")
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)
            secret = hidden("App Secret（不回显） > ").strip()
        domain = values.get("FEISHU_DOMAIN") or "feishu"
        if not secret or domain not in ("feishu", "lark") or not probe(key, secret, domain):
            raise SetupError("未通过飞书核验。请核对网络、应用凭据及机器人能力，原配置不变。")
        creds = {"app_id": key, "app_secret": secret, "domain": domain}
    elif mode == "2" and not app:
        if values.get("FEISHU_APP_SECRET") or values.get("FEISHU_ALLOWED_USERS"):
            raise SetupError("发现旧应用的数据，请先核对原绑定，未创建新应用。")
        creds = register()
        if not creds:
            raise SetupError("扫码未返回完整结果。请先在飞书后台查看是否已创建，避免重复扫码。")
    elif not mode and app and values.get("FEISHU_APP_SECRET"):
        return
    else:
        raise SetupError("已取消，原配置不变。")
    save(path, raw, values, creds)


def api():
    sys.path.insert(0, str(guard.CORE))
    from plugins.feishu.adapter import qr_register, probe_bot
    return qr_register, probe_bot


def equipped(url):
    """The address of the scan with our list in it. Feishu then creates the application with these permissions, for the person
    who scans, and nothing is left to ask for afterwards. `addons` is what Feishu's own SDK sends (lark_oapi.scene.registration)."""
    wanted = json.loads(Path(__file__).with_name("feishu-scopes.json").read_text("utf-8"))["scopes"]["tenant"]
    packed = gzip.compress(json.dumps({"scopes": {"tenant": wanted}}, separators=(",", ":")).encode(), mtime=0)
    return url + ("&" if "?" in url else "?") + "addons=" + base64.urlsafe_b64encode(packed).decode().rstrip("=")


def connect(request, api_module, send_qr):
    """The desktop sends a single request on stdin. Secrets stay in this process."""
    mode = request.get("mode")
    path = guard.HOME / ".env"
    raw, values = existing(path)
    previous = values.get("FEISHU_APP_ID")
    if mode == "manual":
        app, secret = request["appId"].strip(), request["secret"].strip()
        if (previous and previous != app) or not re.fullmatch(r"cli_[A-Za-z0-9_-]{1,120}", app):
            raise SetupError("请核对现有应用 ID。")
        if not re.fullmatch(r"[A-Za-z0-9_./+=~-]{1,512}", secret):
            raise SetupError("请核对应用凭据格式。")
        if not api_module.probe_bot(app, secret, "feishu"):
            raise SetupError("飞书未能核实此应用。请检查机器人能力、凭据和网络。")
        creds = {"app_id":app,"app_secret":secret,"domain":"feishu"}
    elif mode == "qr":
        if previous or values.get("FEISHU_APP_SECRET") or values.get("FEISHU_ALLOWED_USERS"):
            raise SetupError("已有应用或授权记录，请复用本实例原应用。")
        api_module._init_registration("feishu")
        begin = api_module._begin_registration("feishu")
        url = equipped(begin["qr_url"])
        parsed = urllib.parse.urlsplit(url)
        if (parsed.scheme != "https" or parsed.netloc not in ("accounts.feishu.cn", "open.feishu.cn")
                or not url.isascii() or len(url) > 2300 or "\\" in url or any(c.isspace() for c in url)):
            raise SetupError("未获得可核对的飞书官方扫码地址。")
        send_qr(url)
        creds = api_module._poll_registration(device_code=begin["device_code"],
                interval=begin["interval"],expire_in=min(600, begin["expire_in"]),domain="feishu")
        if not creds:
            raise SetupError("未收到授权结果。请先查看飞书后台，避免重复创建应用。")
    else:
        raise SetupError("请选择如何绑定飞书。")
    save(path, raw, values, creds)


def gui():
    if os.geteuid() == 0 or os.environ.get("HERMES_HOME") != str(guard.HOME):
        return 2
    output = sys.stdout
    logging.disable(logging.CRITICAL)
    def report(obj):
        print("LABRELAY_BIND "+json.dumps(obj, ensure_ascii=False), file=output, flush=True)
    try:
        request = json.loads(sys.stdin.buffer.readline(8192))
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            sys.path.insert(0, str(guard.CORE))
            from plugins.feishu import adapter
            connect(request, adapter, lambda url:report({"qr":url}))
        report({"ok":True})
        return 0
    except SetupError as e:
        report({"error":str(e)})
    except Exception:
        report({"error":"飞书连接未完成。请核对网络及应用状态。"})
    return 1


def main():
    if (not sys.stdin.isatty() or not sys.stdout.isatty() or os.geteuid() == 0
            or os.environ.get("HERMES_HOME") != str(guard.HOME)):
        return 2
    logging.disable(logging.CRITICAL)
    try:
        bind(guard.HOME / ".env", *api())
        print("已保存本机绑定。请回到 LabRelay 核对成员名单。")
        return 0
    except SetupError as exc:
        print(str(exc))
    except (KeyboardInterrupt, EOFError):
        return 1
    except Exception:
        print("绑定未完成。请核对本机环境与飞书应用状态，勿重复创建应用。")
    try:
        input("按回车返回 LabRelay。")
    except (KeyboardInterrupt, EOFError):
        pass
    return 1


if __name__ == "__main__":
    raise SystemExit(gui() if sys.argv[1:] == ["--desktop"] else main())
