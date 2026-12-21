"""In-container test for a DISPOSABLE LabTwin QA instance only.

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
    import importlib
    office=importlib.import_module(type(adapter).__module__.rsplit(".",2)[0]+".lab_shell.feishu_actions")
    office.install_adapter(type(adapter))
    office.bootstrap()
    assert "lark-doc" in office.cli(["skills","read","lark-doc"],text=True)
    preview=office.cli(["api","POST","/open-apis/docx/v1/documents","--data","-","--as","bot","--dry-run"],'{"title":"QA"}')
    assert preview["api"][0]["body"]["title"]=="QA"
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
    recorded=office.ROOMS.get("oc_group"+chat_suffix,[])
    assert len(recorded)==1 and recorded[0]["text"]==denied, len(recorded)
    assert not office.ROOMS.get("oc_p2p"+chat_suffix)
    print("PASS: r13 bot-only CLI and official doc skill, silent group context")
    assert all(e.source.chat_id.endswith(chat_suffix) and e.source.user_id==ok_id for e in events)
    assert events[0].text==quick and "R81" in events[1].text
    import importlib
    link=importlib.import_module(type(adapter).__module__.rsplit(".",2)[0]+".lab_shell.feishu_link")
    link.install_feedback()
    log=[]
    async def add(mid,emoji):
        log.append((mid,emoji))
        return 'qa_reaction'
    async def remove(mid,rid):
        log.append((mid,rid))
        return True
    adapter._add_reaction=add
    adapter._remove_reaction=remove
    for e in events:
        await adapter._run_processing_hook("on_processing_start",e)
        await asyncio.sleep(0)
        assert log[-1]==(e.message_id,"Typing"),log
        await adapter._run_processing_hook("on_processing_complete",e,module.ProcessingOutcome.SUCCESS)
        await asyncio.sleep(.02)
        assert log[-1]==(e.message_id,"qa_reaction")
    print("PASS: asynchronous Feishu reaction lifecycle on real adapter")
    print("PASS: 7 native adapter events -> 2 admitted; DM and group mention only")
    return events
admitted=asyncio.run(sample())
from gateway.run import GatewayRunner
from hermes_cli.runtime_provider import resolve_runtime_provider
from tools.registry import registry
tools=_get_platform_tools(load_config_readonly(),'feishu')
assert set(tools)=={'lab_shell'} and registry.get_entry('lab_feishu') and registry.get_entry('lab_reference') and registry.get_entry("lab_shell")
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
    if os.getenv("LABTWIN_DRAFT_REVIEW")=="yes":
        from tools.registry import registry
        entry=registry.get_entry("lab_reference")
        lookup=entry.handler
        reads=[]
        def ref(args,**kwargs):
            reads.append(str(args.get("id",""))[:16])
            return lookup(args,**kwargs)
        entry.handler=ref
        questions=json.loads((home/"review-questions.json").read_text(encoding="utf8"))
        results=[]
        for i,text in enumerate(questions):
            # A new synthetic chat prevents another question leaking the answer.
            globals()["chat_suffix"]=uuid.uuid4().hex[:10]
            await adapter._handle_message_event_data(event("p2p",text=text))
            current=admitted[-1]
            assert text in current.text and current.source.chat_id.endswith(chat_suffix)
            reads.clear()
            now=time.monotonic()
            answer=await runner._handle_message(current)
            assert isinstance(answer,str) and answer
            results.append({"case":i+1,"answer":answer,"read":list(reads),"seconds":round(time.monotonic()-now,2)})
            (home/"review-answers.json").write_text(json.dumps(results,ensure_ascii=False),encoding="utf8")
        assert not outbound
        print("PASS: draft review completed with zero Feishu traffic")
        return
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
    live=os.getenv("LABTWIN_PLOT_QA")=="live"
    if live or os.getenv("LABTWIN_PLOT_QA")=="yes":
        import importlib
        from io import BytesIO
        from PIL import Image
        delivery=importlib.import_module(type(adapter).__module__.rsplit(".",2)[0]+".lab_shell.delivery")
        await adapter._handle_message_event_data(event("p2p",text=("算一个二能级系统拉比给我看？共振驱动 Ω/(2π) = 100 kHz，无耗散，初态为基态。请给两个周期的布居图，并附上 401 个点的 CSV，列名 time_us,excited,ground，列出 π 脉冲和周期，用 μs 作单位。" if live else "算一个二能级系统拉比给我看？ RABI_REQUEST")))
        current=admitted[-1]
        assert "拉比" in current.text
        snapshots=[]; uploads=[]
        def image_create(req):
            data=req.request_body.image.read()
            im=Image.open(BytesIO(data));im.verify()
            assert im.width>800 and im.height>400 and im.format=="PNG"
            (home/"plot-qa.png").write_bytes(data)
            uploads.append("png")
            return N(success=lambda:True,data=N(image_key="img_v3_qa"))
        def file_create(req):
            data=req.request_body.file.read()
            if live:
                import csv,io
                rows=list(csv.reader(io.StringIO(data.decode("utf-8-sig"))))
                assert len(rows)==402 and rows[0]==["time_us","excited","ground"],(len(rows),rows[0])
                for index,expected in [(0,0),(50,.5),(100,1),(200,0),(300,1),(400,0)]:
                    t,excited,ground=map(float,rows[index+1])
                    assert abs(t-.05*index)<1e-6 and abs(excited-expected)<1e-6 and abs(ground+excited-1)<1e-6
                (home/"plot-qa.csv").write_bytes(data)
            else:
                assert data.startswith(b"time_us,excited,ground") and len(data.splitlines())==402
            uploads.append("csv")
            return N(success=lambda:True,data=N(file_key="file_v3_qa"))
        def patch(req):
            assert req.paths["message_id"]=="om_out"
            snapshots.append(json.loads(req.request_body.content))
            return N(success=lambda:True,data=N(message_id="om_out"))
        adapter._client=N(im=N(v1=N(image=N(create=image_create),file=N(create=file_create),message=N(patch=patch))))
        await adapter._run_processing_hook("on_processing_start",current)
        turn=delivery.find(dict(chat_id=current.source.chat_id,message_id=current.message_id,user_id=ok_id))
        assert turn
        await delivery.status(adapter,turn,"正在计算并准备图表…")
        result=await runner._handle_message(current)
        if live:
            assert all(x in result for x in ("5","10")) and ("μs" in result or "µs" in result or "微秒" in result),str(result)[:200]
        else:
            assert "5 μs" in result and "10 μs" in result
        assert "/workspace" not in result and "MEDIA" not in result, str(result)[:200]
        assert len(turn.items)==2, (list(turn.items),turn.errors)
        receipts=[]
        await adapter._send_final_text(current,"qa-synthetic",result,{},False,0,receipts.append)
        await adapter._run_processing_hook("on_processing_complete",current,module.ProcessingOutcome.SUCCESS)
        await asyncio.sleep(.1)
        assert len(receipts)==1 and receipts[0].success
        assert len(outbound)==4 and outbound[2]["msg_type"]=="interactive" and outbound[3]["msg_type"]=="file", [x["msg_type"] for x in outbound]
        assert all(x["reply_to"]==current.message_id for x in outbound[2:])
        assert sorted(uploads)==["csv","png"] and snapshots
        final=snapshots[-1]
        assert final["config"]["update_multi"] and final["elements"][-1]["img_key"]=="img_v3_qa"
        assert "5" in final["elements"][0]["content"]
        assert not delivery.TURNS
        print("PASS: Rabi plot PNG inside original progress card + CSV, real SDK payloads and ledger")
        if not live:
            globals()["chat_suffix"]=uuid.uuid4().hex[:9]
            async def inbound(text):
                await adapter._handle_message_event_data(event("p2p",text=text))
                return admitted[-1]
            original=await inbound("LABTWIN_STREAM_CASE 用 100 kHz 做计算")
            await adapter._run_processing_hook("on_processing_start",original)
            key=adapter._event_session_key(original)
            turn=delivery.find(dict(chat_id=original.source.chat_id,message_id=original.message_id,user_id=ok_id))
            assert turn and turn.session==key
            await delivery.status(adapter,turn,"正在核对输入…")
            active=asyncio.create_task(runner._handle_message(original))
            for _ in range(160):
                if "第一轮计算" in turn.shown or active.done():break
                await asyncio.sleep(.1)
            assert not active.done() and "第一轮计算" in turn.shown,("expected draft before completion",turn.shown,active.done())
            probe=await inbound("不是，你要装quitp了？")
            await adapter._handle_message_while_active(probe,key)
            assert probe._gateway_accepted and not active.done()
            assert outbound[-1]["reply_to"]==probe.message_id and "不会触发安装" in outbound[-1]["payload"]
            foreground=importlib.import_module(delivery.__package__+".live")
            ctx=dict(chat_id=original.source.chat_id,message_id=original.message_id,user_id=ok_id)
            foreground.command_start(ctx,"cargo build")
            foreground.command_end(ctx,{"status":101,"output":"error[E0433]: cannot find `windows` in `os` UNTRUSTED_PRIVATE_OUTPUT"})
            for question in ("卡在哪里了，为什么花了这么长时间","问题在哪","问题在哪，你说话"):
                followup=await inbound(question)
                await asyncio.wait_for(adapter._handle_message_while_active(followup,key),2)
                assert followup._gateway_accepted and turn.revision==0 and not active.done()
                assert outbound[-1]["reply_to"]==followup.message_id
                assert "Windows" in outbound[-1]["payload"] and "UNTRUSTED" not in outbound[-1]["payload"]
            print("PASS: three status questions returned command evidence without revising or restarting the active task")
            update=await inbound("改成 88 kHz")
            await adapter._handle_message_while_active(update,key)
            assert update._gateway_accepted and turn.revision==1
            answer=await asyncio.wait_for(active,35)
            assert "88 kHz" in answer and "100 kHz" not in answer,answer[:140]
            await adapter._send_final_text(original,key,answer,{},False,0,lambda x:None)
            await adapter._run_processing_hook("on_processing_complete",original,module.ProcessingOutcome.SUCCESS)
            await asyncio.sleep(.3)
            assert "88 kHz" in str(snapshots[-1])
            print("PASS: live partial card, mid-turn question replied before completion, accepted correction and revised final on the same card")
            globals()["chat_suffix"]=uuid.uuid4().hex[:9]
            job=await inbound("LABTWIN_STREAM_CASE 再测一次 100 kHz")
            await adapter._run_processing_hook("on_processing_start",job)
            key=adapter._event_session_key(job)
            turn=delivery.find(dict(chat_id=job.source.chat_id,message_id=job.message_id,user_id=ok_id))
            await delivery.status(adapter,turn,"正在准备…")
            active=asyncio.create_task(runner._handle_message(job))
            for _ in range(160):
                if "第一轮计算" in turn.shown or active.done():break
                await asyncio.sleep(.1)
            assert not active.done() and "第一轮计算" in turn.shown
            foreground=importlib.import_module(delivery.__package__+".live")
            stop=await inbound("停止当前任务")
            from dataclasses import replace
            wrong=replace(stop,source=replace(stop.source,user_id="ou_denied"))
            assert not await foreground.follow(adapter,wrong,key)
            assert not await foreground.follow(adapter,stop,key+"-another-chat")
            assert not turn.cancelled
            await adapter._handle_message_while_active(stop,key)
            assert stop._gateway_accepted and turn.cancelled
            output=await asyncio.wait_for(active,12)
            await adapter._send_final_text(job,key,output,{},False,0,lambda x:None)
            await adapter._run_processing_hook("on_processing_complete",job,module.ProcessingOutcome.SUCCESS)
            await asyncio.sleep(.3)
            assert "已停止" in str(snapshots[-1]) and "100 kHz" not in str(snapshots[-1])
            print("PASS: same-sender cancellation while streaming, unrelated principals and sessions cannot steer")
asyncio.run(reply())
print("PASS: 2 replies used their original session and message; no real network send")
