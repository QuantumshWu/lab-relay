"""Work on the PC itself, messages sent while a task runs, long output. No model, account, network or container."""
import asyncio
import importlib.util
import itertools
import json
import os
from pathlib import Path
import re
import socket
import sys
import tempfile
import threading
import time
from types import SimpleNamespace as N
import unittest
from unittest.mock import AsyncMock,MagicMock,patch

POLICY=Path(__file__).resolve().parents[1]/"assets/runtime/policy"
spec=importlib.util.spec_from_file_location("lab_shell",POLICY/"lab_shell.py",submodule_search_locations=[str(POLICY)])
plugin=importlib.util.module_from_spec(spec)
sys.modules[spec.name]=plugin
spec.loader.exec_module(plugin)
from lab_shell import audience,delivery,feishu_actions as office,inbox,live,research

FOLDER=tempfile.TemporaryDirectory(ignore_cleanup_errors=True)


def store(case):
    """An inbox of its own."""
    box=inbox.Store(Path(FOLDER.name)/(case.id()+".sqlite3"))
    p=patch.object(inbox,"STORE",box);p.start();case.addCleanup(p.stop);case.addCleanup(lambda:(box.pool.shutdown(),box.db.close()))
    return box


ASK={"platform":"feishu","user_id":"ou_admin","user_name":"林","chat_id":"oc_lab","chat_type":"group","thread_id":"omt_a","message_id":"om_ask"}


class OnThePC(unittest.TestCase):
    """What a person may let the robot do on the PC itself. The PC decides again. Nothing has to be confirmed in the chat."""
    def setUp(self):
        self.policy={"users":["ou_member"],"groups":[],"operators":["ou_operator"],"admins":["ou_admin"],"blocked":[],"sandbox":False}
        office.JOBS.clear();delivery.TURNS.clear();self.addCleanup(delivery.TURNS.clear);self.addCleanup(office.JOBS.clear)
        self.store=store(self)
        self.sent=[];self.reply={"status":0,"output":"done"};self.files={"数据/run 1.csv":b"1,2","RUN 1.csv":b"3"}
        self.live={"chat":"","pc":{}}  # What provider.py knows of the conversation and of the tasks on the PC.
        def post(path,data,timeout,token=None):
            if path=="live":return self.live
            self.sent.append((data,timeout))
            return json.loads(json.dumps(self.reply))
        def work(name,data=None,*,ctx=None,**more):
            if data is not None:self.files[name]=data
            elif name not in self.files:raise office.Problem("工作文件不可用。")
            return self.files[name]
        self.ctx=dict(ASK)
        for q in (patch.dict(os.environ,FEISHU_APP_ID="cli_lab",FEISHU_ALLOWED_USERS="ou_owner",LABTWIN_OWNER_KEY=""),
                  patch.object(audience,"policy",lambda:self.policy),patch.object(office,"identity",lambda:self.ctx),
                  patch.object(research,"post",post),patch.object(office,"work_file",work)):
            q.start();self.addCleanup(q.stop)
        os.environ["LABTWIN_OWNER_KEY"]=plugin.caller({"user_id":"ou_owner"})[0]
        self.turn=delivery.begin(N(message_id="om_ask",text="把失谐设到 5 MHz",source=N(**ASK)))

    def call(self,kind,**args):
        job=live.Job(self.ctx,kind,None,self.turn,m=self.turn.first)
        return json.loads(getattr(research,kind.removeprefix("lab_"))(args,job=job)),job

    def test_who_may_use_the_pc_follows_the_list_of_the_owner(self):
        for uid,reach in (("ou_owner","all"),("ou_admin","all"),("ou_operator","programs"),("ou_member",""),("ou_other","")):
            self.assertEqual(live.reach(self.turn,{**ASK,"user_id":uid}),reach,uid)
        self.policy["computer"]=True  # Saved since the level means the whole PC.
        self.assertEqual(live.reach(self.turn,{**ASK,"user_id":"ou_operator"}),"all")
        self.assertEqual(live.reach(self.turn,{**ASK,"user_id":"ou_owner","is_bot":True}),"")
        self.turn.first.quiet=True  # Nobody has asked the robot for anything.
        self.assertEqual(live.reach(self.turn,ASK),"")
        self.assertIn("没有让你做事",self.call("lab_computer",task="x")[0]["error"])
        self.turn.first.quiet=False
        for rules in ({},{**self.policy,"sandbox":True}):
            with patch.object(audience,"policy",lambda:rules):self.assertEqual(live.reach(self.turn,{**ASK,"user_id":"ou_owner"}),"")
        self.assertEqual(self.sent,[])

    def test_a_task_goes_to_the_pc_with_its_files_and_without_a_question(self):
        self.reply={"report":"现在是 5 MHz","agent":"Codex","files":{"图.png":"cG5n"}}
        said,job=self.call("lab_computer",task='{"folder":"D:/lab/control","task":"把失谐设到 5 MHz"}',files=["数据/run 1.csv","RUN 1.csv","RUN 1.csv"])
        (order,limit),=self.sent
        self.assertEqual({k:order[k] for k in ("target","op","task","command","folder","agent","timeout","files")},{"target":"computer","op":"run","task":job.id,
            "command":"把失谐设到 5 MHz","folder":"D:/lab/control","agent":"","timeout":0,"files":{"run 1.csv":"MSwy","_RUN 1.csv":"Mw=="}})
        self.assertIsNone(limit)
        self.assertEqual((said["report"],self.files[said["files"][0]]),("现在是 5 MHz",b"png"))
        self.assertRegex(said["files"][0],r"^windows-[0-9a-f]{8}/图\.png$")
        self.assertEqual(self.call("lab_computer",task="看看串口")[0]["agent"],"Codex")
        self.assertEqual((self.sent[-1][0]["folder"],self.sent[-1][0]["command"]),("","看看串口"))
        self.reply={"status":0,"output":"done"}
        self.assertEqual(self.call("lab_host",command="Get-Date")[0],{"status":0,"output":"done","files":[]})
        self.call("lab_instrument",request='{"op":"list"}')
        self.assertEqual([d["target"] for d,_ in self.sent],["computer","computer","windows","instrument"])
        # Whether something may be running decides about the next step.
        self.assertIn("没有开始",self.call("lab_computer",task="x",files=["fehlt.csv"])[0]["error"])
        self.assertEqual(len(self.sent),4)
        # A long name keeps its end, and the PC takes it.
        self.files["长"*90+".csv"]=b"5"
        self.call("lab_computer",task="x",files=["长"*90+".csv"])
        name,=self.sent[-1][0]["files"]
        self.assertTrue(name.endswith("长.csv") and 100<len(name.encode())<=160)

    def test_a_sub_agent_knows_what_the_person_said_unless_the_main_agent_leaves_it_out(self):
        self.live["chat"]="person: 那你测一下延迟"
        for task,command,agent in (("测 Apply 的耗时","<chat>\nperson: 那你测一下延迟\n</chat>\n\n测 Apply 的耗时",""),
                                   ('{"task":"查代码","agent":"claude","chat":false}',"查代码","claude")):
            self.call("lab_computer",task=task)
            self.assertEqual((self.sent[-1][0]["command"],self.sent[-1][0]["agent"]),(command,agent))
        self.assertIn("请从本轮可用的",self.call("lab_computer",task='{"task":"x","agent":"other"}')[0]["error"])

    def test_the_servers_of_the_pc_are_called_without_a_model(self):
        self.reply={"result":"80000000","target":"mcp"}
        said,_=self.call("lab_mcp",request='{"op":"call","server":"laser","tool":"read","arguments":{"channel":1},"folder":"D:/lab","agent":"codex"}')
        order=self.sent[-1][0]
        self.assertEqual((order["target"],json.loads(order["command"]),order["folder"],order["agent"],said["result"]),
            ("mcp",{"op":"call","server":"laser","tool":"read","arguments":{"channel":1}},"D:/lab","codex","80000000"))

    def test_the_main_agent_can_look_after_a_sub_agent(self):
        gate=threading.Event();self.addCleanup(gate.set)
        job=live.Job(self.ctx,"lab_computer",lambda job:gate.wait(9) and '{"report":"测完了"}',self.turn,m=self.turn.first)
        self.live["pc"]={job.id:{"words":["先读一次现在的值。"],"doing":"命令：python laser.py read all"}}
        began=time.monotonic();look=live.ask_job("wait",self.ctx,job.id,seconds=1)
        self.assertTrue(time.monotonic()-began<4 and look["running"]==job.id and look["said"]=="先读一次现在的值。" and "laser.py" in look["doing"])
        # The next look shows only what is new.
        self.live["pc"][job.id]["words"].append("改 CH3。")
        self.assertEqual(live.ask_job("wait",self.ctx,job.id,seconds=1)["said"],"改 CH3。")
        gate.set()
        self.assertEqual(live.ask_job("wait",self.ctx,job.id)["report"],"测完了")

    def test_a_tool_comes_back_when_the_main_agent_wants_it_and_its_work_goes_on(self):
        gate=threading.Event();self.addCleanup(gate.set);given=[]
        def work(args,job=None):
            given.append(args);job.now={"words":["先写一个小程序。"],"doing":"python fit.py"}
            return gate.wait(9) and '{"result":"拟合好了"}'
        with patch.object(office,"identity",return_value=self.ctx):
            began=time.monotonic();said=json.loads(live.patient("lab_delegate",work)({"agent":"claude","task":"拟合","seconds":1}))
            self.assertTrue(time.monotonic()-began<4 and said["said"]=="先写一个小程序。" and said["doing"]=="python fit.py")
            self.assertEqual(given,[{"agent":"claude","task":"拟合"}])
            gate.set()
            self.assertEqual(live.ask_job("wait",self.ctx,said["running"])["result"],"拟合好了")
            # Without it the tool waits for the end.
            self.assertEqual(json.loads(live.patient("lab_delegate",work)({"agent":"claude","task":"再来"}))["result"],"拟合好了")

    def test_a_break_costs_time_and_no_result(self):
        """The PC goes on by itself and keeps the result. The robot asks for it again and never sends the task twice."""
        broken=[ConnectionResetError(),research.urllib.error.HTTPError("x",502,"",{},None)]
        def post(path,data,timeout,token=None):
            if path=="live":return self.live
            self.sent.append(data)
            if broken:raise broken.pop()
            return {"report":"扫完了","files":{"a.csv":"MQ==","b.csv":"Mg=="},"folder":"D:/out"}
        kept=research.office.work_file
        def full(name,data=None,**more):
            if name.endswith("b.csv"):raise office.Problem("工作文件不可用。")
            return kept(name,data,**more)
        with patch.object(research,"post",post),patch.object(research.time,"sleep"),patch.object(office,"work_file",full):
            said,job=self.call("lab_computer",task="扫一遍")
        self.assertEqual([(d["op"],d["task"]) for d in self.sent],[("run",job.id),("wait",job.id),("wait",job.id)])
        # One file that finds no place takes nothing else with it.
        self.assertEqual((said["report"],[f[-5:] for f in said["files"]],said["not_received"]),("扫完了",["a.csv"],["b.csv"]))
        job.result=said
        self.assertIn("这些文件没有收下，还在这台电脑的 D:/out：b.csv",job.view()["output"])

    def test_the_next_run_of_the_robot_finds_its_tasks_again(self):
        self.reply={"report":"扫完了，共 5 点"}
        def notes():return [json.loads(r[0]) for r in self.store.do("select note from tasks").result()]
        def begin(mid,text):
            self.ctx={**ASK,"message_id":mid}
            turn=delivery.begin(N(message_id=mid,text=text,source=N(**self.ctx)))
            job=live.Job(self.ctx,"lab_computer",None,turn,m=turn.first)
            job.target=(None,None,"oc_lab",mid,{},self.ctx)
            research.computer({"task":text},job=job)
            return job.id
        open_,answered=begin("om_open","把失谐扫一遍"),begin("om_answered","扫完告诉我")
        self.assertEqual([n["id"] for n in notes()],[open_,answered])
        # The robot starts anew. One question has its answer already, the other one is asked again.
        office.JOBS.clear();delivery.TURNS.clear();self.sent.clear();self.ctx=dict(ASK)
        box=N(adapter="bot",open={"om_open":N(answer="")});told=[]
        async def start():
            for note in notes():live.recover(box,note)
        with patch.object(delivery,"send_background",side_effect=lambda target,text,*a:told.append((target[1:4],text)) or True):
            asyncio.run(start())
            jobs=list(office.JOBS.values())
            for j in jobs:j.done.wait(3)
            until=time.monotonic()+3
            while len(notes())>1 and time.monotonic()<until:time.sleep(.02)
        self.assertEqual({(d["op"],d["task"]) for d,_ in self.sent},{("wait",open_),("wait",answered)})
        self.assertEqual([t for t,_ in told],[("bot","oc_lab","om_answered")]);self.assertIn("扫完了，共 5 点",told[0][1])
        self.assertEqual([n["id"] for n in notes()],[open_])
        # The model reads which task is there and takes its result.
        turn=delivery.begin(N(message_id="om_open",text="把失谐扫一遍",source=N(**{**ASK,"message_id":"om_open"})))
        note=live.take_over(turn)
        self.assertTrue(open_ in note and "已经结束" in note and "把失谐扫一遍" in note and answered not in note,note)
        self.assertEqual(live.take_over(turn),"")
        with patch.object(live,"control",return_value={"to":0}):
            self.assertEqual(live.ask_job("wait",{**ASK,"message_id":"om_open"},open_)["report"],"扫完了，共 5 点")
            live.close(turn)
        self.assertEqual(notes(),[])

    def test_further_words_and_a_stop_reach_the_task(self):
        gate=threading.Event();self.reply={"told":True}
        job=live.Job(ASK,"lab_computer",lambda job:gate.wait(5) and '{"stopped":true,"report":"只扫了一半"}',self.turn,m=self.turn.first)
        job.start()
        with patch.object(live,"control",return_value={"to":0}),patch.object(office,"authorized",return_value=True):
            # Words that were not meant for the robot change nothing there.
            self.turn.first.quiet=True
            for op in ("tell","drop"):
                with self.assertRaisesRegex(office.Problem,"没有让你做事"):live.ask_job(op,ASK,job.id,"停在 7 就行")
            self.assertEqual(self.sent,[]);self.turn.first.quiet=False
            self.assertEqual(live.ask_job("tell",ASK,job.id,"改成 7 MHz")["told"],job.id)
            self.assertEqual((self.sent[-1][0]["op"],self.sent[-1][0]["task"],self.sent[-1][0]["command"]),("tell",job.id,"改成 7 MHz"))
            self.reply={"error":"这个任务已经结束，没有收到补充。"}
            with self.assertRaisesRegex(office.Problem,"没有收到补充"):live.ask_job("tell",ASK,job.id,"x")
            threading.Timer(.3,gate.set).start()
            self.assertEqual(live.ask_job("drop",ASK,job.id),{"ended":job.id,"stopped":True,"report":"只扫了一半"})
        self.assertEqual((self.sent[-1][0]["op"],job.state),("stop","已结束"))

    def test_a_second_task_does_not_wait_in_silence_behind_the_first(self):
        gate=threading.Event();self.addCleanup(gate.set)
        first=live.Job(ASK,"lab_computer",lambda job:gate.wait(5) and "{}",self.turn,m=self.turn.first);first.about="扫 9 个点";first.start()
        said,_=self.call("lab_computer",task="只扫 3 个点")
        self.assertEqual((said["busy"],self.sent),([{"task":first.id,"about":"扫 9 个点"}],[]))
        self.assertIn("没有开始",said["note"])
        self.assertEqual(self.call("lab_host",command="Get-Date")[0]["output"],"done")  # Beside it.
        self.ctx={**ASK,"user_id":"ou_owner"}  # Another person has a client of their own.
        self.assertNotIn("busy",self.call("lab_computer",task="x")[0])
        self.ctx=dict(ASK);gate.set();first.done.wait(3)
        self.assertNotIn("busy",self.call("lab_computer",task="x")[0])

    def test_the_card_shows_what_happens_there(self):
        job=live.Job(ASK,"lab_computer",None,self.turn,m=self.turn.first);job.state="运行中"
        self.turn.began=True;self.turn.first.seen=True
        def card(pc):return live.view(self.turn,self.turn.first,{"step":{},"to":0,"say":{"0":"我先看激光器现在的失谐。"},"pc":{job.id:pc}})[0].split(" · 已用")[0].removesuffix("…")
        self.assertEqual(card({}),"我先看激光器现在的失谐。\n\n正在电脑上操作")
        self.assertEqual(card({"words":["现在是 7.5 MHz。","准备改成 5 MHz。"],"doing":"lab · set_detuning"}),"现在是 7.5 MHz。\n准备改成 5 MHz。\n\n正在电脑上操作（lab · set_detuning）")
        self.assertEqual(card({"words":["password: abc"],"doing":""}),"我先看激光器现在的失谐。\n\n正在电脑上操作")


class Added(unittest.IsolatedAsyncioTestCase):
    """Whatever is written during a task reaches the model or gets an answer of its own. No wording decides about it."""
    def setUp(self):
        delivery.TURNS.clear();office.JOBS.clear();store(self)
        self.addCleanup(delivery.TURNS.clear);self.addCleanup(office.JOBS.clear)
        self.state={"step":{},"to":0,"say":{}}
        for p in (patch.dict(os.environ,FEISHU_APP_ID="cli_lab"),patch.object(office,"authorized",return_value=True),patch.object(office,"identity",return_value=ASK),
                  patch.object(live,"control",side_effect=lambda turn,op="status":self.ops.append(op) or self.state),
                  patch.dict(sys.modules,{"agent":N(),"agent.prompt_builder":N(steer_user_row=lambda text:{"role":"user","content":"[OUT-OF-BAND USER MESSAGE — of the user]\n"+text+"\n[/OUT-OF-BAND USER MESSAGE]"})})):
            p.start();self.addCleanup(p.stop)
        self.ops=[]
        self.bot=N(_event_session_key=lambda e:"s",_mentions_self=lambda raw:"@" in raw.content,_handle_message_with_guards=AsyncMock())
        self.cards={}
        async def create(adapter,m,payload,name=""):
            self.cards[m.mid]=payload["body"]["elements"][0]["content"];return N(success=True,message_id="card of "+m.mid)
        p=patch.object(delivery,"create_card",side_effect=create);p.start();self.addCleanup(p.stop)

    def turn(self,mid="om_ask",**state):
        turn=delivery.begin(N(text="算一下",message_id=mid,source=N(**{**ASK,"message_id":mid})))
        for k,v in {"session":"s","adapter":self.bot,"began":True,**state}.items():setattr(turn,k,v)
        return turn

    async def write(self,text,mid=None,**who):
        mid=mid or "om_"+str(time.monotonic_ns())
        raw=N(message_id=mid,message_type="text",chat_type="group",content="@")
        event=N(text=text,message_id=mid,media_urls=[],media_types=[],raw_message=N(event=N(message=raw)),source=N(is_bot=False,**{**ASK,"message_id":mid,**who}))
        taken=await live.follow(self.bot,event)
        await asyncio.gather(*live.BACKGROUND)
        return taken,event

    def step(self,turn):
        """The next step of the model, after the result of the last one."""
        request={"messages":[{"role":"user","content":"算一下"},{"role":"assistant","content":""},{"role":"tool","content":"{}"}],"api_messages":[{}]}
        live.hand_over(turn,request)
        return request["messages"][3:]

    async def test_any_wording_reaches_the_running_answer_once_under_a_number(self):
        runs,waits=self.turn("om_1"),self.turn("om_2",began=False,waits=True)
        said=["发图","谢谢","为什么用 RK4？","另一个任务：查文献","先别画了，改成 88 kHz","停在 88 kHz","停","停止。","stop","算了，不用算了"]
        for text in said:self.assertTrue((await self.write(text))[0])
        self.assertEqual((waits.added,len({m.n for m in runs.added})),([],len(said)))
        # Every message shows at once that it has arrived, in a card of its own.
        self.assertEqual({m.mid:"已收到，手上这一步做完就看。" for m in runs.added},self.cards)
        row,=self.step(runs)
        self.assertEqual(re.findall('<added n="(\\d+)">\n(.*?)\n</added>',row["content"]),[(str(m.n),t) for m,t in zip(runs.added,said)])
        self.assertEqual(self.step(runs),[])
        with patch.object(sys,"path",[str(POLICY),*sys.path]):import provider
        self.assertEqual(provider.asked([{"role":"user","content":"算一下"},row]),"\n".join(["算一下",*said]))
        # The same message twice, another person, another chat, and commands.
        self.assertTrue((await self.write("发图",runs.added[0].event.message_id))[0])
        self.assertEqual(len(runs.added),len(said))
        for text,who in (("发图",{"user_id":"ou_second"}),("发图",{"chat_id":"oc_other"}),("/new",{}),("!run ls",{}),("确认 3fa9c1d2",{}),("取消\n3fa9c1d2",{})):
            with self.subTest(text,**who):self.assertFalse((await self.write(text,**who))[0])
        runs.finishing=waits.finishing=True
        self.assertFalse((await self.write("发图"))[0])

    async def test_hermes_only_gets_words_where_it_can_store_them(self):
        """It appends to a conversation and never holds two rows of a person in a row. Otherwise it stores them twice."""
        turn=self.turn()
        await self.write("单位用 kHz")
        opened=live.opening()["context"]
        self.assertEqual(re.findall('<added n="(\\d+)">\n(.*?)\n</added>',opened),[(str(turn.added[0].n),"单位用 kHz")])
        self.assertIsNone(live.opening())
        await self.write("再加图例")
        first={"messages":[{"role":"user","content":"算一下\n\n"+opened}],"api_messages":[{}]}
        live.hand_over(turn,first)
        self.assertEqual((len(first["messages"]),[m.seen for m in turn.added]),(1,[True,False]))
        row,=self.step(turn)
        self.assertIn("再加图例",row["content"]);self.assertNotIn("kHz",row["content"])

    async def test_the_stop_command_ends_all_of_it(self):
        runs,waits=self.turn("om_1"),self.turn("om_2",began=False,waits=True)
        await self.write("再加一张")
        taken,event=await self.write("/stop")
        self.assertTrue(taken and runs.cancelled and waits.cancelled and self.ops.count("stop")==2)
        self.assertEqual((self.cards[event.message_id],[m.seen for m in runs.added]),("正在停止…",[False,True]))
        self.assertFalse((await self.write("算别的"))[0])  # It is a new question.

    async def test_the_stop_command_reaches_the_pc_after_the_answer_as_well(self):
        gate=threading.Event();told=[]
        def tell(job,op,text="-"):
            told.append((op,job.id))
            if len(told)>1:gate.set()  # The first one gets lost.
        turn=self.turn()
        job=live.Job(ASK,"lab_computer",lambda job:gate.wait(9) and '{"stopped":true}',turn,m=turn.first);job.start()
        other=live.Job({**ASK,"user_id":"ou_second"},"lab_computer",lambda job:gate.wait(9) and "{}");other.start()
        live.close(turn);delivery.TURNS.clear()  # The answer is out: it goes on and reports by itself.
        async def render(adapter,m,text,files):self.cards[m.mid]=text
        with patch.object(research,"tell_pc",tell),patch.object(delivery,"render",render),patch.object(job.done,"wait",side_effect=lambda t=None:time.sleep(.05)):
            taken,event=await self.write("/stop")
        self.assertTrue(taken and job.done.is_set() and job.taken and {i for _,i in told}=={job.id})
        self.assertEqual(self.cards[event.message_id],"已停止。已经完成的操作不会自动撤销。")
        # What goes through a connection that somebody else needs can go on. Then it does not say that it has stopped.
        turn=self.turn();job=live.Job(ASK,"lab_mcp",lambda job:'{"stopped":true,"left":true,"note":"可能还在继续"}',turn,m=turn.first);job.start();job.done.wait(5)
        self.assertEqual((await live.stopped([job]),await live.stopped([])),("可能还在继续","已停止。已经完成的操作不会自动撤销。"))
        live.close(turn);delivery.TURNS.clear();live.forget(job)
        self.assertEqual([live.limit(n) for n in (0,-3,0.2,30,None,True)],[float("inf"),float("inf"),1,30,float("inf"),float("inf")])
        self.assertFalse((await self.write("/stop"))[0])  # Nothing is left that could stop.
        with patch.object(live.time,"monotonic",side_effect=itertools.count(0,7)):
            self.assertIn("还没有确认",await live.stopped([N(done=threading.Event())]))

    async def test_a_card_only_shows_the_work_on_its_own_message(self):
        turn=self.turn();self.step(turn)
        def seen(**state):
            self.state={"step":{},"to":0,"say":{},**state}
            return [live.view(turn,m,self.state)[0].split(" · ")[0].removesuffix("…") for m in turn.all()]
        await self.write("另外画一张能级图");b=turn.added[0]
        self.assertEqual(seen(step={"action":"shell","lines":7,"to":0},say={"0":"我先算时序。"}),["我先算时序。\n\n正在写脚本，已写 5 行","已收到，手上这一步做完就看。"])
        self.step(turn)
        self.assertEqual(seen(say={"0":"我先算时序。"}),["我先算时序。\n\n正在思考","已看到。正在处理你的另一条消息，随后就是这条。"])
        self.assertEqual(seen(step={"action":"shell","lines":1,"to":b.n},to=b.n,say={"0":"我先算时序。",str(b.n):"能级图同时画。"}),["我先算时序。\n\n正在回应你的另一条消息，随后接着做这条。","能级图同时画。\n\n正在写脚本"])
        # What runs is shown below the message it is for, also while the model works on the other one.
        gate=threading.Event()
        for m,kind in ((turn.first,"lab_report"),(b,"lab_shell")):
            job=live.Job(ASK,kind,lambda job:gate.wait(5) and "{}",turn,m=m);job.start()
        self.assertEqual(seen(to=b.n,say={str(b.n):"能级图同时画。"}),["正在排版 PDF","能级图同时画。\n\n正在运行命令"])
        self.assertEqual(seen(to=b.n,step={"action":"answer","text":"见图","to":b.n}),["正在排版 PDF","见图\n\n"])
        gate.set()
        for job in live.own(turn):await asyncio.to_thread(job.done.wait,3)
        self.assertEqual(seen(waits=True)[0],"前面还有别的任务，正在排队")
        b.finishing=True
        self.assertEqual(live.view(turn,turn.first,{"to":b.n,"step":{"action":"answer","text":"见图","to":b.n}})[0].split(" · ")[0].removesuffix("…"),"正在思考")
        turn.cancelled=True
        self.assertEqual(set(seen()),{"正在停止"})
        self.assertEqual(live.view(self.turn("om_9",began=False,waits=True),turn.first,{}),("已收到，前一条回答发完就开始。",))

    async def test_new_words_never_cut_a_step_short(self):
        gate=threading.Event()
        def slow(args,**more):gate.wait(5);return json.dumps({"status":0,"output":"done"})
        turn=self.turn();self.step(turn)
        for look,ends in ((9,True),(.3,False)):  # It has time to finish. Only what takes long comes back in between.
            with self.subTest(look),patch.object(live,"LOOK",look):
                gate.clear();began=time.monotonic()
                call=asyncio.create_task(asyncio.to_thread(live.patient("lab_shell",slow),{"command":"x"}))
                await asyncio.sleep(.1);await self.write("另外画一张能级图");await asyncio.sleep(.6)
                self.assertEqual(call.done(),not ends)
                if ends:gate.set()
                result=json.loads(await call)
                self.assertEqual("output" in result,ends)
                if not ends:self.assertIn("没有受影响",result["note"])
                self.assertEqual(len(self.step(turn)),1)  # The new words follow the result.
                gate.set()

    async def test_the_model_can_really_end_what_runs(self):
        """The computer answers when it has really ended. Only then has it ended for the model."""
        turn=self.turn();self.step(turn);gate=threading.Event()
        for kind,pc in (("lab_shell",False),("lab_delegate",False),("lab_computer",True),("lab_host",True),("lab_instrument",True)):
            with self.subTest(kind):
                here,there=socket.socketpair();self.addCleanup(here.close);self.addCleanup(there.close);there.settimeout(.3)
                def work(job):
                    job.line=here
                    if pc:gate.wait(5);return '{"stopped":true}'
                    there.settimeout(5);there.recv(1);time.sleep(.5);return '{"error":"ended"}'
                gate.clear()
                job=live.Job(ASK,kind,work,turn,m=turn.first);job.start()
                while not job.line:await asyncio.sleep(.02)
                # On the PC it does not hang on the connection. It is told.
                with patch.object(research,"tell_pc",side_effect=lambda *a:gate.set()) as told:
                    said=await asyncio.to_thread(live.ask_job,"drop",ASK,job.id)
                    self.assertEqual([c.args[1] for c in told.call_args_list],["stop"] if pc else [])
                self.assertEqual((said["ended"],job.done.is_set(),job.state,job.taken,said.get("stopped",False)),(job.id,True,"已结束",True,pc))
                if pc:
                    with self.assertRaises(TimeoutError):there.recv(1)
        # What still waits for its place does not start any more.
        ran=[];job=live.Job(ASK,"background",lambda job:ran.append(1) or "{}",slots=threading.BoundedSemaphore(1))
        job.slots.acquire();job.start();live.ask_job("drop",ASK,job.id);job.slots.release()
        await asyncio.to_thread(job.done.wait,3)
        self.assertEqual((ran,job.state),([],"已结束"))

    async def test_nothing_that_runs_blocks_the_conversation(self):
        p=patch.object(live,"LOOK",.05);p.start();self.addCleanup(p.stop)
        gate=threading.Event();ran=[]
        def slow(args,**more):
            ran.append(args);gate.wait(5);return json.dumps({"status":0,"output":"done","files":["a.png"]})
        tool=live.patient("lab_shell",slow)
        def call():return asyncio.to_thread(lambda:json.loads(tool({"command":"x"})))
        def wait(task):return asyncio.to_thread(live.ask_job,"wait",ASK,task)
        turn=self.turn();self.step(turn)
        first=asyncio.create_task(call())
        await asyncio.sleep(.1)
        await self.write("加一条曲线");b=turn.added[0]
        task=(await asyncio.wait_for(first,2))["running"]
        self.step(turn)
        # The second request does not wait for the first. The first result comes along with whatever ends next.
        self.state={"step":{},"to":b.n,"say":{}}
        second=asyncio.create_task(call())
        await asyncio.sleep(.4)
        self.assertEqual((len(ran),[j["state"] for j in office.jobs(ASK)["jobs"]]),(2,["运行中","运行中"]))
        with patch.object(delivery,"answer") as out:
            said=await asyncio.to_thread(lambda:json.loads(live.answer({"to":b.n,"text":"好","files":["a.png"]})))
        self.assertEqual((out.call_args.args[1:],said["answered"],[x["n"] for x in said["open"]],{x["for"] for x in said["running"]}),((b,"好",["a.png"]),b.n,[0,b.n],{0,b.n}))
        gate.set()
        done=await second
        more=done.get("finished") or [await wait(task)]
        self.assertEqual((done["output"],more[0]["files"],len(ran)),("done",["a.png"],2))
        self.assertEqual(office.jobs(ASK)["jobs"],[])
        # What acts beyond the workspace starts only after everything has been read.
        gate.clear()
        await self.write("先别动仪器")
        host=live.patient("lab_host",slow)
        held=json.loads(await asyncio.to_thread(host,{"command":"x"}))["held"]
        self.assertEqual(len(ran),2)
        self.step(turn);gate.set()
        self.assertEqual(((await wait(held))["output"],len(ran)),("done",3))
        # A result that nobody needs any more is not told.
        gate.clear()
        first=asyncio.create_task(call());await asyncio.sleep(.1)
        await self.write("不用算了");task=(await first)["running"];self.step(turn)
        ending=asyncio.create_task(asyncio.to_thread(live.ask_job,"drop",ASK,task));await asyncio.sleep(.2)
        self.assertFalse(ending.done());gate.set()
        self.assertEqual(await ending,{"ended":task})
        with self.assertRaises(office.Problem):live.ask_job("tell",ASK,task,"改")
        with self.assertRaises(office.Problem):office.job_of({**ASK,"user_id":"ou_second"},task)
        # Nobody waited for this one. Its result still arrives, unless everything was stopped.
        for stopped in (False,True):
            gate.clear();turn.cancelled=False
            left=asyncio.create_task(call());await asyncio.sleep(.1)
            await self.write("先回答我");await left
            job=[j for j in office.JOBS.values() if not j.done.is_set()][0]
            with patch.object(live.Job,"report",autospec=True) as report:
                turn.cancelled=stopped
                live.close(turn);gate.set();job.done.wait(2);await asyncio.sleep(.05)
                self.assertEqual(report.call_count,0 if stopped else 1)
        turn.cancelled=True
        self.assertIn("已停止",(await call())["error"])


class LongOutput(unittest.TestCase):
    """A simulation prints its progress and fails at the end."""
    TEXT="run 7\n"+'step "0.1" ok\n'*2000+"ValueError: detuning\n"

    def setUp(self):
        for p in (patch.dict(os.environ,FEISHU_APP_ID="cli_lab"),patch.object(office,"authorized",return_value=True),patch.object(office,"identity",return_value=ASK)):
            p.start();self.addCleanup(p.stop)
        delivery.TURNS.clear();self.addCleanup(delivery.TURNS.clear)

    def job(self,**more):
        return patch.object(plugin,"run",return_value=json.dumps({"output":self.TEXT,"status":1,**more}))

    def check(self,text,limit):
        self.assertTrue(text.startswith("run 7\n") and text.endswith("ValueError: detuning\n"),text[-90:])
        self.assertRegex(text,"\n…（中间省略 [0-9]+ 字，可将完整结果写入工作文件）…\n")
        self.assertLessEqual(len(text),limit)
        shown=int(re.search("省略 ([0-9]+) 字",text)[1])+len(re.sub("\n…（.*?）…\n","",text))
        self.assertEqual(shown,len(self.TEXT))

    def test_direct_command(self):
        def run(**more):
            with self.job(**more):return plugin.on_admitted(platform="feishu",text="!run python a.py",source=ASK)["reply"]
        self.check(run().removeprefix("退出码 1\n"),10000)
        self.assertTrue(run(output="short").endswith("\nshort"))

    def test_output_the_runner_has_cut_says_so(self):
        worker=MagicMock()
        worker.socket.return_value.__enter__.return_value.makefile.return_value.__enter__.return_value.readline.return_value=b'{"uid":20001}'
        for cut in (False,True):
            answer={"status":1,"output":"step 1\n","truncated":cut,"artifacts":["/workspace/a.png"]}
            with patch.object(plugin,"socket",worker),patch.object(research,"post",return_value=answer) as post:
                reply=plugin.on_admitted(platform="feishu",text="!run python a.py",source=ASK)["reply"]
            post.assert_called_once()
            self.assertEqual(reply,"退出码 1\nstep 1\n"+("\n（输出超过 64 KB，后面的部分没有保留。可将完整结果写入工作文件。）" if cut else ""))

    def test_background_task(self):
        warning="一次最多交付 8 份文件，请合并其余文件。"
        with self.job(warning=warning),patch.object(office,"execute") as send,patch.object(live.threading,"Thread",lambda target,args=(),daemon=True:N(start=lambda:target(*args))):
            job=office._background({"command":"python a.py"},ASK)["started"]
        head,_,output=send.call_args.args[0]["text"].partition("\n")
        self.assertIn("失败 · 退出码 1",head)
        self.assertTrue(output.endswith("ValueError: detuning\n\n"+warning))
        self.assertLessEqual(len(output),6000)
        self.assertEqual(office.job_of(ASK,job).view()["output"],output)

    def test_coding_tool_receives_complete_json(self):
        delivery.begin(N(message_id=ASK["message_id"],text="",source=N(**ASK)))
        call={"id":"c1","type":"function","function":{"name":"lab_shell","arguments":'{"command":"python a.py"}'}}
        answers=[{"role":"assistant","content":None,"tool_calls":[call]},{"role":"assistant","content":delivery.sealed("失谐有误",["b.png"])}]
        sent=[]
        def post(path,body,*args):
            if path=="live":return {"chat":""}
            sent.append(body["messages"][-1]["content"]);return {"choices":[{"message":answers[len(sent)-1]}]}
        extra={"timed_out":False,"files":["a.csv","b.png"]}
        with patch.object(research,"run",return_value=json.dumps({"output":self.TEXT,"status":1,**extra})),patch.object(research,"post",post):
            result=json.loads(research.delegate({"agent":"codex","task":"计算"}))
        self.assertEqual((result["result"],result["exit_codes"],result["files"]),("失谐有误",[1],["b.png","a.csv"]))
        seen=json.loads(sent[1])
        self.check(seen.pop("output"),16000)
        self.assertEqual(seen,{"status":1,**extra})


if __name__=="__main__":unittest.main(verbosity=2)
