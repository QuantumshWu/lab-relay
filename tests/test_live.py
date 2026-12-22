"""Consent to PowerShell, messages sent while a task runs, long output. No model, account, network or container."""
import asyncio
import importlib.util
import json
import os
from pathlib import Path
import re
import sys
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


# What the author of a running task writes, and what that does to the task.
PHRASES="""
stop: 停止|停止当前任务|停止计算|取消|取消这个任务吧|终止任务|暂停|别算了|不用算了|stop|Cancel.|停|停。|停吧|停一下|停一下吧
stop: 停下来|先停|先停一下！|快停|中止|中止任务|别做了|别做了吧|不用做了|别跑了|算了|算了吧|stop it|停～|停，别做了。
ack: 谢谢|谢谢！|非常感谢|好的|好|好的，谢谢|收到|收到，谢谢～|嗯|嗯嗯|哦，知道了|ok|OK.|辛苦了|明白了|thanks|Thank you!|👍|👍🏻|谢谢老师
queue: 另外一个任务，帮我算一下|新任务：查一下为什么激光这么慢|新问题：什么是磁光阱|顺便帮我查一下|帮我查一下 Rb87 的寿命|请计算 1+1
queue: 另一个任务：查一下 Rb87 的寿命|另一个任务，帮我画能级图|另一个任务：为什么激光这么慢才锁住
ask: 什么是磁光阱？|为什么用 RK4？|结果可信吗？|是否考虑了衰减|停在哪一步了？|好了吗|嗯？|感谢信怎么写|780 nm 和 795 nm 有什么区别？
ask: 780nm和795nm有什么区别？|为什么用 780 nm 而不是 795 nm？|100 kHz 的拉比频率算大吗？|100 us 够吗？|780 nm 激光是否需要稳频|How long is a pi pulse at 1 MHz?
status: 现在到哪了？|进度怎么样了？|还要多久？|怎么这么慢|问题在哪，你说话|卡在哪里了，为什么花了这么长时间|另一个任务怎么样了
package: 是在装 QuTiP 吗？|不是，你要装quitp了？
amend: 改成 88 kHz|失谐 2 MHz|use 88 kHz|波长不是 780 nm，是 795 nm|能改成 88 kHz 吗？|能改成88kHz吗？|失谐2MHz好吗？|可以用 88 kHz 吗？|能不能按 10 us 算？|失谐 2 MHz 好吗？
amend: could you change it to 88 kHz?|补充，图改用黑白|不要网格|先别画图|图例放大一点|结果不对|继续|画一张 Rb87 的能级图
amend: 停在 88 kHz|停止条件改成 1e-6|取消图例|算了一下大概是 3|好的，继续|好的，颜色改成红色|谢谢，再加一张图|收到，失谐改成 2 MHz|好慢|可以|确认
"""


class FollowUps(unittest.IsolatedAsyncioTestCase):
    def test_phrases(self):
        for line in PHRASES.strip().split("\n"):
            kind,_,texts=line.partition(": ")
            for text in texts.split("|"):
                with self.subTest(text):self.assertEqual(live.intent(text),kind)

    def test_a_long_message_is_read_at_once(self):
        start=time.monotonic()
        for head,part in (("停止","吧"),("停止","这个任务"),("停","了"),("停","～"),("","嗯"),("","好的"),("","谢谢"),("","了解"),("请","先")):
            self.assertEqual(live.intent((head+part*2500)[:4999]+"x"),"amend")
        self.assertLess(time.monotonic()-start,2)

    async def follow(self,text,**state):
        ctx={**ASK,"message_id":"om_"+str(time.monotonic_ns())}
        turn=delivery.Turn("oc_lab","om_ask","ou_admin","正在计算…",{},question="算一下",**state)
        adapter=N(send=AsyncMock(return_value=N(success=True)))
        with patch.object(live,"active",return_value=turn),patch.object(live,"control",return_value={"rev":1}) as control,\
                patch.object(live,"ask_side",AsyncMock()) as side,patch.object(delivery,"status",AsyncMock()) as status:
            taken=await live.follow(adapter,N(text=text,message_id=ctx["message_id"],source=N(thread_id=None)),"s")
            await asyncio.sleep(0)
        return taken,turn,[c.args[1] for c in control.call_args_list],side.called or status.called or adapter.send.called

    async def test_thanks_changes_nothing_and_stop_stops(self):
        for text in ("谢谢","好的，收到"):
            for state in ({},{"cancelled":True}):
                taken,turn,calls,visible=await self.follow(text,**state)
                self.assertEqual((taken,calls,visible,turn.question,turn.revision),(True,[],False,"算一下",0))
        for text in ("停一下","取消 当前任务","取消\u3000当前任务"):
            taken,turn,calls,visible=await self.follow(text)
            with self.subTest(text):self.assertEqual((taken,calls,visible,turn.cancelled),(True,["stop"],True,True))
        # A new task and an answer to a confirmation go on to the gateway. An input method may type another space.
        for text in ("另一个任务：查文献","确认 3fa9c1d2","确认\u30003fa9c1d2","取消\n3fa9c1d2"):
            with self.subTest(text):self.assertEqual((await self.follow(text))[::2],(False,[]))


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
            answer={"status":1,"output":"step 1\n","truncated":cut}
            with patch.object(plugin,"socket",worker),patch.object(research,"post",return_value=answer) as post:
                reply=plugin.on_admitted(platform="feishu",text="!run python a.py",source=ASK)["reply"]
            post.assert_called_once()
            self.assertEqual(reply,"退出码 1\nstep 1\n"+("\n（输出超过 64 KB，后面的部分没有保留。可将完整结果写入工作文件。）" if cut else ""))

    def test_background_task(self):
        warning="一次最多交付 8 份文件，请合并其余文件。"
        with self.job(artifact_warning=warning),patch.object(office,"execute") as send,patch.object(office.threading,"Thread",lambda target,daemon:N(start=target)):
            job=office._background({"command":"python a.py"},ASK)["started"]
        head,_,output=send.call_args.args[0]["text"].partition("\n")
        self.assertIn("失败 · 退出码 1",head)
        self.assertTrue(output.endswith("\n"+warning))
        output=output.removesuffix("\n"+warning)
        self.check(output,6000)
        self.assertEqual(office._job_status(ASK,job)["output"],output)

    def test_coding_tool_receives_complete_json(self):
        delivery.begin(N(message_id=ASK["message_id"],text="",source=N(**ASK)))
        call={"id":"c1","type":"function","function":{"name":"lab_shell","arguments":'{"command":"python a.py"}'}}
        answers=[{"role":"assistant","content":None,"tool_calls":[call]},{"role":"assistant","content":"失谐有误"}]
        sent=[]
        def post(path,body,*args):
            sent.append(body["messages"][-1]["content"]);return {"choices":[{"message":answers[len(sent)-1]}]}
        extra={"timed_out":False,"delivery":{"staged":["a.csv"],"errors":[],"note":"已暂存"}}
        with patch.object(research,"run",return_value=json.dumps({"output":self.TEXT,"status":1,**extra})),patch.object(research,"post",post):
            result=json.loads(research.delegate({"agent":"codex","task":"计算"}))
        self.assertEqual((result["result"],result["exit_codes"],result["staged"]),("失谐有误",[1],["a.csv"]))
        seen=json.loads(sent[1])
        self.check(seen.pop("output"),16000)
        self.assertEqual(seen,{"status":1,**extra})


if __name__=="__main__":unittest.main(verbosity=2)
