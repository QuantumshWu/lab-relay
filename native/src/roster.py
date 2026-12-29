"""Application-scoped contact picker. The desktop program hands this text to Python in the robot's container, or in an empty one
that holds only the robot's .env, so it uses nothing else of ours.

Directory rows are candidates, not grants. Read only the app's authorized
scope and SDK identifiers. Never infer department visibility from list size.
"""
import json
import re
import sys
import time
import unicodedata
from dotenv import dotenv_values
import requests
from requests.adapters import HTTPAdapter
from urllib3.util.retry import Retry

def valid(value,prefix):
    return isinstance(value,str) and re.fullmatch(prefix+r"[A-Za-z0-9_-]{1,128}",value) is not None

class ApiError(Exception):
    def __init__(self,code):
        self.code=code

class Refused(Exception):
    """Feishu answered, and does not take this application. The text is its own reason."""

# https://open.feishu.cn/document/client-docs/bot-v3/obtain-bot-info
OFF={1:"已停用",5:"许可到期，已停用",6:"套餐到期或降级，已停用"}

def heard(response):
    """What Feishu says to the application itself. A deleted one keeps its long connection, only an answer tells.
    A server that is overloaded or down has said nothing about it."""
    if response.status_code==429 or response.status_code>=500:response.raise_for_status()
    answer=response.json()
    if answer.get("code"):raise Refused(str(answer.get("msg") or answer["code"])[:200])
    return answer

def search_key(value):
    return "".join(unicodedata.normalize("NFKC",str(value or "")).lower().split())

def roster(get,owners,tenant_only=False,query=""):
    data={"organization":"","tenant":"","users":[],"groups":[],"partial":False,
          "scope":{"known":False,"direct":0,"departments":0,"contactGroups":0,
                   "includesRoot":False,"onlyBound":False},"issues":[]}
    opts={"user_id_type":"open_id","department_id_type":"open_department_id"}
    started=time.monotonic()
    users={}
    term=search_key(query)
    if query and (not term or len(query)>80 or any(ord(ch)<32 for ch in query)):
        raise ValueError("invalid contact query")
    def issue(where,e=None):
        code=getattr(e,"code",None)
        kind=("permission" if code in (40004,99991672,99991663,99991679) else
              "limit" if code==99991400 or isinstance(e,TimeoutError) else
              "network" if isinstance(e,requests.RequestException) else "incomplete")
        item={"part":where,"reason":kind}
        if item not in data["issues"]:data["issues"].append(item)
        data["partial"]=True
    def pages(path,**params):
        seen=set()
        for _ in range(20):
            page=get(path,page_size=50,**params)
            yield page
            if not page.get("has_more"):return
            cursor=page.get("page_token")
            if not cursor or cursor in seen:raise ValueError("incomplete page")
            seen.add(cursor)
            params["page_token"]=cursor
        raise TimeoutError()
    def rows(path,**params):
        for page in pages(path,**params):yield from page.get("items") or []
    def add(contact):
        # Only a contact/v3 Open ID belongs in the robot's list of people.
        # A directory employee ID can also start with ou_ but need not be
        # resolvable by this application. Names are filters, never join keys.
        oid=contact.get("open_id")
        if not valid(oid,"ou_"):return
        name=str(contact.get("name") or "").strip()[:120]
        alias=str(contact.get("en_name") or "").strip()[:120]
        if term and not any(term in search_key(v) for v in (name,alias,oid)):return
        name=name or alias or oid
        if oid in users:
            if users[oid]["name"]==oid:users[oid]["name"]=name
            if alias and alias!=name:users[oid]["alias"]=alias
            return
        if len(users)>=1000:raise TimeoutError()
        row={"id":oid,"name":name,"source":"contact"}
        if alias and alias!=name:row["alias"]=alias
        users[oid]=row
        data["users"].append(row)
    def names(ids):
        ids=sorted(set(ids)-users.keys())
        for i in range(0,len(ids),40):
            batch=ids[i:i+40]
            try:
                received=set()
                for u in get("contact/v3/users/batch",user_ids=batch,**opts).get("items") or []:
                    if u.get("open_id") in batch:
                        received.add(u["open_id"])
                        add(u)
                if set(batch)-received:issue("names")
            except Exception as e:issue("names",e)
    def tenant():
        t=get("tenant/v2/tenant/query")["tenant"]
        if not valid(t.get("tenant_key"),""):raise ValueError()
        data.update(tenant=t["tenant_key"],organization=str(t.get("name") or "")[:120])
    def groups():
        seen=set()
        for g in rows("im/v1/chats"):
            gid=g.get("chat_id")
            if valid(gid,"oc_") and gid not in seen:
                seen.add(gid)
                data["groups"].append({"id":gid,"name":str(g.get("name") or gid)[:120]})
    def contacts():
        direct=set();departments=set();contact_groups=set()
        for page in pages("contact/v3/scopes",**opts):
            for field,bucket,prefix in [("user_ids",direct,"ou_"),("department_ids",departments,"od-"),("group_ids",contact_groups,"")]:
                for key in page.get(field) or []:
                    if (field=="department_ids" and key in ("0",0)) or valid(key,prefix):
                        bucket.add(str(key))
                    else:issue("contacts")
        data["scope"].update(known=True,direct=len(direct),departments=len(departments),
                             contactGroups=len(contact_groups),includesRoot="0" in departments,
                             onlyBound=bool(direct and not departments and not contact_groups and direct<=set(owners)))
        # A contact group is not a chat. Expand only the groups Feishu has
        # returned in contact/v3/scopes using the official membership API.
        for gid in sorted(contact_groups):
            try:
                for pg in pages("contact/v3/group/"+gid+"/member/simplelist",member_type="user",member_id_type="open_id"):
                    for m in pg.get("memberlist") or []:
                        if m.get("member_type","user")=="user" and valid(m.get("member_id"),"ou_"):
                            direct.add(m["member_id"])
            except Exception as e:issue("contactGroups",e)
        names(direct)
        visited=set()
        for start in sorted(departments):
            if start in visited:continue
            def tree():
                yield start
                for dep in rows("contact/v3/departments/"+start+"/children",fetch_child="true",**opts):
                    if valid(dep.get("open_department_id"),"od-"):yield dep["open_department_id"]
            try:
                for did in tree():
                    if time.monotonic()-started>38 or len(users)>=1000:raise TimeoutError()
                    if did in visited:continue
                    visited.add(did)
                    try:
                        for u in rows("contact/v3/users/find_by_department",department_id=did,**opts):
                            add(u)
                    except Exception as e:issue("departments",e)
            except Exception as e:issue("departments",e)
    # Explicit searches can find people outside a truncated first page. Use
    # the same identity source, without fetching unrelated chats or tenant.
    actions=[contacts] if query else [tenant] if tenant_only else [tenant,contacts,groups]
    for action in actions:
        try:action()
        except Exception as e:issue(action.__name__,e)
    return data

def fetch(tenant_only=False,query="",bot_name=False):
    cfg=dotenv_values("/opt/data/.env",interpolate=False)
    base={"feishu":"https://open.feishu.cn","lark":"https://open.larksuite.com"}[cfg.get("FEISHU_DOMAIN","feishu")]+"/open-apis/"
    started=time.monotonic()
    with requests.Session() as s:
        # This session only obtains a tenant token and runs read-only lookups.
        # A failed TLS handshake is common when Docker's network wakes up.
        s.mount("https://",HTTPAdapter(max_retries=Retry(total=2,connect=2,read=2,redirect=0,backoff_factor=0.3,
            allowed_methods=frozenset(["GET","POST"]),status_forcelist=(502,503,504),respect_retry_after_header=False)))
        token=heard(s.post(base+"auth/v3/tenant_access_token/internal",json={"app_id":cfg["FEISHU_APP_ID"],
            "app_secret":cfg["FEISHU_APP_SECRET"]},timeout=(4,8),allow_redirects=False))["tenant_access_token"]
        if bot_name:
            bot=heard(s.get(base+"bot/v3/info",headers={"Authorization":"Bearer "+token},timeout=(3,5),
                allow_redirects=False)).get("bot") or {}
            if bot.get("activate_status") in OFF:raise Refused(OFF[bot["activate_status"]])
            name=bot.get("app_name") or bot.get("bot_name") or bot.get("name")
            if not isinstance(name,str) or not name.strip():raise ValueError("bot name")
            return {"name":name.strip()}
        def get(path,**params):
            if time.monotonic()-started>38:raise TimeoutError()
            r=s.get(base+path,params=params,
                        headers={"Authorization":"Bearer "+token},timeout=(4,6),allow_redirects=False)
            data=r.json()
            if data.get("code")!=0:raise ApiError(data.get("code"))
            return data["data"]
        return roster(get,cfg.get("FEISHU_ALLOWED_USERS","").split(","),tenant_only,query)

if __name__=="__main__":
    try:
        query=""
        if "--search" in sys.argv:
            query=sys.stdin.buffer.read(512).decode("utf8").strip()
            if not query:raise ValueError()
        try:found=fetch("--tenant" in sys.argv,query,"--name" in sys.argv)
        except Refused as e:found={"refused":str(e)}
        print(json.dumps(found,ensure_ascii=False))
    except Exception:sys.exit(1)
