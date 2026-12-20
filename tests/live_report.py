"""Pipe into the sealed QA gateway after placing the public example in /opt/data/demo.tex."""
from pathlib import Path
from types import SimpleNamespace as NS
import sys,os,json,io,zipfile,uuid
assert os.getenv("LABRELAY_TEST_ONLY")=="sealed-fixture"
assert {p.name for p in Path("/sys/class/net").iterdir()}=={"lo"}
sys.path[:0]=["/opt/lab/policy","/opt/hermes"]
import guard
base=Path("/opt/data")
assert guard.read_env(base/".env",20)["FEISHU_APP_ID"] in {"cli_fixture","cli_fixture_qr","cli_fixture_manual"}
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
    src=(base/"demo.tex").read_text("utf8")
    result=json.loads(tool.handler({"source":src}))
    print("lab_report",result,flush=True)
    title=research.report_stem(src)
    assert not result.get("errors") and set(result["staged"])=={title+".pdf",title+"-source.zip"}
    files={x.name:x.data for x in turn.items.values()}
    assert files[title+".pdf"].startswith(b"%PDF-")
    with zipfile.ZipFile(io.BytesIO(files[title+"-source.zip"])) as z:
        assert z.read("main.tex").decode()==src.strip()
        assert z.read("labtwin.sty")==Path(research.__file__).with_name("labtwin.sty").read_bytes()
    for name,data in files.items():(base/name).write_bytes(data)
    print("PASS: Hermes registered tool to host bridge, isolated TeX and PDF + source staging")
finally:clear_session_vars(tokens)
