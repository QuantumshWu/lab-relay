"""What a person may do with lark-cli from a conversation.

The tool has the robot's identity, and the robot is in the chats of many people. So one thing is looked after here: everybody
gets to the groups they are in, and to nobody else's words. Documents, calendars, tasks and all the rest are between Feishu
and what the robot has been given there.
"""
import asyncio
from itertools import takewhile
import json
import re
from urllib.parse import unquote

from feishu import Refused

OURS={"auth","config","profile","event","update","doctor"}  # The robot's identity and its events. `event` would take its messages away.
IDS=re.compile(r"\b(?:oc|omt?)_(?=[A-Za-z0-9_-]*\d)[A-Za-z0-9_-]{10,}")  # A chat, a message, a topic. Not the om_rabi of somebody's code.
CHATS=re.compile(r"(?:^|/)(?:im|chat|message|ephemeral)/v\d",re.I)  # The addresses at Feishu that have to do with chats.
FREE={"+messages-send","+chat-create","chats create","images create","files create"}  # These need none: one can write to a person.


def plain(text):
    """As Feishu will read it: in JSON and in addresses a letter can be written in other ways, and one can lie in the other."""
    for _ in range(3):
        text=unquote(re.sub(r"\\(?:u([0-9a-fA-F]{4})|(.))",lambda m:chr(int(m[1],16)) if m[1] else " " if m[2] in "bfnrt" else m[2],text,flags=re.S))
    return text


async def reach(feishu,person,ident):
    """Whether this person is in the chat, or in the chat of that message or topic. Not to be sure is a no."""
    try:
        chat=ident
        if ident.startswith("omt_"):chat=(await feishu.call("GET","im/v1/messages",params={"container_id_type":"thread","container_id":ident,"page_size":1}))["items"][0]["chat_id"]
        elif ident.startswith("om_"):chat=(await feishu.call("GET",f"im/v1/messages/{ident}"))["items"][0]["chat_id"]
        if chat==person["chat_id"] or (await feishu.chat(chat))["chat_mode"] in ("group","topic") and await feishu.member(chat,person["open_id"]):return
    except (Refused,LookupError):pass
    raise Refused(f"{ident} 不能用。只能读写本会话，和发言人自己所在的群。单独聊天的内容只能在那个聊天里看。")


async def groups(feishu,person):
    """Those that the robot and this person are both in."""
    rows=[r async for r in feishu.pages("im/v1/chats",{"page_size":100},2000)]
    inside=await asyncio.gather(*(feishu.member(r["chat_id"],person["open_id"]) for r in rows))
    return [{k:r[k] for k in ("chat_id","name","description") if r.get(k)} for r,yes in zip(rows,inside) if yes]


async def allow(feishu,person,argv,stdin=None):
    """What the desk needs to run this call, {"app","token","brand","argv"}, or the answer to it, {"print","code"}.
    `person` has open_id and chat_id: who asks, and where."""
    words=list(takewhile(lambda a:not a.startswith("-"),argv))
    first,rest=(words or [""])[0],argv[len(words):]
    if first in OURS:raise Refused(f"{first} 由 LabTwin 管理，这里不能用。机器人始终用自己的身份，不需要也不能登录。")
    helping=len(argv)<2 or rest in (["-h"],["--help"])  # Not anywhere: behind another option it would be the value of that.
    if not helping and (len(words)<{"im":2,"api":3}.get(first,1) or "" in words):
        raise Refused("请把命令写全，写在最前面，选项都写在后面。例如 lark-cli im +chat-messages-list --chat-id oc_…，lark-cli api GET contact/v3/scopes --params '{…}'。")
    chats,text=first=="im" and not helping,"\n".join(argv)
    if first=="api" and not helping:
        parts=re.split("[?#]",re.sub(r"^https?://[^/]*","",plain(words[2])))[0].strip("/").split("/")
        if {"",".",".."}&{*parts}:raise Refused("地址里不能有 .. 和空的部分。")
        chats=CHATS.search("/".join(parts))
        if chats and not any(map(IDS.fullmatch,parts)):
            raise Refused("用 api 访问会话和消息时，地址里要有会话或消息的编号，例如 im/v1/chats/oc_…/announcement。其他的请用 lark-cli im 里的命令，例如 +chat-list、+chat-messages-list、+messages-send。")
    if chats:
        if re.search(r"^--(?:params|data)[=\n]\s*@",text,re.M):raise Refused("这里 --params 和 --data 的内容要直接写出来，或者用 - 从标准输入给，不能用 @文件：里面写的是哪个会话，这里看不到。")
        text+="\n"+(stdin or "")
    named=set(IDS.findall(plain(text)))
    await asyncio.gather(*(reach(feishu,person,i) for i in named))
    if chats and first=="im":
        verb=words[1] if words[1].startswith("+") else " ".join(words[1:3])
        if verb in ("+chat-list","+chat-search"):  # Feishu would show every group of the robot.
            said={"notice":"这是机器人和发言人都在的全部的群。这里不筛选，也不分页。","chats":await groups(feishu,person),"has_more":False}
            return {"print":json.dumps({"ok":True,"identity":"bot","data":said},ensure_ascii=False,indent=1),"code":0}
        if not named and verb not in FREE:raise Refused("请写明是哪个会话、消息或话题（oc_、om_ 或 omt_ 开头的编号）。群的编号见 lark-cli im +chat-list，用法见 --help。")
        if verb=="+messages-search":  # Nothing but this option keeps Feishu from searching in all of the robot's chats.
            where=",".join(i for i in named if i.startswith("oc_"))
            if not where:raise Refused("请用 --chat-id 写明在哪些会话里搜索，用逗号隔开。群的编号见 lark-cli im +chat-list。")
            argv=[*words[:2],f"--chat-id={where}",*(a for before,a in zip(["",*rest],rest) if before!="--chat-id" and not re.match("--chat-id(=|$)",a))]
    return {"app":feishu.app_id,"token":await feishu.token(),"brand":feishu.brand,"argv":argv}
