"""Reply lifecycle, identity, payloads and model fallback. No external service."""
import asyncio
import io
import json
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import AsyncMock,patch
from types import SimpleNamespace as N

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"assets/runtime/policy"))
import delivery as d
import learning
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

    def test_a_host_failure_is_told_once_and_not_learned(self):
        said="服务限流或当前额度不足。请在对应 CLI 中确认可用额度或稍后重试。"
        hint="\n问题持续时，请联系这台机器人的负责人。"
        body={"tools":[{"function":{"name":n}} for n in ("lab_shell","lab_feishu")],"messages":[{"role":"user","content":"画一下拉比曲线"}]}
        def ask(reply,**more):
            with patch.object(p,"exchange",return_value=reply) as call:
                try:return p.completion({**body,**more})
                finally:self.assertEqual(call.call_count,1)  # no plot correction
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
            for answer in (said+hint,ask({"action":"error","message":"本机助手等待超时。"})[0]["content"]):learning.enqueue("om_1","ou_1","dm",question,answer)
            inbox.put_nowait.assert_not_called()
            learning.enqueue("om_1","ou_1","dm",question,"已记录。")
            inbox.put_nowait.assert_called_once()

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

    async def test_requested_files_in_either_word_order(self):
        for text in ("把脚本发我","把脚本给我","我要代码","代码发我一份","脚本也发一下","把拟合脚本传给我","代码发群里","画图，要代码","代码呢？","把代码发给我","画图并给我代码","源码发我","把 fit.m 发我","fit.py发我","把fit.m发给我","send me the script"):
            with self.subTest(text):self.assertTrue(d.requested_path("a.py",d.requested_files(text)) and d.requested_path("a.m",d.requested_files(text)))
        for text in ("不要代码","画图，不要附代码","脚本要跑多久","代码给出的结果不对","程序发散了","我要改代码","画一下拉比振荡"):
            with self.subTest(text):self.assertFalse(d.requested_path("a.py",d.requested_files(text)))
        for text in ("发一下数据","把原始数据给我","我要数据"):
            with self.subTest(text):self.assertEqual([d.requested_path(p,d.requested_files(text)) for p in ("a.zip","a.csv","a.py")],[True,True,False])
        for text,path in (("!bg bash run.sh","a.zip"),("打个zip给我","a.zip"),("main.tex发我","a.tex")):
            with self.subTest(text):self.assertTrue(d.requested_path(path,d.requested_files(text)))
        for text in ("把脚本发我","数据传我一份"):
            ask={"feishu":True,"messages":[{"role":"user","content":text}]}
            with self.subTest(text):self.assertIn("/workspace/fit.m",p.attachment_turn(ask,{"value":"文件在 `/workspace/fit.m`。"})["function"]["arguments"])

    async def test_a_file_that_stays_behind_is_named_with_the_reason(self):
        for name in ("a.mat","a.h5","a.hdf5","a.tif","a.tiff","a.eps","a.dat","a.log","a.yaml","a.yml"):
            path="/workspace/"+name
            self.assertEqual(str(d.accept_file(name)),path)
            self.assertEqual(p._MEDIA.search("结果见 MEDIA: "+path)[1],path)
        class Problem(Exception):pass  # as raised by the file bridge
        def read(path):
            if path.endswith("huge.h5"):raise Problem("文件超过 16 MB。")
            if path.endswith("lost.csv"):raise OSError("/workspace/.labtwin-spaces/secret")
            return b"x"*(17*1024*1024 if path.endswith("big.h5") else 9)
        out=d.attach(self.ctx,["fit.py","run.bin","big.h5","huge.h5","lost.csv","scan.h5"],read)
        self.assertEqual(out["staged"],["scan.h5"])
        self.assertEqual(out["errors"],["run.bin（文件类型不支持）","big.h5（文件超过 16 MB）","huge.h5（文件超过 16 MB）","lost.csv（无法读取）"])
        self.assertIn("未附上 fit.py，这类文件（源码、压缩包）只在本人要求时发送",out["note"])
        self.assertIn("未能附上 "+"、".join(out["errors"]),out["note"])
        self.assertIn("没有暂存",d.attach(self.ctx,["fit.py"],read)["note"])
        for reply,path in (("把源码发我","a.py"),("把源码发我","a.tex"),("把压缩包发我","a.zip")):  # what the note suggests
            self.assertIn(reply,out["note"]);self.assertTrue(d.requested_path(path,d.requested_files(reply)))
        self.t.card_id="progress"
        with patch.object(d,"upload",side_effect=key),patch.object(d,"send_key",new_callable=AsyncMock),patch.object(d,"patch_card",return_value=success()) as edit:
            await d.deliver(self.bot,self.t,"已完成",self.normal)
        self.assertTrue(edit.await_args_list[0].args[-1]["elements"][0]["content"].startswith("未能附上 big.h5（文件超过 16 MB）、huge.h5（文件超过 16 MB）、lost.csv（无法读取）。\n\n已完成"))
        sent=[]
        async def record(adapter,turn,text,normal):
            sent.append((sorted(turn.items),text));return success()
        target=(asyncio.get_running_loop(),self.bot,"oc","om","ou",{},set())
        with patch.object(d,"deliver",record):
            self.assertTrue(await asyncio.to_thread(d.send_background,target,"任务已完成",["/workspace/fit.py","/workspace/big.h5","/workspace/scan.h5"],read,lambda:True))
        self.assertEqual(sent[0][0],["/workspace/scan.h5"])
        self.assertIn("未附上 fit.py（源码或压缩包，提交任务时没有要求）、big.h5（文件超过 16 MB）。",sent[0][1])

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
        other=d.Turn("oc","om","ou","",{})
        with patch.object(d,"create_card",side_effect=TimeoutError()) as send:
            for step in "ab":await d.status(self.bot,other,step)
            send.assert_awaited_once()  # The first card may exist. It is never sent twice.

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
        for second in (TimeoutError(),{"action":"error","message":"本机助手等待超时。"}):
            with self.subTest(second),patch.object(p,"exchange",side_effect=[dict(answer),second]):
                self.assertEqual(p.completion(self.req("请作图"))[0]["content"],"本次未能生成可发送的图片。\n\n周期为 10 微秒。")

    def test_a_question_about_a_figure_is_not_a_request_for_one(self):
        saved="仅本轮发言人的个人呈现偏好。仅供选择格式，本轮要求优先，不授予操作权限，不引用或共享该记录。"+json.dumps({"绘图":"画图用黑白，线宽 1.5"},ensure_ascii=False)
        for times,questions in ((2,"""画一下|画一下拉比振荡|给我看拉比振荡曲线|plot it|图在哪里？|能画一下拉比振荡吗？|可以给出拟合曲线吗？|计算发射光谱并作图
            算一下吸收光谱，给我看|画个图说明为什么会有边带|给出拉比振荡曲线并解释原因|解释一下拉比振荡并画图|失谐怎么影响布居？给出曲线|怎么没画图|输出吸收光谱|make a histogram of the counts
            做个图|做张拟合曲线图发我|做一张图对比三种失谐|给我一张图呗|补个图，谢谢|发张图谢谢|用这组数据做散点图|做拉比振荡图发我"""),
            (1,"""解释一下这个发射光谱|曲线拟合怎么给初值|发射光谱和吸收光谱有什么区别？|相机输出的图像为什么有条纹？|示波器显示的曲线有毛刺是什么原因？
            做饱和吸收光谱要注意哪些参数？|给出饱和吸收光谱的原理|分析一下激光器输出光谱|你画的曲线为什么有毛刺？|画图用什么软件好？|怎么画吸收光谱？|what does the graph in the paper mean?|光镊的阱深由什么决定？
            做一个图像处理程序|你发的这张图是什么意思？|我们做吸收光谱，线宽偏大|你做的散点图为什么有毛刺？|做散点图用什么软件好？""")):
            for q in questions.replace("\n","|").split("|"):
                for text in (q.strip(),q.strip()+"\n\n"+saved,saved+"\n\n"+q.strip()):
                    with self.subTest(text[-60:]),patch.object(p,"exchange",return_value={"action":"answer","value":"说明如下。"}) as model:
                        p.completion(self.req(text))
                        self.assertEqual(model.call_count,times)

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
