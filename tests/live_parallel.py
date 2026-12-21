"""Run from stdin in a disposable network=none Hermes gateway with a live Codex broker.
Four synthetic Feishu identities share a group, never a model context or workspace.
"""
import json,os,sys,uuid,time,threading
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
assert os.geteuid()!=0 and os.environ.get("LABRELAY_TEST_ONLY")=="sealed-fixture"
assert {p.name for p in Path("/sys/class/net").iterdir()}=={"lo"}
sys.path[:0]=["/opt/lab/policy","/opt/hermes"]
import guard
root=Path("/opt/data")
assert guard.read_env(root/".env",20)["FEISHU_APP_ID"]=="cli_fixture"
guard.check_runtime()
from gateway.config import load_gateway_config
from gateway.session import SessionSource,build_session_key
from gateway.platforms.event import MessageEvent
from gateway.session_context import set_session_vars,clear_session_vars
from hermes_cli.config import load_config_readonly
from hermes_cli.runtime_provider import resolve_runtime_provider
from run_agent import AIAgent
from tools.registry import registry
from tools.toolsets import _get_platform_tools
cfg=load_config_readonly()
route=resolve_runtime_provider()
assert route["base_url"]=="http://127.0.0.1:18761/v1"
platform=next(k for k,v in load_gateway_config(strict=True).platforms.items() if k.value=="feishu" and v.enabled)
tools=_get_platform_tools(cfg,"feishu")
office=sys.modules[registry.get_entry("lab_feishu").handler.__module__]
research=sys.modules[registry.get_entry("lab_delegate").handler.__module__]
delivery=research.delivery
chat="oc_fixture_"+uuid.uuid4().hex
members=["ou_permitted_fixture","ou_qa_member_2","ou_qa_member_3","ou_qa_member_4"]
a=root/"labtwin-audience.json"
sys.modules[office.__package__+".audience"].FILE=a
assert not a.exists()
markers=[uuid.uuid4().hex[:12] for _ in members]
gate=threading.Barrier(4,timeout=80)
def run(i):
    uid=members[i]
    tag=markers[i]
    source=SessionSource(platform=platform,chat_id=chat,chat_type="group",user_id=uid,user_name="Test")
    question="这是一次离线回声测试。只回复这一串字符，勿调用工具或添加其他文字。"+tag
    event=MessageEvent(text=question,source=source,message_id="om_"+uuid.uuid4().hex)
    key=build_session_key(source,group_sessions_per_user=cfg["group_sessions_per_user"],
                          thread_sessions_per_user=cfg["thread_sessions_per_user"])
    sid=uuid.uuid4().hex
    tokens=set_session_vars(platform="feishu",chat_type="group",chat_id=chat,user_id=uid,user_name="Test",
        message_id=event.message_id,session_key=key,session_id=sid,turn_event=event,async_delivery=False)
    turn=delivery.begin(event)
    try:
        ctx=office.identity()
        assert office.authorized(ctx)
        bash=registry.get_entry("lab_shell").handler
        out=json.loads(bash({"command":f"echo {tag} > result.txt; id -u"}))
        assert out.get("status")==0,out
        linux_uid=int(out["output"])
        agent=AIAgent(model=cfg["model"]["default"],provider=route["provider"],api_mode=route["api_mode"],
          base_url=route["base_url"],api_key=route["api_key"],enabled_toolsets=tools,
          disabled_toolsets=cfg["agent"]["disabled_toolsets"],ephemeral_system_prompt=cfg["agent"]["system_prompt"],
          skip_memory=True,skip_background_review=True,quiet_mode=True,max_iterations=3,
          session_id=sid,gateway_session_key=key,platform="feishu",user_id=uid,chat_type="group",chat_id=chat,user_name="Test")
        try:
            gate.wait()
            start=time.monotonic()
            result=agent.run_conversation(user_message=question,task_id=sid)
            end=time.monotonic()
        finally:agent.close()
        final=result.get("final_response","")
        assert not result.get("failed") and tag in final and not any(t in final for t in markers if t!=tag),(i,final[:120])
        assert json.loads(bash({"command":"cat result.txt"}))["output"].strip()==tag
        print(f"user {i+1} uid={linux_uid} response matched after {end-start:.2f}s; same-name file OK",flush=True)
        return key,linux_uid,start,end
    finally:
        clear_session_vars(tokens)
        with delivery.GUARD:delivery.TURNS.pop((chat,event.message_id),None)
try:
    a.write_text(json.dumps({"users":[],"groups":[chat],"tenant":""}),encoding="utf8")
    assert office.allowed(members[1],chat,"group") and not office.allowed(members[1],chat,"dm")
    assert not office.allowed(members[1],"oc_other","group")
    with ThreadPoolExecutor(4) as pool:rows=list(pool.map(run,range(4)))
    assert len(set(x[0] for x in rows))==len(set(x[1] for x in rows))==4
    overlap=min(r[3] for r in rows)-max(r[2] for r in rows)
    assert overlap>0
    print(f"PASS: four distinct Hermes sessions, workspaces, answers. Overlap {overlap:.2f}s")
finally:a.unlink(missing_ok=True)
