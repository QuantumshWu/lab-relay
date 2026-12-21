"""Pipe into the sealed QA gateway after placing the public example in /opt/data/demo.tex."""
from pathlib import Path
from types import SimpleNamespace as NS
import sys,os,json,io,zipfile,uuid
assert os.getenv("LABRELAY_TEST_ONLY")=="sealed-fixture"
assert {p.name for p in Path("/sys/class/net").iterdir()}=={"lo"}
sys.path[:0]=["/opt/lab/policy","/opt/hermes"]
import guard
base=Path("/opt/data")
app=guard.read_env(base/".env",20)["FEISHU_APP_ID"]
assert app in {"cli_fixture","cli_fixture_qr","cli_fixture_manual"}
os.environ["FEISHU_APP_ID"]=app
os.environ["LABRELAY_GATEWAY"]="1"
guard.check_runtime()
from tools.registry import registry
from gateway.session_context import set_session_vars,clear_session_vars
tool=registry.get_entry("lab_report")
research=sys.modules[tool.handler.__module__]
uid="ou_permitted_fixture"
source=NS(chat_type="dm",user_id=uid,chat_id="oc_qa_private",thread_id="")
event=NS(source=source,message_id="om_"+uuid.uuid4().hex,text="请生成中文报告")
tokens=set_session_vars(platform="feishu",chat_id=source.chat_id,chat_type="dm",user_id=uid,
    message_id=event.message_id,session_key="labtwin-report-qa",session_id=uuid.uuid4().hex,turn_event=event,async_delivery=False)
try:
    turn=research.delivery.begin(event)
    import importlib
    learning=importlib.import_module(research.__package__+".learning")
    from hermes_cli.lifecycle import invoke_hook
    ctx=research.current()
    actor=research.caller(ctx)[0]
    other=research.caller({**ctx,"user_id":"ou_other_fixture"})[0]
    def setting(action,value="",kind="report"):
        return research.office.request({"op":"preference","action":action,"kind":kind,"value":value},ctx)
    turn.question="这次用单栏"
    assert "error" in setting("set","单栏")
    turn.question="以后我的报告都用双栏排版"
    assert "saved" in setting("set","报告采用双栏排版")
    assert learning.personal(actor)["report"]=="报告采用双栏排版" and not learning.personal(other)
    def recall():
        return str(invoke_hook("pre_llm_call",session_id="fixture"))
    assert "双栏排版" in recall()
    from contextvars import copy_context
    def group(who):
        tok=set_session_vars(platform="feishu",chat_id="oc_qa_group",chat_type="group",user_id=who,
            message_id="om_group",session_key="qa-group",session_id=uuid.uuid4().hex,turn_event=event,async_delivery=False)
        try:return recall()
        finally:clear_session_vars(tok)
    assert "双栏排版" in copy_context().run(group,uid)
    assert "双栏排版" not in copy_context().run(group,"ou_other_fixture")
    assert research.current()==ctx
    assert "双栏排版" not in learning.context("报告格式")
    turn.question="清除我的排版偏好"
    assert "cleared" in setting("clear") and "双栏排版" not in recall()
    turn.question=event.text
    src=(base/"demo.tex").read_text("utf8")
    result=json.loads(tool.handler({"source":src}))
    print("lab_report",result,flush=True)
    title=research.report_stem(src)
    assert result["staged"]==[title+".pdf"] and len(turn.items)==1
    turn.items.clear()
    turn.question="请生成中文报告，附源码"
    result=json.loads(tool.handler({"source":src}))
    assert not result.get("errors") and set(result["staged"])=={title+".pdf",title+"-source.zip"}
    files={x.name:x.data for x in turn.items.values()}
    assert files[title+".pdf"].startswith(b"%PDF-")
    with zipfile.ZipFile(io.BytesIO(files[title+"-source.zip"])) as z:
        assert z.read("main.tex").decode()==src.strip()
        assert z.read("labtwin.sty")==Path(research.__file__).with_name("labtwin.sty").read_bytes()
        assert z.read("labtwin-plot.tex")==Path(research.__file__).with_name("labtwin-plot.tex").read_bytes()
    for name,data in files.items():(base/name).write_bytes(data)
    print("PASS: Hermes registered tool to host bridge, individual style across chats, isolated TeX, PDF only and explicit source bundle")
finally:clear_session_vars(tokens)
