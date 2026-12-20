"""Reply lifecycle, identity, payloads and model fallback. No external service."""
import asyncio
import io
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import AsyncMock,patch
from types import SimpleNamespace as N

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"assets/runtime/policy"))
import delivery as d
import provider as p
import feishu_link as link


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


async def key(adapter,item):
    item.key="img_"+item.name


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

    def test_report_has_a_longer_budget_and_vector_plot_is_enough(self):
        body={"tools":[{"function":{"name":n}} for n in ("lab_shell","lab_feishu","lab_report")],
              "messages":[{"role":"user","content":"生成带曲线的 PDF"}]}
        self.assertTrue(p.convert(body)["long_turn"])
        req=p.convert(body)
        self.assertFalse(p.needs_plot(req,{"action":"answer","value":"已完成"},("绘制曲线",{"报告.pdf"},set())))
        with patch.object(p,"exchange",return_value={"action":"error","message":"本机助手等待超时。"}) as call:
            msg,status=p.completion(body)
            self.assertEqual(status,"stop")
            self.assertIn("超时",msg["content"])
            self.assertEqual(call.call_count,1)
        body["messages"]=[{"role":"user","content":"你好"}]
        self.assertFalse(p.convert(body)["long_turn"])

    async def asyncSetUp(self):
        d.TURNS.clear()
        self.e=event()
        self.t=d.begin(self.e)
        self.ctx=context(self.e)
        self.normal=AsyncMock(return_value=success("normal"))
        self.bot=object()

    async def asyncTearDown(self):
        d.TURNS.clear()

    async def test_text_only_no_extra_send_or_artifact(self):
        done=asyncio.get_running_loop().create_future()
        with patch.object(d,"create_card",new_callable=AsyncMock) as send:
            task=asyncio.create_task(link.progress(self.bot,self.e,done,.1,.05))
            await asyncio.sleep(.002)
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
            task=asyncio.create_task(link.progress(self.bot,self.e,done,.001,.001))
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

    async def test_identity_dedup_corrupt_files_and_late_delivery(self):
        other=event('incoming2','someone')
        t=d.begin(other)
        self.assertIsNot(t,self.t)
        self.assertIsNone(d.find({**self.ctx,"user_id":"someone"}))
        self.assertIsNone(d.find({**self.ctx,"chat_id":"other"}))
        out=d.attach(self.ctx,["a.png","b.png"],lambda _:image_bytes())
        self.assertFalse(out["errors"])
        self.assertEqual(len(self.t.items),1)
        self.assertFalse(t.items)
        for path in ["../key.txt","/etc/file.txt","/workspace/.home/key.md","/workspace/../key.txt","C:\\Users\\x.txt","/workspace/a.png.exe"]:
            with self.assertRaises(ValueError):d.accept_file(path)
        self.assertTrue(d.attach(self.ctx,["garbage.png"],lambda _:b"no")["errors"])
        await d.finish(self.bot,self.e,"CANCELLED")
        self.assertIn("error",d.attach(self.ctx,["a.png"],lambda _:image_bytes()))
        again=d.begin(self.e)
        await d.finish(self.bot,self.e,"CANCELLED",expected=self.t)
        self.assertIs(d.find(self.ctx),again)
        self.assertIs(d.find(context(other)),t)

    async def test_image_only_no_progress_one_card(self):
        d.attach(self.ctx,["plot.png"],lambda _:image_bytes())
        with patch.object(d,"upload",side_effect=key),patch.object(d,"create_card",return_value=success()) as send:
            await d.deliver(self.bot,self.t,"图如下\nMEDIA： /workspace/plot.png",self.normal)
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
        d.attach(self.ctx,["plot.png"],lambda _:image_bytes())
        self.t.card_id="progress"
        with patch.object(d,"upload",side_effect=ValueError()),patch.object(d,"patch_card",return_value=success()) as edit:
            await d.deliver(self.bot,self.t,"无耗散模型",self.normal)
            text=edit.await_args.args[-1]["elements"][0]["content"]
            self.assertIn("上传失败",text)
            self.assertIn("无耗散",text)
            self.normal.assert_not_called()

    async def test_card_rejected_keeps_picture_in_original_reply_context(self):
        d.attach(self.ctx,["plot.png"],lambda _:image_bytes())
        self.t.card_id="progress"
        async def sent(bot,turn,item):
            self.assertEqual(turn.mid,self.e.message_id)
            self.assertEqual(turn.metadata["thread_id"],"topic")
            item.sent=True
        with patch.object(d,"upload",side_effect=key),patch.object(d,"patch_card",return_value=N(success=False)),patch.object(d,"send_key",side_effect=sent) as media:
            await d.deliver(self.bot,self.t,"文字",self.normal)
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
        async def sent(bot,turn,item):
            self.assertEqual(item.data.decode(),text.strip())
            item.sent=True
        with patch.object(d,"patch_card",return_value=success()) as edit,patch.object(d,"upload",side_effect=key),patch.object(d,"send_key",side_effect=sent) as doc:
            await d.deliver(self.bot,self.t,text,self.normal)
            doc.assert_awaited_once()
            self.assertLess(len(json.dumps(edit.await_args.args[2],ensure_ascii=False).encode()),22000)
            self.normal.assert_not_called()


class VisualRequests(unittest.TestCase):
    def req(self,question):
        return dict(messages=[dict(role="user",content=question)],
             tools=[dict(function=dict(name=n,description="available")) for n in ("lab_shell","lab_feishu")])

    def test_fullwidth_media_resolves_exactly_once(self):
        for link in ["MEDIA： /workspace/rabi_demo/rabi_oscillations.png","MEDIA: /workspace/rabi_demo/rabi_oscillations.png","![图](/workspace/rabi_demo/rabi_oscillations.png)"]:
            req=self.req("图呢")
            with patch.object(p,"exchange",return_value={"action":"answer","value":"π 脉冲 5 μs\n"+link}):
                message,finish=p.completion(req)
                self.assertEqual(finish,"tool_calls")
                op=json.loads(json.loads(message["tool_calls"][0]["function"]["arguments"])["request"])
                self.assertEqual(op,{"op":"attach","files":["/workspace/rabi_demo/rabi_oscillations.png"]})
                req["messages"].extend([message,dict(role="tool",content=json.dumps({"staged":["rabi_oscillations.png"]}))])
                msg,end=p.completion(req)
                self.assertEqual((end,msg["content"]),("stop","π 脉冲 5 μs"))
                req["messages"][-1]["content"]='{"error":"cannot read"}'
                msg,end=p.completion(req)
                self.assertEqual(end,"stop")

    def test_non_output_and_unapproved_paths_do_not_trigger_file_calls(self):
        for line in ["/workspace/example.py","MEDIA： /etc/auth.txt","MEDIA: /workspace/../root/a.png","C:\\Windows\\invalid.png"]:
            with patch.object(p,"exchange",return_value={"action":"answer","value":line}):
                message,finish=p.completion(self.req("工作路径举例"))
                self.assertEqual(finish,"stop")

    def test_requested_plot_correction_is_bounded(self):
        answer={"action":"answer","value":"周期为 10 微秒。"}
        with patch.object(p,"exchange",return_value=dict(answer)) as model:
            message,end=p.completion(self.req("算一个二能级系统拉比给我看？"))
            self.assertEqual(end,"stop")
            self.assertIn("未能生成",message["content"])
            self.assertEqual(model.call_count,2)
        for q in ["不要画图，只给算法","写出方程","plot, code only"]:
            with patch.object(p,"exchange",return_value=dict(answer)) as model:
                self.assertEqual(p.completion(self.req(q))[1],"stop")
                model.assert_called_once()
        with patch.object(p,"exchange",side_effect=[dict(answer),{"action":"shell","value":"python plot.py"}]):
            msg,end=p.completion(self.req("请作图"))
            self.assertEqual((end,msg["tool_calls"][0]["function"]["name"]),("tool_calls","lab_shell"))

    def test_previous_turn_cannot_claim_this_figure(self):
        r=self.req("给我画图")
        r["messages"].insert(0,dict(role="tool",content='{"delivery":{"staged":["old.png"]}}'))
        with patch.object(p,"exchange",return_value={"action":"answer","value":"已完成"}) as m:
            p.completion(r);self.assertEqual(m.call_count,2)
        r["messages"].append(dict(role="tool",content='{"delivery":{"staged":["new.png"]}}'))
        with patch.object(p,"exchange",return_value={"action":"answer","value":"已完成"}) as m:
            p.completion(r);m.assert_called_once()


if __name__=="__main__":
    unittest.main(verbosity=2)
