"""Who may talk to the robot. The owner says so in the window of LabTwin, which writes members.json. Both files are read again
for every message, so a change holds from the next one on.
"""
from collections import OrderedDict
import json
import os
from pathlib import Path
import re

import feishu

FILE=Path("/opt/labtwin-access/members.json")
known=OrderedDict()  # The organisation that Feishu has named for somebody in a chat.


def valid(value,prefix):
    return isinstance(value,str) and re.fullmatch(prefix+r"[A-Za-z0-9_-]{1,128}",value) is not None


def policy():
    """Empty if there is none, if it is broken, or if it was written for a robot with another owner."""
    try:rules=json.loads(FILE.read_text("utf8"))
    except (OSError,ValueError):return {}
    if not isinstance(rules,dict) or not all(isinstance(rules.get(k,[]),list) for k in ("users","groups","operators","admins","blocked")):return {}
    return rules if rules.get("issuer") in (None,"",os.getenv("LABTWIN_OWNER_KEY")) else {}


def permitted(who,chat="",sort="",tenant=None):
    """`tenant` is the organisation of the sender, as Feishu names it with a message. It is kept for later questions about the
    same person in the same chat: the owner can change the rules while an answer is under way."""
    if not valid(who,"ou_"):return False
    if tenant is not None:
        known[who,chat]=tenant
        known.move_to_end((who,chat))
        while len(known)>4096:known.popitem(last=False)
    rules=policy()
    if who in rules.get("blocked",[]):return False
    if who in map(str.strip,feishu.settings().get("FEISHU_ALLOWED_USERS","").split(",")):return True
    if any(who in rules.get(k,[]) for k in ("users","operators","admins")):return True
    if not valid(chat,"oc_"):return False
    return chat in rules.get("groups",[]) or valid(rules.get("tenant"),"") and known.get((who,chat))==rules["tenant"]


def heard(who,chat,tenant,robot=False):
    """Whether the robot takes in what somebody says in a group. The history names a robot by the id of its application."""
    if not robot:return permitted(who,chat,"group",tenant)
    rules=policy()
    return who not in rules.get("blocked",[]) and (bool(tenant) and tenant==rules.get("tenant") or chat in rules.get("groups",[]))
