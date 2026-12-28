"""Ties the robot to a Feishu application: a new one by a scan, or one that exists, by its id and its secret.

Runs by itself while the robot stands still, and leaves the application in the robot's .env. The window of LabTwin talks to it
over pipes (--desktop), a person at a terminal without that. The secret goes nowhere else.
"""
import asyncio
import getpass
import importlib.util
import json
import logging
import os
from pathlib import Path
import re
import sys
import time

import requests

sys.path.insert(0,str(Path(__file__).parent))
# Feishu's own code for the scan. The whole of its package takes seconds to load, this part of it nothing.
sys.path.append(str(Path(importlib.util.find_spec("lark_oapi").origin).parent/"scene"))
import registration

import feishu
from permission_batch import wanted

log=logging.getLogger("binding")
OFFLINE="现在连不上飞书，请检查网络后再试。"
MADE="请先在飞书开放平台看看应用是否已经建好，建好的可以用 App ID 和 App Secret 绑定，不用再建一个。"


class No(Exception):
    """It did not work. The text is for the person."""


class Patient(feishu.Web):
    """Feishu's code ends at the first trouble with the network. A person who is about to scan takes minutes."""
    patience=12

    def request(self,method,url,**rest):
        until=time.monotonic()+self.patience
        while True:
            try:
                answer=super().request(method,url,**rest)
                answer.json()
                return answer
            except requests.RequestException:
                if time.monotonic()>until:raise
            time.sleep(2)


def scan(show,**hosts):
    """A new application that has every permission of our list from the start, and the person who made it."""
    line=registration.requests=Patient()
    def shown(code):
        line.patience=90
        show(code["url"])
    try:said=registration.register_app(shown,addons={"scopes":{"tenant":wanted()}},**hosts)
    except registration.AppAccessDeniedError:raise No("已在飞书里取消，没有建应用。") from None
    except registration.AppExpiredError:raise No("二维码过期了。"+MADE) from None
    except registration.RegisterAppError as e:raise No(f"飞书没有建好应用（{e}）。"+MADE) from None
    except requests.RequestException:raise No(OFFLINE+MADE if line.patience>12 else OFFLINE) from None
    who=said.get("user_info") or {}
    return said["client_id"],said["client_secret"],"lark" if who.get("tenant_brand")=="lark" else "feishu",who.get("open_id") or ""


def check(app,secret,brand):
    """Whether Feishu takes this application, and it has a robot."""
    there=feishu.Feishu({"FEISHU_APP_ID":app,"FEISHU_APP_SECRET":secret,"FEISHU_DOMAIN":brand})
    try:asyncio.run(there.call("GET","bot/v3/info"))
    except feishu.Refused as e:raise No(f"飞书没有接受这个应用：{e}。请核对 App ID、App Secret，以及应用是否开启了机器人能力。") from None
    except OSError:raise No(OFFLINE) from None


def save(app,secret,brand,person=""):
    """In one step, so that the file is never half written. Its other lines stay."""
    if not re.fullmatch(r"cli_[A-Za-z0-9_-]{1,120}",app) or not re.fullmatch(r"[A-Za-z0-9_./+=~-]{1,512}",secret):
        raise No("App ID 或 App Secret 的格式不对，请重新复制。")
    file,new=feishu.HOME/".env",feishu.HOME/".env.new"
    mine={"FEISHU_APP_ID":app,"FEISHU_APP_SECRET":secret,"FEISHU_DOMAIN":brand}
    # Whoever scans is the first who may use the robot, and its owner. The window shows the list next.
    if re.fullmatch(r"ou_[A-Za-z0-9_-]{1,125}",person):mine["FEISHU_ALLOWED_USERS"]=person
    kept=[line for line in file.read_text("utf-8-sig").splitlines() if line.partition("=")[0].strip() not in mine]
    with open(new,"w",encoding="utf-8",newline="\n") as f:
        f.write("\n".join([*kept,*(f"{k}={v}" for k,v in mine.items()),""]))
        f.flush()
        os.fsync(f.fileno())
    os.replace(new,file)


def connect(how,show):
    old=feishu.settings(feishu.HOME/".env")
    app=old.get("FEISHU_APP_ID","")
    if how["mode"]=="qr":
        # Everybody has another id in every application, so the people of the old one would be strangers.
        if app or old.get("FEISHU_ALLOWED_USERS"):raise No("这台机器人已经有飞书应用，请继续用原来的应用。")
        return save(*scan(show))
    if app not in ("",how["appId"].strip()):raise No("这台机器人绑定的是另一个应用。要用新的应用，请另建一台机器人。")
    known=how["appId"].strip(),how["secret"].strip(),old.get("FEISHU_DOMAIN") or "feishu"
    check(*known)
    save(*known)


def trouble(how,show):
    """What the person has to know, "" if the robot has its application now."""
    try:connect(how,show)
    except No as e:return str(e)
    except Exception:
        log.exception("The binding failed")
        return "绑定没有完成，程序出错了。"
    return ""


def desktop():
    def tell(said):print("LABRELAY_BIND",json.dumps(said),flush=True)
    why=trouble(json.loads(sys.stdin.readline()),lambda url:tell({"qr":url}))
    tell({"error":why} if why else {"ok":True})
    return bool(why)


def terminal():
    app=feishu.settings(feishu.HOME/".env").get("FEISHU_APP_ID","")
    print("\nLabTwin · 绑定飞书应用")
    print(f"已经绑定 {app}。按回车保留，输入 1 更新它的 App Secret。" if app else "1  用已有的飞书应用\n2  扫码建一个新应用\n按回车退出")
    choice=input("选择 > ").strip()
    if choice=="1":how={"mode":"manual","appId":app or input("App ID > "),"secret":getpass.getpass("App Secret（输入时不显示）> ")}
    elif choice=="2" and not app:how={"mode":"qr"}
    else:return not app
    why=trouble(how,lambda url:print("\n请在浏览器里打开这个地址，再用手机飞书扫码确认：\n\n"+url+"\n"))
    print(why or "绑定完成，请回到 LabTwin。")
    if why:input("按回车返回 LabTwin。")
    return bool(why)


if __name__=="__main__":
    os.umask(0o077)
    try:sys.exit(desktop() if sys.argv[1:]==["--desktop"] else terminal())
    except (KeyboardInterrupt,EOFError):sys.exit(1)
