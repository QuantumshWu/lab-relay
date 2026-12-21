"""Exercise the actual post-admission hook, work socket and Windows broker.

The only files this test can modify belong to the sealed, synthetic QR test.
"""
import hashlib
import json
import os
from pathlib import Path
import sys
import time
import uuid

assert os.environ.get("LABRELAY_TEST_ONLY")=="sealed-fixture"
assert {p.name for p in Path("/sys/class/net").iterdir()}=={"lo"}
sys.path[:0]=["/opt/lab/policy","/opt/hermes"]
import guard
home=Path("/opt/data")
assert guard.read_env(home/".env",20)["FEISHU_APP_ID"]=="cli_fixture_qr"
guard.check_runtime()
from tools.registry import registry
shell=sys.modules[registry.get_entry("lab_shell").handler.__module__]
owner="ou_permitted_fixture"
member="ou_guest_test"
def source(user,kind):
    return dict(user_id=user,chat_type=kind,chat_id="oc_private_"+user if kind=="dm" else "oc_group_test",
                message_id="om_"+uuid.uuid4().hex,thread_id="",is_bot=False)

def job(who,kind,cmd):
    # Include bogus model-selected fields. The actual UID must always be
    # derived from the routing context, never from the tool request.
    args={"command":cmd,"root":True,"private":True,"uid":0,"ctx":source(owner,"dm"),"actor":os.environ["LABTWIN_OWNER_KEY"]}
    result=json.loads(shell.run(args,ctx=source(who,kind)))
    if result.get("error"):raise RuntimeError(result["error"])
    return result

def direct(who,kind,cmd):
    result=shell.on_admitted(platform="feishu",text=cmd,source=source(who,kind))
    assert result.get("action")=="handled"
    return result.get("reply","")

def wait_until(check,description,timeout=125):
    start=time.monotonic()
    while time.monotonic()-start<timeout:
        if check():return
        time.sleep(.7)
    raise TimeoutError(description)

config=Path("/opt/hermes/gateway/config.py")
original=config.read_bytes()
marker="LABTWIN_OWNER_QA_"+uuid.uuid4().hex
proof=Path("/tmp")/marker
status=Path("/run/labtwin/gateway-status.json")
roster=home/"labtwin-audience.json"
saved=roster.read_bytes()
def loaded():
    try:return json.loads(status.read_bytes())
    except (OSError,ValueError):return {}
try:
    assert os.getenv("LABTWIN_OWNER_KEY")==hashlib.sha256(("LabTwin-owner-v1\0cli_fixture_qr\0"+owner).encode()).hexdigest()
    roster.write_text(json.dumps({"users":[member],"groups":["oc_group_test"],"tenant":""}),encoding="utf8")
    assert "0\n" in direct(owner,"dm","!run id -u")
    from gateway.session_context import clear_session_vars,set_session_vars
    for user,kind,privileged in [(owner,"dm",True),(member,"dm",False),(owner,"group",False)]:
        current=source(user,kind)
        tokens=set_session_vars(platform="feishu",chat_id=current["chat_id"],chat_type=kind,
            user_id=user,message_id=current["message_id"],session_key="isolated-"+uuid.uuid4().hex,
            session_id=uuid.uuid4().hex,async_delivery=False)
        try:
            verdict=json.loads(shell.run({"command":"id -u","task":"analysis-qa"}))
            assert verdict.get("owner") is privileged and (int(verdict["output"].strip())==0)==privileged,verdict
        finally:clear_session_vars(tokens)
    print("PASS: real Hermes session context preserves owner and chat type in delegated tasks",flush=True)
    for who,kind in [(member,"dm"),(member,"group"),(owner,"group")]:
        denied=job(who,kind,"echo qa-unauthorized >> /opt/hermes/gateway/config.py")
        assert not denied.get("owner") and denied["uid"]>=20000 and denied["status"]!=0,denied
        assert job(who,kind,"labtwin apply")["status"]!=0
        assert "所有者" in direct(who,kind,"!hermes reload")
        assert config.read_bytes()==original
    print("PASS: member DM, member group and owner group cannot write gateway/config.py or publish it, even with forged job fields",flush=True)
    code="\n"+marker+" = True\nif __import__('os').environ.get('LABRELAY_GATEWAY')=='1':\n    __import__('pathlib').Path("+repr(str(proof))+").write_text('loaded by Hermes')\n"
    result=job(owner,"dm","python - <<'PY'\nfrom pathlib import Path\nwith Path('/opt/hermes/gateway/config.py').open('a') as f:f.write("+repr(code)+")\nPY\nlabtwin apply")
    assert result["uid"]==0 and result["owner"] and result["persistent"] and result["hermes"]["staged"]==1,result
    assert config.read_bytes()==original and not proof.exists()
    assert "排队" in direct(owner,"dm","!hermes reload")
    wait_until(lambda:marker.encode() in config.read_bytes() and proof.is_file(),"gateway never imported owner revision")
    assert loaded()["count"]==1 and proof.read_text()=="loaded by Hermes"
    print("PASS: owner DM edited a real Hermes module, staged it and reloaded it into the actual gateway process",flush=True)
    bad=job(owner,"dm","echo 'def :' >/opt/hermes/invalid_qa.py;labtwin apply")
    assert bad["status"]!=0 and "语法检查失败" in bad["output"],bad
    assert not Path("/opt/hermes/invalid_qa.py").exists() and loaded()["count"]==1
    assert job(owner,"dm","rm /opt/hermes/invalid_qa.py")["status"]==0
    print("PASS: invalid Python could not replace an active gateway",flush=True)
    assert "所有者" in direct(member,"dm","!hermes rollback")
    assert not job(member,"dm","test ! -w /opt/hermes/gateway/config.py; test ! -e /run/lab-work/command.sock; test ! -e /opt/data/.env; test ! -S /var/run/docker.sock; test ! -e /.labtwin-source")["status"]
    assert "已保存" in direct(owner,"dm","!hermes rollback")
    assert "排队" in direct(owner,"dm","!hermes reload")
    wait_until(lambda:config.read_bytes()==original and loaded().get("count")==0,"stock restore failed")
    assert job(owner,"dm","grep -q "+marker+" /opt/hermes/gateway/config.py")["status"]==0
    print("PASS: reverting the active source restored stock bytes and retained the owner's working revision",flush=True)
finally:
    roster.write_bytes(saved)
