"""What Feishu has granted to the robot's application, of the list in feishu-scopes.json.

`check` prints it for the window of LabTwin (permissions.rs), `apply` also hands in to Feishu what waits for an administrator.
"""
import asyncio
import contextlib
import json
import logging
from pathlib import Path
import sys

sys.path.insert(0,str(Path(__file__).parent))
import feishu


def wanted():
    return sorted(json.loads(Path(__file__).with_name("feishu-scopes.json").read_text("utf-8"))["scopes"]["tenant"])


async def audit(there,submit=False):
    """Missing from the application's own list, and waiting for an administrator, are two things."""
    rows=(await there.call("GET","application/v6/scopes"))["scopes"]
    state={r["scope_name"]:r["grant_status"] for r in rows if r.get("scope_type")!="user"}
    list_=wanted()
    found={"app":there.app_id,"domain":there.brand,"granted":[s for s in list_ if state.get(s)==1],
           "missing":[s for s in list_ if s not in state],"pending":[s for s in list_ if state.get(s,1)!=1]}
    if found["missing"]:
        # What was asked for last can lie with an administrator: a version of the application waits for the review.
        with contextlib.suppress(feishu.Refused):
            if (await there.call("GET","application/v6/applications/me",params={"lang":"zh_cn"}))["app"].get("unaudit_version_id"):found["approval"]="review"
    elif found["pending"]:
        if any(v!=1 and s not in list_ for s,v in state.items()):found["approval"]="outside"
        elif submit:
            try:
                await there.call("POST","application/v6/scopes/apply",body={})
                found["approval"]="submitted"
            except feishu.Refused as e:
                found["approval"]={212004:"pending",212001:"admin",212002:"recheck",212003:"limited"}.get(e.code,"manual")
    return found


async def words(there):
    """The answer to !feishu."""
    found=await audit(there)
    lacking=sorted(found["missing"]+found["pending"])
    return f"已核对 {len(found['granted'])} 项应用权限。"+("以下权限未确认开通，请在飞书后台核对并发布。\n"+"\n".join(lacking) if lacking else "")


if __name__=="__main__":
    try:found=asyncio.run(audit(feishu.Feishu(),sys.argv[1]=="apply"))
    except Exception:
        logging.exception("The permissions are not known")
        found={}
    print("LABTWIN_SCOPE",json.dumps(found,separators=(",",":")),flush=True)
    sys.exit(0 if found else 2)
