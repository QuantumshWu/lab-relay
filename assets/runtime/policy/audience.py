"""Per-instance grants. Group and tenant grants are evaluated per message.
No global allow-all, and no sender identifier from message text is trusted.
"""
import copy
import json
import os
from pathlib import Path
import re
import threading
import time
from collections import OrderedDict

FILE=Path("/opt/labtwin-access/members.json")
VERIFIED=OrderedDict()  # The organisation that Feishu has named for somebody in a chat.
LOCK=threading.Lock()

def valid(value,prefix):
    return isinstance(value,str) and re.fullmatch(prefix+r"[A-Za-z0-9_-]{1,128}",value) is not None

def policy():
    try:
        if FILE.is_symlink() or FILE.stat().st_size>1000000:return {}
        data=json.loads(FILE.read_text("utf8"))
        if not isinstance(data,dict) or not all(isinstance(data.get(k,[]),list) for k in ("users","groups","operators","admins","blocked")):return {}
        if data.get("issuer") and data["issuer"]!=os.getenv("LABTWIN_OWNER_KEY"):return {}
        return data
    except (ValueError,OSError):return {}

def chief(uid):
    """At Owner level: the owner, and whom the owner has put there."""
    from . import caller
    try:key=caller({"user_id":uid})[0]
    except ValueError:return False
    return key==os.getenv("LABTWIN_OWNER_KEY") or uid in policy().get("admins",[])

def permitted(uid,chat_id="",chat_type="",tenant_key=None):
    if not valid(uid,"ou_"):return False
    if tenant_key is not None:vouch(uid,chat_id,tenant_key)
    rules=policy()
    if uid in rules.get("blocked",[]):return False
    if uid in {x.strip() for x in os.getenv("FEISHU_ALLOWED_USERS","").split(",")}:return True
    if any(uid in rules.get(k,[]) for k in ("users","operators","admins")):return True
    if not valid(chat_id,"oc_"):return False
    if chat_type in ("group","thread","channel") and chat_id in rules.get("groups",[]):return True
    tenant=rules.get("tenant")
    return valid(tenant,"") and proof(uid,chat_id)==tenant

def vouch(uid,chat_id,tenant):
    """The SDK supplies sender.tenant_key on the original signed Feishu event. It is kept for this sender in this chat, for the
    tools that follow. The rules of that moment do not matter: the owner can change them while an answer is under way."""
    with LOCK:
        VERIFIED[uid,chat_id]=tenant
        VERIFIED.move_to_end((uid,chat_id))
        while len(VERIFIED)>4096:VERIFIED.popitem(last=False)

def proof(uid,chat_id):
    """For a task that outlives this run of the robot. permitted() compares it with the rules of that time."""
    with LOCK:return VERIFIED.get((uid,chat_id),"")

def heard(who,chat,tenant,robot=False):
    """Whether what somebody says in a group is taken in. The history names a robot by the id of its application."""
    if not robot:return permitted(who,chat,"group",tenant)
    rules=policy()
    return who not in rules.get("blocked",[]) and (bool(tenant) and tenant==rules.get("tenant") or chat in rules.get("groups",[]))

def admit(original,adapter,sender,msg,**kw):
    sid=getattr(sender,"sender_id",None)
    user=getattr(sid,"open_id",None)
    if getattr(sender,"sender_type","")!="user" or not permitted(user,getattr(msg,"chat_id",""),
            getattr(msg,"chat_type",""),getattr(sender,"tenant_key","") or ""):
        return "group_policy_rejected" if getattr(msg,"chat_type","")=="group" else "dm_policy_rejected"
    # Keep the real SDK's self-echo, mention and group checks; do not mutate
    # the shared adapter allowlist while other conversations are running.
    if user not in getattr(adapter,"_allowed_group_users",set()):
        adapter=copy.copy(adapter)
        adapter._allowed_group_users={user}
    return original(adapter,sender,msg,**kw)

def install_gateway():
    from gateway.authz_mixin import GatewayAuthorizationMixin
    original=GatewayAuthorizationMixin._principal_authorized
    if getattr(original,"_labtwin",False):return
    def authorize(self,source,*,allow_adapter_delegation=True):
        if getattr(getattr(source,"platform",None),"value",None)=="feishu":
            return not getattr(source,"is_bot",False) and permitted(getattr(source,"user_id",None),
                getattr(source,"chat_id",""),getattr(source,"chat_type",""))
        return original(self,source,allow_adapter_delegation=allow_adapter_delegation)
    authorize._labtwin=True
    GatewayAuthorizationMixin._principal_authorized=authorize

def directory(tenant_only=False):
    """Only the fixed read endpoints below are available to local management."""
    import requests
    from dotenv import dotenv_values
    config=dotenv_values("/opt/data/.env",interpolate=False)
    base={"feishu":"https://open.feishu.cn","lark":"https://open.larksuite.com"}[config.get("FEISHU_DOMAIN","feishu")]+"/open-apis/"
    result={"tenant":"","organization":"","groups":[],"users":[],"partial":False}
    until=time.monotonic()+35
    with requests.Session() as session:
        resp=session.post(base+"auth/v3/tenant_access_token/internal",json={
            "app_id":config["FEISHU_APP_ID"],"app_secret":config["FEISHU_APP_SECRET"]},timeout=(5,10),allow_redirects=False)
        token=resp.json()["tenant_access_token"]
        def get(path,**params):
            if time.monotonic()>until:raise TimeoutError()
            body=session.get(base+path,params=params,headers={"Authorization":"Bearer "+token},
                             timeout=(4,6),allow_redirects=False).json()
            if body.get("code")!=0:raise ValueError()
            return body["data"]
        def rows(path,**params):
            for _ in range(12):
                data=get(path,page_size=50,**params)
                yield from data.get("items",[])
                if not data.get("has_more"):return
                params["page_token"]=data["page_token"]
            result["partial"]=True
        try:
            tenant=get("tenant/v2/tenant/query")["tenant"]
            if valid(tenant.get("tenant_key"),""):
                result.update(tenant=tenant["tenant_key"],organization=str(tenant.get("name",""))[:120])
        except Exception:result["partial"]=True
        if tenant_only:return result
        for key,path,ident,prefix,params in (
            ("groups","im/v1/chats","chat_id","oc_",{}),
            ("users","contact/v3/users/find_by_department","open_id","ou_",
             {"department_id":"0","department_id_type":"department_id","user_id_type":"open_id"})):
            try:
                seen=set()
                def append(items):
                    for row in items:
                        uid=row.get(ident)
                        if valid(uid,prefix) and uid not in seen:
                            seen.add(uid)
                            result[key].append({"id":uid,"name":str(row.get("name") or uid)[:120]})
                append(rows(path,**params))
                if key=="users":
                    for dept in rows("contact/v3/departments/0/children",department_id_type="department_id",fetch_child="true"):
                        if len(seen)>=1000:result["partial"]=True;break
                        params["department_id"]=dept["department_id"]
                        append(rows(path,**params))
            except Exception:result["partial"]=True
    return result

if __name__=="__main__":
    import sys
    try:print(json.dumps(directory("--tenant" in sys.argv),ensure_ascii=False))
    except Exception:sys.exit(1)
