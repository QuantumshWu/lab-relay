"""One deployment audit inside the isolated gateway, before the bot starts.
Only the fixed manifest, public application ID and grant states cross this boundary.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import sys

MANIFEST = Path(__file__).with_name("feishu-scopes.json")
ROOT = Path("/opt/data")
DOMAINS = {"feishu":"https://open.feishu.cn", "lark":"https://open.larksuite.com"}


def manifest():
    obj = json.loads(MANIFEST.read_text("utf-8"))["scopes"]
    wanted = obj["tenant"]
    if (obj["user"] or not wanted or len(set(wanted)) != len(wanted)
            or any(not re.fullmatch("[a-z0-9._:]+", s) for s in wanted)):
        raise ValueError("manifest")
    return sorted(wanted)


def audit(api, wanted, app, domain, submit=False):
    # Missing from the application's declared list and awaiting tenant
    # approval are separate states. An empty POST cannot declare new scopes.
    rows = api("GET", "/application/v6/scopes")
    if rows.get("code") != 0 or rows.get("data",{}).get("has_more"):
        raise ValueError("query")
    tenant = {}
    for r in rows["data"]["scopes"]:
        if r.get("scope_type") == "user":continue
        if r.get("scope_type") != "tenant" or r.get("grant_status") not in (1,2):
            raise ValueError("unrecognized grant state")
        name = r["scope_name"]
        if name in tenant and tenant[name] != r["grant_status"]:raise ValueError("ambiguous grant")
        tenant[name] = r["grant_status"]
    granted = [s for s in wanted if tenant.get(s)==1]
    missing = [s for s in wanted if s not in tenant]
    pending = [s for s in wanted if tenant.get(s)==2]
    result = dict(app=app,domain=domain,granted=granted,missing=missing,pending=pending)
    if missing:
        # What was asked for last can lie with an administrator: a version of the application waits for the review.
        row = api("GET", "/application/v6/applications/me?lang=zh_cn").get("data") or {}
        if (row.get("app") or {}).get("unaudit_version_id"):
            result["approval"]="review"
    elif pending:
        if any(v==2 and k not in wanted for k,v in tenant.items()):
            result["approval"]="outside"
        elif submit:
            code = api("POST", "/application/v6/scopes/apply")["code"]
            result["approval"] = {0:"submitted",212004:"pending",212001:"admin",212002:"recheck",
                                  212003:"limited"}.get(code,"manual")
    return result


def main():
    try:
        import requests
        from dotenv import dotenv_values
        if sys.argv[1:] not in (["check"],["apply"]) or os.geteuid()==0:raise ValueError()
        file=ROOT/".env"
        if file.is_symlink():raise ValueError()
        cfg=dotenv_values(file,interpolate=False)
        app=cfg["FEISHU_APP_ID"]
        if not re.fullmatch(r"cli_[a-zA-Z0-9_-]{1,120}",app):raise ValueError()
        domain=cfg.get("FEISHU_DOMAIN","feishu")
        base=DOMAINS[domain]+"/open-apis"
        with requests.Session() as s:
            auth=s.post(base+"/auth/v3/tenant_access_token/internal",
                json={"app_id":app,"app_secret":cfg["FEISHU_APP_SECRET"]},timeout=(5,10),allow_redirects=False)
            auth.raise_for_status()
            token=auth.json()["tenant_access_token"]
            def api(method,path):
                r=s.request(method,base+path,headers={"Authorization":"Bearer "+token},
                    json={} if method=="POST" else None,timeout=(5,10),allow_redirects=False)
                return r.json()
            result=audit(api,manifest(),app,domain,sys.argv[1]=="apply")
    except Exception:
        print("LABTWIN_SCOPE {}",flush=True)
        return 2
    print("LABTWIN_SCOPE "+json.dumps(result,separators=(",",":")),flush=True)
    return 0


if __name__=="__main__":
    raise SystemExit(main())
