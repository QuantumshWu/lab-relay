"""In-container test for a DISPOSABLE LabRelay QA instance only.

The SDK, Feishu plugin, Hermes policy, prompt construction and local inference
client are real. Feishu inputs and model output are deterministic fixtures.
Run only in sealed QA containers as documented in docs/verification.md.
"""
import asyncio,os,sys,json,time,uuid
from pathlib import Path
from types import SimpleNamespace as N
home=Path('/opt/data')
assert os.environ.get('LABRELAY_TEST_ONLY')=='sealed-fixture'
assert 'FEISHU_APP_ID=cli_fixture' in (home/'.env').read_text()
assert 'R81' in (home/'SOUL.md').read_text()
sys.path.insert(0,'/opt/hermes')
sys.path.insert(0,'/opt/lab/policy')
import guard
guard.check_runtime()
guard.record_bundled_platform()
print("PASS: managed scope, isolated work tool, registered Feishu platform, SDK and SOUL")
from gateway.config import load_gateway_config
from gateway.platform_registry import platform_registry
from hermes_cli.config import load_config_readonly
from tools.toolsets import _get_platform_tools
cfg=load_gateway_config(strict=True)
plat=next(c for k,c in cfg.platforms.items() if k.value=='feishu')
adapter=platform_registry.get('feishu').adapter_factory(plat)
adapter._bot_open_id='ou_qa_bot'
module=sys.modules[type(adapter).__module__]
assert module._load_lark_oapi()
print("PASS: imported native Feishu SDK")
ok_id='ou_permitted_fixture'
chat_suffix=uuid.uuid4().hex[:9]
question='What is the value for sample R81? Use the lab_shell tool to run Python, compute 37 * 271, save the result to /workspace/R81-result.txt and read it back. Respond with "37 ohm" and the result.'
quick="!run printf '%s' 'DIRECT_OK' > direct.txt && cat direct.txt && exit 7"
denied="!run touch SHOULD_NOT_EXIST"
def event(chat_type,person=ok_id,mention=False,kind='user',text=denied):
    ref=N(open_id='ou_qa_bot',user_id=None)
    sender=N(sender_type=kind,sender_id=N(open_id=person))
    visual=[N(key='@_user_1',id=ref,name='TestBot',tenant_key='demo')] if mention else []
    msg=N(chat_type=chat_type,chat_id='oc_'+chat_type+chat_suffix,message_id='om_'+uuid.uuid4().hex,message_type='text',
        content=json.dumps({'text':('@_user_1 ' if mention else '')+text}),mentions=visual)
    return N(event=N(sender=sender,message=msg))
async def sample():
    events=[]
    async def chat_info(*a,**k):return {'name':'Fixture'}
    async def profile(*a,**k):return {'user_name':'Tester','user_id':ok_id,'user_id_alt':None}
    async def enqueue(e):events.append(e)
    adapter.get_chat_info=chat_info
    adapter._resolve_sender_profile=profile
    adapter._enqueue_text_event=enqueue
    dm=event('p2p',text=quick)
    for e in (dm,dm,event('p2p','ou_denied'),event('group'),event('group',mention=True,text=question),event('group','ou_denied',True),event('group','ou_other_bot',True,'bot')):
        await adapter._handle_message_event_data(e)
    assert len(events)==2,len(events)
    assert all(e.source.chat_id.endswith(chat_suffix) and e.source.user_id==ok_id for e in events)
    assert events[0].text==quick and "R81" in events[1].text
    print("PASS: 7 native adapter events -> 2 admitted; DM and group mention only")
    return events
admitted=asyncio.run(sample())
from gateway.run import GatewayRunner
from hermes_cli.runtime_provider import resolve_runtime_provider
from tools.registry import registry
tools=_get_platform_tools(load_config_readonly(),'feishu')
assert set(tools)=={'lab_shell'} and registry.get_entry("lab_shell")
r=resolve_runtime_provider()
assert r["base_url"]=="http://127.0.0.1:18761/v1" and r["api_mode"]=="chat_completions"
async def reply():
    outbound=[]
    async def transport(**kw):
        outbound.append(kw)
        return N(success=lambda:True,data=N(message_id="om_out"))
    adapter._client=object()
    adapter._feishu_send_with_retry=transport
    runner=GatewayRunner(cfg)
    for platform in cfg.platforms:
        if platform.value=="feishu":runner.adapters[platform]=adapter
    for i,message in enumerate(admitted):
        start=time.monotonic()
        text=await runner._handle_message(message)
        if i==0:
            assert text and "DIRECT_OK" in text and "退出码 7" in text and "syntax error" not in text, "Direct command output is wrong"
            print("PASS: !run direct command and nonzero exit in",round(time.monotonic()-start,3),"s")
        else:
            assert text and "37 ohm" in text and "10027" in text, "Missing computed answer from the real gateway"
            print("PASS: native Hermes turn with real Linux shell and Python result")
        delivered=await adapter.send(message.source.chat_id,text,reply_to=message.message_id)
        assert delivered.success and delivered.message_id=="om_out"
    if len(outbound)!=2:
        # Only classification and lengths, no model or user text in the report.
        info=[]
        for item in outbound:
            text=str(item.get("payload"))
            tags=[tag for tag in ("10027","DIRECT_OK","moved out","plugin","progress","Working","working","assistant","channel","started","reconnect","Feishu","approved","⚠","⌛","⏳","⚙") if tag in text]
            info.append((len(text),bool(item.get("reply_to")),tags))
        raise AssertionError("Extra sends "+str(info))
    for i,(kw,message) in enumerate(zip(outbound,admitted)):
        assert kw["chat_id"]==message.source.chat_id and kw["reply_to"]==message.message_id
        assert ("10027" if i else "DIRECT_OK") in kw["payload"]
asyncio.run(reply())
print("PASS: 2 replies used their original session and message; no real network send")
