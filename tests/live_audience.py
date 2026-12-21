"""Feishu adapter tests. No tenant token, no network, no real users."""
import json,os,sys,asyncio
from pathlib import Path
from types import SimpleNamespace as N
assert os.getenv("LABRELAY_TEST_ONLY")=="sealed-fixture"
assert {p.name for p in Path("/sys/class/net").iterdir()}=={"lo"}
sys.path[:0]=["/opt/lab/policy","/opt/hermes"]
import guard
assert guard.read_env(Path("/opt/data/.env"),20)["FEISHU_APP_ID"]=="cli_fixture"
guard.check_runtime()
from gateway.config import load_gateway_config
from gateway.platform_registry import platform_registry
from gateway.authz_mixin import GatewayAuthorizationMixin
from tools.registry import registry
tool=registry.get_entry("lab_feishu")
office=sys.modules[tool.handler.__module__]
research=sys.modules[registry.get_entry("lab_delegate").handler.__module__]
from importlib import import_module
aud=import_module(office.__package__+".audience")
aud.FILE=Path("/tmp/qa-members.json")
aud.install_gateway()
cfg=load_gateway_config(strict=True)
platform=next(k for k,v in cfg.platforms.items() if k.value=="feishu")
adapter=platform_registry.get("feishu").adapter_factory(cfg.platforms[platform])
adapter._bot_open_id="ou_fake_bot"
office.install_adapter(type(adapter))
assert not aud.FILE.exists()
def admit(user,chat="oc_dm",group=False,mention=True,tenant="tenant_A",kind="user"):
    sender=N(sender_type=kind,sender_id=N(open_id=user),tenant_key=tenant)
    mentions=[N(id=N(open_id="ou_fake_bot",user_id=None),key="@_user_1")] if mention else []
    msg=N(chat_id=chat,chat_type="group" if group else "p2p",message_type="text",message_id="om_qa_admit",
          content='{"text":"QA"}',mentions=mentions)
    if adapter._admit(sender,msg) is not None:return False
    src=N(user_id=user,chat_id=chat,chat_type="group" if group else "dm",is_bot=False,platform=platform)
    return GatewayAuthorizationMixin._principal_authorized(None,src,allow_adapter_delegation=True)
try:
    assert admit("ou_permitted_fixture")
    assert not admit("ou_b")
    aud.FILE.write_text(json.dumps({"users":["ou_b"],"groups":["oc_joined"],"tenant":""}))
    assert admit("ou_b")
    assert admit("ou_c","oc_joined",True)
    assert not admit("ou_c","oc_joined",True,False)
    assert not admit("ou_c","oc_second",True)
    assert not admit("ou_c")
    assert not admit("ou_b",kind="app")
    aud.FILE.write_text(json.dumps({"users":[],"groups":[],"tenant":"tenant_A"}))
    assert admit("ou_tenant")
    assert not admit("ou_tenant",tenant="tenant_B")
    assert not admit("ou_missing",tenant="")
    aud.FILE.unlink()
    assert not admit("ou_tenant") and not admit("ou_b")
    print("PASS: scoped user, group mention only, DM denial, tenant check, bot denial and immediate revocation")
    sent=[]
    class Stub:
        _client=N(im=N(v1=N(image=N(create=True))))
        def _build_image_upload_body(self,**kwargs):return kwargs
        def _build_image_upload_request(self,body):return body
        async def _run_blocking(self,func,req):
            sent.append(req['image'].getvalue())
            return True
        def _response_succeeded(self,v):return v
        def _extract_response_field(self,res,key):return "fixture"
    payload=asyncio.run(research.delivery.composite(Stub(),r"解得 $$P_e=\sin^2(\Omega t/2)$$ 由初态可得。",[]))
    assert sent[0].startswith(b"\x89PNG") and [x["tag"] for x in payload["elements"]]==["markdown","img","markdown"]
    print("PASS: real formula rasterizer and in-place card layout, mocked file upload")
finally:aud.FILE.unlink(missing_ok=True)
