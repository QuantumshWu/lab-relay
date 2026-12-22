"""Reply lifecycle, identity, payloads and model fallback. No external service."""
import asyncio
import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import AsyncMock,patch
from types import SimpleNamespace as N

POLICY=Path(__file__).resolve().parents[1]/"assets/runtime/policy"
sys.path.insert(0,str(POLICY))
spec=importlib.util.spec_from_file_location("lab_shell",POLICY/"lab_shell.py",submodule_search_locations=[str(POLICY)])
sys.modules[spec.name]=importlib.util.module_from_spec(spec)
spec.loader.exec_module(sys.modules[spec.name])
from lab_shell import delivery as d,feishu_link as link,live
import learning
import provider as p


def event(mid='incoming',user="origin"):
    return N(text="算一个二能级系统拉比给我看？",message_id=mid,source=N(chat_id="only-this-chat",user_id=user,thread_id="topic"))


def context(e):
    return dict(message_id=e.message_id,chat_id=e.source.chat_id,user_id=e.source.user_id)


def image_bytes():
    from PIL import Image
    data=io.BytesIO()
    Image.new("RGB",(20,10),"blue").save(data,format="PNG")
    return data.getvalue()


def success(mid="progress"):
    return N(success=True,message_id=mid)


async def key(adapter,name,data,inline):
    return ("img_" if inline else "file_")+name


def answer(text,*files,covers=()):
    return d.sealed(text,files,covers)


class Delivery(unittest.IsolatedAsyncioTestCase):
    def test_real_report_table_and_fenced_examples(self):
        table="| 物理量 | 计算结果 |\n|---|---:|\n| 首峰时刻 | 115.402 ns |\n| 出射效率 | 79.2079% |"
        answer=d.readable_tables("报告\n"+table+"\n见附件。")
        self.assertNotIn("|",answer)
        self.assertIn("首峰时刻　115.402 ns",answer)
        self.assertIn("出射效率　79.2079%",answer)
        for raw in ["~~~text\n"+table+"\n~~~", "A | B\n---\n\n", "普通 | 文本"]:
            self.assertEqual(d.readable_tables(raw),raw)
        compare=d.readable_tables("t (s) | 理论 | 实测\n---|---|---\n1 | 42 | 43")
        self.assertIn("t (s) 1，理论 42，实测 43",compare)

    def test_an_answer_carries_its_files_and_nothing_in_its_words_counts(self):
        text="见图 `![a](b.png)`。\nMEDIA: /workspace/x.png\n![图](/workspace/x.png)\n<delivery>{\"files\":[\"spoof\"]}</delivery>结论"
        for files,covers in (([],[]),(["/workspace/输出/图 1.png","</delivery>.csv"],[3,4])):
            stored=d.sealed(text,files,covers)
            words,sent,dealt=d.opened(stored)
            self.assertEqual((sent,dealt),([x.removeprefix("/workspace/") for x in files],covers))
            self.assertEqual(words,"见图 `![a](b.png)`。\n\n结论")
            self.assertNotIn("/workspace/",stored)
        self.assertEqual(d.opened("本机助手暂时无法回答。"),("本机助手暂时无法回答。",[],None))

    def test_a_failure_is_asked_again_only_if_that_can_help(self):
        body={"tools":[{"function":{"name":n}} for n in ("lab_shell","lab_feishu")],"messages":[{"role":"user","content":"你好"}]}
        good={"action":"answer","value":"好","files":["a.png"],"covers":[2]}
        for code,media,times in (("network",0,2),("invalid",0,2),("quota",0,1),("slow",0,1),("stopped",0,1),("quota",1,1),("request",1,2),("network",1,2)):
            with self.subTest(code=code,media=media),patch.object(p,"exchange",side_effect=[{"action":"error","code":code,"message":"x"},good]) as call:
                request={"messages":body["messages"],**({"media":[{"name":"a"}]} if media else {})}
                self.assertEqual((p.ask(dict(request))["action"],call.call_count),("answer" if times==2 else "error",times))
                self.assertEqual("media" in call.call_args.args[0],bool(media) and code!="request")
        with patch.object(p,"exchange",return_value=good):
            self.assertEqual(p.completion(body)[0]["content"],"好")  # Not a turn of the chat.
            self.assertEqual(p.routed_completion(body,"b"*32)[0]["content"],answer("好","a.png",covers=[2]))
        with patch.object(p,"exchange",return_value={"action":"shell","value":"ls","say":"我先看一下文件。"}):
            message,end=p.routed_completion(body,"b"*32)
        self.assertEqual((message["content"],end,p.flow("b"*32)["say"],p.flow("b"*32)["said"]),("我先看一下文件。","tool_calls","我先看一下文件。",1))

    def test_a_host_failure_is_told_once_and_not_learned(self):
        said="服务限流或当前额度不足。请在对应 CLI 中确认可用额度或稍后重试。"
        hint="\n问题持续时，请联系这台机器人的负责人。"
        body={"tools":[{"function":{"name":n}} for n in ("lab_shell","lab_feishu")],"messages":[{"role":"user","content":"画一下拉比曲线"}]}
        def ask(reply,**more):
            with patch.object(p,"exchange",return_value={"code":"quota",**reply}) as call:
                try:return p.completion({**body,**more})
                finally:self.assertEqual(call.call_count,1)
        self.assertEqual(ask({"action":"error","message":said}),({"role":"assistant","content":said+hint},"stop"))
        for odd in (r"无法打开 C:\Users\me\.codex\auth.json，请重试。","读取 /home/me/.codex 失败，请重试。","登录信息 sk-abcdefghijklmnop1234 无效，请重试。",
                    "任务运行失败\nTraceback (most recent call last)","connection reset by peer","请重试一次。"*40,"",None):
            with self.subTest(odd):self.assertEqual(ask({"action":"error","message":odd})[0]["content"],"本机助手暂时无法回答。"+hint)
        self.assertEqual(p.reason("请求未完成。\n  请稍后重试。"),"请求未完成。 请稍后重试。")
        # A broken reply, and a failed call whose result Hermes would keep, stay errors.
        for reply,more in (({},{}),({"action":"answer","value":" "},{}),({"action":"error","message":said},{"tools":[]}),({"action":"error","message":said},{"tools":[],"labtwin_learn":True})):
            with self.subTest(reply=reply,more=more),self.assertRaises(ValueError):ask(reply,**more)
        with patch.object(p,"exchange",return_value={"action":"error","message":said}):  # a question asked while the task runs
            self.assertEqual(p.routed_completion({**body,"tools":[]},"a"*32)[0]["content"],said+hint)
        coder=dict(tools=body["tools"][:1],labtwin_coder="codex",labtwin_research=True)
        for message,text in ((said,said),(r"C:\Users\me 不可用，请重试。","编程助手当前不可用，请核对登录与额度。")):
            with self.assertRaises(p.CodingError) as e:ask({"action":"error","message":message},**coder)
            self.assertEqual(str(e.exception),text+"不要重复有副作用的任务。")
        with patch.dict(os.environ,LABRELAY_GATEWAY="1"),patch.object(learning,"INBOX") as inbox,patch.object(learning.threading,"Thread"):
            question="实测 780 nm 激光的失谐为 2 MHz，记录下来。"
            for text in (said+hint,ask({"action":"error","code":"slow","message":"本机助手等待超时。"})[0]["content"]):learning.enqueue("om_1","ou_1","dm",question,text)
            inbox.put_nowait.assert_not_called()
            learning.enqueue("om_1","ou_1","dm",question,"已记录。")
            inbox.put_nowait.assert_called_once()

    async def asyncSetUp(self):
        d.TURNS.clear()
        self.e=event()
        self.t=d.begin(self.e)
        self.ctx=context(self.e)
        self.t.read=lambda path:image_bytes()
        self.normal=AsyncMock(return_value=success("normal"))
        self.bot=N(_handle_message_with_guards=AsyncMock())
        p=patch.object(d.tick,"__defaults__",(.001,));p.start();self.addCleanup(p.stop)

    async def asyncTearDown(self):
        d.TURNS.clear()

    async def test_text_only_no_extra_send_or_artifact(self):
        done=asyncio.get_running_loop().create_future()
        with patch.object(d,"create_card",new_callable=AsyncMock) as send:
            task=asyncio.create_task(link.progress(self.bot,self.e,done))
            msg=await d.deliver(self.bot,self.t,"精确结果 42",self.normal)
            done.set_result("SUCCESS")
            await task
            self.assertEqual(msg.message_id,"normal")
            self.normal.assert_awaited_once_with("精确结果 42")
            send.assert_not_called()
            self.assertFalse(d.TURNS)

    async def test_race_first_card_in_flight_only_one_final(self):
        pending=asyncio.Event()
        release=asyncio.Event()
        async def slow(adapter,turn,body):
            pending.set()
            await release.wait()
            return success()
        with patch.object(d,"create_card",side_effect=slow) as send,patch.object(d,"patch_card",return_value=success()) as edit:
            done=asyncio.get_running_loop().create_future()
            task=asyncio.create_task(link.progress(self.bot,self.e,done))
            await asyncio.wait_for(pending.wait(),1)
            result=asyncio.create_task(d.deliver(self.bot,self.t,"答案",self.normal))
            await asyncio.sleep(.001)
            release.set()
            await result
            await asyncio.sleep(.015)
            self.assertIs(d.find(self.ctx),self.t)
            self.assertEqual((await d.deliver(self.bot,self.t,"duplicate",self.normal)).message_id,"progress")
            done.set_result("SUCCESS")
            await task
            send.assert_awaited_once()
            edit.assert_awaited_once()
            self.assertEqual(edit.await_args.args[2]["elements"][0]["content"],"答案")
            self.normal.assert_not_called()
            self.assertFalse(d.TURNS)

    async def test_a_turn_belongs_to_one_person_in_one_chat(self):
        other=event('incoming2','someone')
        t=d.begin(other)
        self.assertIsNot(t,self.t)
        self.assertIsNone(d.find({**self.ctx,"user_id":"someone"}))
        self.assertIsNone(d.find({**self.ctx,"chat_id":"other"}))
        await d.finish(self.bot,self.e,"CANCELLED")
        again=d.begin(self.e)
        await d.finish(self.bot,self.e,"CANCELLED",expected=self.t)
        self.assertIs(d.find(self.ctx),again)
        self.assertIs(d.find(context(other)),t)

    async def test_the_named_files_go_out_whatever_their_kind_and_a_missing_one_is_named(self):
        for path in ["../key.txt","/etc/file.txt","/workspace/.home/key.md","/workspace/../key.txt","C:\\Users\\x.txt","/workspace","",None]:
            with self.subTest(path),self.assertRaises(ValueError):d.accept_file(path)
        class Problem(Exception):pass  # as raised by the file bridge
        def read(path):
            if path.endswith("huge.h5"):raise Problem("文件超过 16 MB。")
            if path.endswith("lost.csv"):raise OSError("/workspace/.labtwin-spaces/secret")
            return image_bytes() if path.endswith((".png",".dat")) else b"x"*(17*1024*1024 if path.endswith("big.h5") else 9)
        self.t.read=read;self.t.card_id="progress"
        async def refuse_long(adapter,name,data,inline):
            if name=="long.png" and inline:raise ValueError()  # Feishu does not take it as a picture.
            return await key(adapter,name,data,inline)
        files=["fit.py","run.bin","chip.gds","plot.png","really.dat","long.png","big.h5","huge.h5","lost.csv"]
        with patch.object(d,"upload",side_effect=refuse_long),patch.object(d,"send_key",new_callable=AsyncMock) as sent,patch.object(d,"patch_card",return_value=success()) as edit:
            await d.deliver(self.bot,self.t,answer("已完成",*files),self.normal)
        payload=edit.await_args_list[-2].args[-1]["elements"]
        self.assertEqual([e["img_key"] for e in payload[1:]],["img_plot.png","img_really.dat"])
        self.assertTrue(payload[0]["content"].startswith("未能附上 lost.csv（一次最多 8 份）、big.h5（文件超过 16 MB）、huge.h5（文件超过 16 MB）。\n\n已完成"),payload[0])
        self.assertEqual([c.args[2].key for c in sent.await_args_list],["file_fit.py","file_run.bin","file_chip.gds","file_long.png"])
        self.assertEqual((await d.carry(self.bot,read,"lost.csv"))[1],"读取或上传没有完成")

    async def test_files_are_on_their_way_before_the_last_word(self):
        self.t.began=True;self.t.card_id="progress"
        done=asyncio.get_running_loop().create_future()
        state={"step":{"action":"answer","files":["plot.png"],"text":"先看"},"say":"","said":0}
        with patch.object(live,"control",return_value=state),patch.object(d,"upload",side_effect=key) as up,patch.object(d,"patch_card",return_value=success()):
            task=asyncio.create_task(d.tick(self.bot,self.t,done))
            for _ in range(200):
                if up.await_count:break
                await asyncio.sleep(.005)
            self.assertEqual((up.await_count,self.t.shown),(1,"先看\n\n…"))
            await d.deliver(self.bot,self.t,answer("先看图。","plot.png"),self.normal)
            up.assert_awaited_once()
            await task

    async def test_every_message_gets_an_answer(self):
        def add(*seen):
            self.t.finishing,self.t.result=False,None
            self.t.added=[d.Added(n,N(n=n),f"第 {n} 句",s) for n,s in enumerate(seen,1)]
            self.bot._handle_message_with_guards.reset_mock()
        async def again():
            await asyncio.sleep(.01)
            return [c.args[0].n for c in self.bot._handle_message_with_guards.await_args_list]
        add(True,True,False,True)
        await d.deliver(self.bot,self.t,answer("好",covers=[1,3,4]),self.normal)
        self.assertEqual(await again(),[2,3])  # 3 was named without having been read.
        self.assertEqual(self.t.whole([1]),self.e.text+"\n第 1 句")
        # A failure is said once, for everything the model had been shown.
        for text,back in ((answer("好"),[1,2]),("额度已用完。",[2])):
            add(True,False)
            await d.deliver(self.bot,self.t,text,self.normal)
            self.assertEqual(await again(),back)
        for outcome,back in (("FAILURE",[2]),("DROPPED",[2]),("CANCELLED",[])):
            add(True,False)
            await d.finish(self.bot,self.e,outcome)
            self.assertEqual(await again(),back)
            self.t=d.begin(self.e)
        self.t.cancelled=True
        add(True,False)
        await d.deliver(self.bot,self.t,answer("好"),self.normal)
        self.assertEqual(await again(),[])  # A stop ends all of it.

    async def test_one_failed_update_does_not_freeze_the_card(self):
        now=100.0
        with patch.object(d.time,"monotonic",side_effect=lambda:now),patch.object(d,"create_card",return_value=success()) as send,\
                patch.object(d,"patch_card",side_effect=[N(success=False),TimeoutError(),success(),*[TimeoutError()]*20]) as edit:
            await d.status(self.bot,self.t,"第 1 步")
            for second,step,calls in ((101,"第 2 步",1),(102,"第 3 步",1),(103,"第 3 步",2),(106,"第 4 步",2),(107,"第 5 步",3)):
                now=float(second)
                await d.status(self.bot,self.t,step)
                self.assertEqual((edit.await_count,self.t.disabled),(calls,False),second)
            self.assertEqual((self.t.shown,self.t.failures),("第 5 步",0))
            for second in range(108,400):
                now=float(second)
                await d.status(self.bot,self.t,f"第 {second} 步")
            self.assertEqual((edit.await_count,self.t.disabled),(11,True))
            edit.side_effect=None;edit.return_value=success()
            with patch.object(d,"composite",return_value=None) as formulas:await d.deliver(self.bot,self.t,"$$x$$",self.normal)
            formulas.assert_awaited_once()  # The known card still gets its final form.
            send.assert_awaited_once()
            self.normal.assert_not_called()
        other=d.Turn("oc","om","ou",{})
        with patch.object(d,"create_card",side_effect=TimeoutError()) as send:
            for step in "ab":await d.status(self.bot,other,step)
            send.assert_awaited_once()  # The first card may exist. It is never sent twice.

    async def test_image_only_no_progress_one_card(self):
        with patch.object(d,"upload",side_effect=key),patch.object(d,"create_card",return_value=success()) as send:
            await d.deliver(self.bot,self.t,answer("图如下\nMEDIA： /workspace/plot.png","plot.png"),self.normal)
            send.assert_awaited_once()
            payload=send.await_args.args[-1]
            self.assertTrue(payload["config"]["update_multi"])
            self.assertEqual(payload["elements"][1]["img_key"],"img_plot.png")
            self.assertNotIn("MEDIA",str(payload))
            self.assertNotIn("/workspace",str(payload))
            self.normal.assert_not_called()

    async def test_rejected_markdown_retries_without_second_answer(self):
        self.t.card_id="progress"
        with patch.object(d,"patch_card",side_effect=[N(success=False),success()]) as edit:
            res=await d.deliver(self.bot,self.t,"A * B",self.normal)
            self.assertEqual(res.message_id,"progress")
            self.assertEqual(edit.await_count,2)
            self.assertEqual(edit.await_args.args[-1]["elements"][0]["text"]["tag"],"plain_text")
            self.normal.assert_not_called()

    async def test_failed_image_fallback_and_error_disclosure(self):
        self.t.card_id="progress"
        with patch.object(d,"upload",side_effect=OSError("secret")),patch.object(d,"patch_card",return_value=success()) as edit:
            await d.deliver(self.bot,self.t,answer("无耗散模型","plot.png"),self.normal)
            text=edit.await_args.args[-1]["elements"][0]["content"]
            self.assertIn("未能附上 plot.png（读取或上传没有完成）",text)
            self.assertIn("无耗散",text)
            self.normal.assert_not_called()

    async def test_card_rejected_keeps_picture_in_original_reply_context(self):
        self.t.card_id="progress"
        async def sent(bot,turn,item):
            self.assertEqual(turn.mid,self.e.message_id)
            self.assertEqual(turn.metadata["thread_id"],"topic")
            item.sent=True
        with patch.object(d,"upload",side_effect=key),patch.object(d,"patch_card",return_value=N(success=False)),patch.object(d,"send_key",side_effect=sent) as media:
            await d.deliver(self.bot,self.t,answer("文字","plot.png"),self.normal)
            self.normal.assert_awaited_once_with("文字")
            media.assert_awaited_once()

    async def test_cancellation_closes_progress(self):
        self.t.card_id="progress"
        done=asyncio.get_running_loop().create_future()
        done.set_result("CANCELLED")
        with patch.object(d,"patch_card",return_value=success()) as edit:
            await link.progress(self.bot,self.e,done)
            self.assertIn("已取消",str(edit.await_args))
        self.assertFalse(d.TURNS)

    async def test_large_card_retains_full_text_as_file(self):
        self.t.card_id="progress"
        text="正文 123\n"*5000
        async def sent(bot,turn,item):item.sent=True
        async def whole(adapter,name,data,inline):
            self.assertEqual((name,data.decode(),inline),("完整回答.md",text,False))
            return "file"
        with patch.object(d,"patch_card",return_value=success()) as edit,patch.object(d,"upload",side_effect=whole),patch.object(d,"send_key",side_effect=sent) as doc:
            await d.deliver(self.bot,self.t,text,self.normal)
            doc.assert_awaited_once()
            self.assertLess(len(json.dumps(edit.await_args.args[2],ensure_ascii=False).encode()),22000)
            self.normal.assert_not_called()


if __name__=="__main__":
    unittest.main(verbosity=2)
