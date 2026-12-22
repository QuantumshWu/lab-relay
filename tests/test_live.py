"""Consent to PowerShell, messages sent while a task runs, long output. No model, account, network or container."""
import asyncio
import importlib.util
import json
import os
from pathlib import Path
import re
import sys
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
from lab_shell import audience,delivery,feishu_actions as office,live,research

ASK={"platform":"feishu","user_id":"ou_admin","user_name":"林","chat_id":"oc_lab","chat_type":"group","thread_id":"omt_a","message_id":"om_ask"}
SCRIPT="Get-ChildItem D:\\data -Filter *.h5 |\r\n  Select-Object Name # <at user_id='all'></at> [x](https://example.invalid)"


class HostConsent(unittest.TestCase):
    def setUp(self):
        self.policy={"users":["ou_member"],"groups":[],"operators":["ou_operator"],"admins":["ou_admin","ou_second"],"blocked":[],"sandbox":False}
        office.PENDING.clear();getattr(office,"WINDOW",{}).clear();delivery.TURNS.clear()
        self.addCleanup(delivery.TURNS.clear)
        self.ctx=dict(ASK)
        for p in (patch.dict(os.environ,FEISHU_APP_ID="cli_lab",FEISHU_ALLOWED_USERS="ou_owner",LABTWIN_OWNER_KEY=""),
                  patch.object(audience,"policy",lambda:self.policy),patch.object(office,"identity",lambda:self.ctx)):
            p.start();self.addCleanup(p.stop)
        self.api=patch.object(office,"api",return_value={"message_id":"om_card"}).start()
        self.job=patch.object(research,"post",return_value={"status":0,"output":"done"}).start()
        self.addCleanup(patch.stopall)
        os.environ["LABTWIN_OWNER_KEY"]=plugin.caller({"user_id":"ou_owner"})[0]

    def call(self,command=SCRIPT,tool="host",**who):
        self.ctx={**ASK,**who}
        delivery.TURNS.clear()
        delivery.begin(N(message_id=self.ctx["message_id"],text="",source=N(**self.ctx)))
        field="command" if tool=="host" else "request"
        return json.loads(getattr(research,tool)({field:command}))

    def say(self,word,code,**who):
        return plugin.on_admitted(platform="feishu",text=word+" "+code,source={**ASK,"message_id":"om_answer",**who})

    def shown(self):
        body=self.api.call_args.kwargs["body"]
        text,=json.loads(body["content"])["elements"]
        self.assertEqual((body["msg_type"],text["text"]["tag"]),("interactive","plain_text"))
        return text["text"]["content"]

    def code(self):
        return re.search("回复「确认 ([0-9a-f]{8})」",self.shown())[1]

    def test_gateway_shows_the_exact_command_and_sends_nothing(self):
        result=self.call()
        self.job.assert_not_called()
        self.assertEqual(self.api.call_args.args,("POST","im/v1/messages/om_ask/reply"))
        text=self.shown()
        self.assertIn("以下 PowerShell：\n\n"+SCRIPT.replace("\r\n","\n")+"\n\n回复「确认 ",text)
        self.assertIn("群里需 @ 机器人",text)
        # The model learns that it has to wait, not the code.
        self.assertTrue(result["waiting_for_user"])
        self.assertNotIn(self.code(),json.dumps(result))
        self.call()
        self.assertEqual(self.api.call_count,1)
        self.call(message_id="om_later")
        self.assertEqual((self.api.call_count,self.api.call_args.args[1]),(2,"im/v1/messages/om_later/reply"))
        self.call("Get-Date\rRemove-Item x",chat_type="p2p",chat_id="oc_private")
        self.assertIn("Get-Date\nRemove-Item x",self.shown())
        self.assertNotIn("群里",self.shown())
        self.job.assert_not_called()

    def test_only_the_author_in_the_same_place_opens_the_window(self):
        foreign={"action":"handled","reply":"该确认已过期或不属于当前用户和会话。"}
        self.call();code=self.code()
        for who in ({"user_id":"ou_second"},{"chat_id":"oc_other"},{"thread_id":"omt_b"},{"thread_id":""},{"is_bot":True}):
            with self.subTest(who):self.assertEqual(self.say("确认",code,**who),foreign)
        self.assertEqual(self.say("确认","0"*8),foreign)
        self.assertTrue(self.call()["waiting_for_user"])
        self.job.assert_not_called()
        # The message reaches the model, which repeats the call. The confirmation itself runs nothing.
        self.assertIsNone(self.say("确认",code))
        self.job.assert_not_called()
        self.assertEqual(self.say("确认",code),foreign)
        for command in (SCRIPT,"Get-Date"):self.assertEqual(self.call(command,message_id="om_answer")["output"],"done")
        sent=[c.args[1] for c in self.job.call_args_list]
        self.assertEqual([(s["target"],s["command"]) for s in sent],[("windows",SCRIPT),("windows","Get-Date")])
        self.assertEqual(self.api.call_count,1)
        for who in ({"user_id":"ou_second"},{"chat_id":"oc_other"},{"thread_id":"omt_b"}):
            with self.subTest(who):self.assertTrue(self.call(message_id="om_more",**who)["waiting_for_user"])
        self.assertEqual(self.job.call_count,2)

    def test_code_and_window_expire(self):
        now=time.monotonic()
        def at(seconds):return patch.object(time,"monotonic",return_value=now+seconds)
        with at(0):self.call()
        code=self.code()
        with at(601):
            self.assertIn("已过期",self.say("确认",code)["reply"])
            self.call()
        self.assertEqual(self.api.call_count,2)
        with at(602):self.assertIsNone(self.say("确认",self.code()))
        with at(2400):self.assertEqual(self.call()["output"],"done")
        with at(2403):self.assertTrue(self.call()["waiting_for_user"])
        self.assertEqual((self.api.call_count,self.job.call_count),(3,1))
        self.assertEqual(self.say("取消",self.code()),{"action":"handled","reply":"已取消。"})
        self.assertFalse(office.PENDING)

    def test_nothing_is_run_or_left_open_without_a_complete_post(self):
        self.api.side_effect=office.Problem("飞书请求中断。")
        self.assertEqual(self.call()["error"],"命令没有执行，也未能发给本人确认。飞书请求中断。")
        self.api.reset_mock(side_effect=True)
        for bad in ("#"*3501,"Get-Date \u202etxt.exe","Get-Date\x1b[8m; hidden","Get\u200b-Date"):
            with self.subTest(bad[:20]):self.assertIn("无法完整展示",self.call(bad)["error"])
        self.api.assert_not_called()
        self.job.assert_not_called()
        self.assertFalse(office.PENDING)

    def test_the_host_still_refuses_and_programs_are_not_asked_about(self):
        self.assertEqual(self.call('{"op":"list"}',"instrument")["output"],"done")
        for who in ("ou_operator","ou_member"):self.assertEqual(self.call(user_id=who)["output"],"done")
        self.policy["sandbox"]=True
        self.assertEqual(self.call()["output"],"done")
        self.api.assert_not_called()
        self.assertEqual([c.args[1]["target"] for c in self.job.call_args_list],["instrument"]+["windows"]*3)
        # The owner is asked as well, and so is everybody while the policy cannot be read.
        self.policy["sandbox"]=False
        self.assertTrue(self.call(user_id="ou_owner")["waiting_for_user"])
        self.policy={}
        self.assertTrue(self.call(user_id="ou_owner",thread_id="omt_c")["waiting_for_user"])
        self.assertEqual(self.job.call_count,4)


class Added(unittest.IsolatedAsyncioTestCase):
    """Whatever is written during a task reaches the model or gets an answer of its own. No wording decides about it."""
    def setUp(self):
        delivery.TURNS.clear();office.JOBS.clear()
        self.addCleanup(delivery.TURNS.clear);self.addCleanup(office.JOBS.clear)
        self.state={"step":{},"say":"","said":0}
        for p in (patch.dict(os.environ,FEISHU_APP_ID="cli_lab"),patch.object(office,"authorized",return_value=True),patch.object(office,"identity",return_value=ASK),
                  patch.object(live,"control",side_effect=lambda turn,op="status":self.ops.append(op) or self.state),
                  patch.dict(sys.modules,{"agent":N(),"agent.prompt_builder":N(steer_user_row=lambda text:{"role":"user","content":text})})):
            p.start();self.addCleanup(p.stop)
        self.ops=[]
        self.bot=N(_event_session_key=lambda e:"s",_mentions_self=lambda raw:"@" in raw.content,_handle_message_with_guards=AsyncMock())
        self.agent=N(_model_request_active=N(is_set=lambda:True),redirect=MagicMock(return_value=True))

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
        """The next question to the model."""
        request={"messages":[{"role":"user","content":"算一下"}],"api_messages":[{}]}
        live.hand_over(turn,self.agent,request)
        return request["messages"][1:]

    async def test_any_wording_reaches_the_running_answer_once_under_a_number(self):
        runs,waits=self.turn("om_1"),self.turn("om_2",began=False,waits=True)
        said=["发图","谢谢","为什么用 RK4？","另一个任务：查文献","先别画了，改成 88 kHz","停在 88 kHz"]
        for text in said:self.assertTrue((await self.write(text))[0])
        self.assertEqual((waits.added,runs.buried,len({m.n for m in runs.added})),([],True,len(said)))
        row,=self.step(runs)
        self.assertEqual(re.findall('<added n="(\\d+)">\n(.*?)\n</added>',row["content"]),[(str(m.n),t) for m,t in zip(runs.added,said)])
        self.assertEqual(self.step(runs),[])
        with patch.object(sys,"path",[str(POLICY),*sys.path]):import provider
        self.assertEqual(provider.asked([{"role":"user","content":"算一下"},row]),"\n".join(["算一下",*said]))
        cut='[Context from the interrupted assistant response]\nx\n\n<added n="1">\n甲\n</added>\n\n[Additional user correction]\n<added n="2">\n乙\n</added>'
        self.assertEqual(provider.asked([{"role":"user","content":"算一下"},{"role":"user","content":cut}]),"算一下\n甲\n乙")
        # The same message twice, another person, another chat, and commands.
        self.assertTrue((await self.write("发图",runs.added[0].event.message_id))[0])
        self.assertEqual(len(runs.added),len(said))
        for text,who in (("发图",{"user_id":"ou_second"}),("发图",{"chat_id":"oc_other"}),("/new",{}),("!run ls",{}),("确认 3fa9c1d2",{}),("取消\n3fa9c1d2",{})):
            with self.subTest(text,**who):self.assertFalse((await self.write(text,**who))[0])
        runs.finishing=waits.finishing=True
        self.assertFalse((await self.write("发图"))[0])

    async def test_the_model_starts_again_only_before_it_has_written_anything(self):
        turn=self.turn();self.step(turn)
        await self.write("改成 88 kHz")
        self.agent.redirect.assert_called_once()
        self.assertTrue(turn.added[0].seen and turn.reacts)
        for state,answer,asking,seen in (({"action":"shell"},True,True,False),({},False,True,False),({},True,False,False)):
            self.state={"step":state,"say":"","said":0};self.agent.redirect.return_value=answer;self.agent._model_request_active=N(is_set=lambda:asking)
            await self.write("再加一张")
            self.assertEqual(turn.added[-1].seen,seen)
        self.assertEqual(self.step(turn)[0]["content"].count("再加一张"),3)

    async def test_the_stop_command_ends_all_of_it(self):
        runs,waits=self.turn("om_1"),self.turn("om_2",began=False,waits=True)
        taken,event=await self.write("停！")
        self.assertTrue(taken and runs.cancelled and waits.cancelled and self.ops.count("stop")==2)
        self.assertEqual((runs.at,runs.added),(event.message_id,[]))
        for text in ("停止。","STOP","@_user_1 停"):self.assertTrue(live.stops(text) or "@" in text)
        for text in ("停在 88 kHz","停止条件改成 1e-6","先停一下看看结果"):self.assertFalse(live.stops(text))

    async def test_the_reply_to_new_words_stays_above_the_card(self):
        turn=self.turn(card_id="om_card");self.state={"step":{},"say":"我先算能级。","said":1}
        self.assertEqual(live.view(turn,self.state).split("\n\n")[0],"我先算能级。")
        await self.write("为什么用 RK4？")
        self.assertIn("已收到新消息",live.view(turn,self.state))
        self.step(turn)
        self.assertNotIn("我先算能级",live.view(turn,self.state))  # It was no reply to that.
        self.state={"step":{"action":"shell","lines":7},"say":"RK4 误差小，我继续算。","said":1}
        self.assertEqual(live.view(turn,self.state).split(" · ")[0],"RK4 误差小，我继续算。\n\n正在写脚本，已写 5 行…")
        self.state={"step":{},"say":"RK4 误差小，我继续算。","said":2}
        with patch.object(delivery,"patch_card",AsyncMock(return_value=N(success=True))) as fixed:
            await delivery.react(self.bot,turn,"RK4 误差小，我继续算。")
        self.assertEqual((fixed.await_args.args[2]["elements"][0]["content"],turn.card_id,turn.reacts),("RK4 误差小，我继续算。","",False))
        self.assertNotIn("RK4",live.view(turn,self.state))

    async def test_nothing_that_runs_blocks_the_conversation(self):
        gate=threading.Event();ran=[]
        def slow(args,**more):
            ran.append(args);gate.wait(5);return json.dumps({"status":0,"output":"done","files":["a.png"]})
        tool=live.patient("lab_shell",slow)
        def call():return asyncio.to_thread(lambda:json.loads(tool({"command":"x"})))
        def wait(task):return asyncio.to_thread(live.ask_job,"wait",ASK,task)
        self.agent._model_request_active=N(is_set=lambda:False)  # A tool is at work.
        turn=self.turn();self.step(turn)
        first=asyncio.create_task(call())
        await asyncio.sleep(.1)
        await self.write("加一条曲线")
        task=(await asyncio.wait_for(first,2))["running"]
        held=(await call())["held"]  # Decided before the words were read.
        self.assertEqual(len(ran),1)
        self.step(turn)
        self.assertEqual([j["state"] for j in office.jobs(ASK)["jobs"]],["运行中","待运行"])
        gate.set()
        self.assertEqual((await wait(task))["files"],["a.png"])
        self.assertEqual(((await wait(held))["output"],len(ran)),("done",2))
        self.assertEqual(office.jobs(ASK)["jobs"],[])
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
        answers=[{"role":"assistant","content":None,"tool_calls":[call]},{"role":"assistant","content":delivery.sealed("失谐有误",["b.png"],[])}]
        sent=[]
        def post(path,body,*args):
            sent.append(body["messages"][-1]["content"]);return {"choices":[{"message":answers[len(sent)-1]}]}
        extra={"timed_out":False,"files":["a.csv","b.png"]}
        with patch.object(research,"run",return_value=json.dumps({"output":self.TEXT,"status":1,**extra})),patch.object(research,"post",post):
            result=json.loads(research.delegate({"agent":"codex","task":"计算"}))
        self.assertEqual((result["result"],result["exit_codes"],result["files"]),("失谐有误",[1],["b.png","a.csv"]))
        seen=json.loads(sent[1])
        self.check(seen.pop("output"),16000)
        self.assertEqual(seen,{"status":1,**extra})


if __name__=="__main__":unittest.main(verbosity=2)
