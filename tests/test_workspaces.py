"""Offline tests for Feishu workspace isolation. The Docker tests run only
in a disposable, networkless container with fresh tmpfs /workspace and
/run/lab-work. No bot process, model account or user data is used.
"""
import asyncio
import importlib.util
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import time
import types
import unittest
from unittest.mock import patch

LIVE=os.getenv("LABTWIN_DISPOSABLE_WORKSPACE_TEST")=="1" and sys.platform=="linux"
POLICY=Path("/opt/lab") if LIVE else Path(__file__).resolve().parents[1]/"assets/runtime/policy"
spec=importlib.util.spec_from_file_location("test_work_plugin",POLICY/"lab_shell.py",submodule_search_locations=[str(POLICY)])
plugin=importlib.util.module_from_spec(spec)
sys.modules[spec.name]=plugin
spec.loader.exec_module(plugin)
sys.modules[spec.name+".audience"]=types.SimpleNamespace(
    permitted=lambda uid,chat,kind: uid in {"ou_alice","ou_bob"} and (kind=="dm" or chat=="oc_lab"))
from test_work_plugin import delivery,feishu_actions as actions,live,research

ALICE={"user_id":"ou_alice","chat_id":"oc_lab","chat_type":"group","thread_id":"topic","message_id":"om_one"}
BOB={**ALICE,"user_id":"ou_bob","message_id":"om_two"}

class WorkspaceAPI(unittest.IsolatedAsyncioTestCase):
    def test_report_title_is_a_portable_filename(self):
        self.assertEqual(research.report_stem(r"\starktitlepage{有损腔与出射效率}{}{}{}"),"有损腔与出射效率")
        self.assertEqual(research.report_stem(r"\title{CON}"),"LabTwin")
        self.assertEqual(research.report_stem(r"\title{../A:B*?}"),"A B")
        self.assertLessEqual(len(research.report_stem(r"\title{"+"长"*130+"}")),50)
    def test_scope_and_confirmation(self):
        key=actions.workspace_id(ALICE)
        self.assertEqual(key,actions.workspace_id(dict(ALICE,message_id="om_follow_up")))
        for source in (BOB,dict(ALICE,thread_id="other"),dict(ALICE,chat_id="oc_dm",chat_type="dm")):
            self.assertNotEqual(key,actions.workspace_id(source))
        for bad in (dict(ALICE,user_id="ou_unknown"),dict(ALICE,is_bot=True),dict(ALICE,chat_id="oc_other")):
            with self.assertRaises(actions.Problem):actions.workspace_id(bad)
        result=actions.request({"op":"workspace_share","file":"data.csv"},ALICE)
        code=re.search(r"确认 ([a-f0-9]{8})",result["instruction"])[1]
        with patch.object(actions,"work_file",return_value={"token":"opaque"}) as bridge:
            actions.confirm("确认 "+code,BOB)
            actions.confirm("确认 "+code,dict(ALICE,thread_id="elsewhere"))
            bridge.assert_not_called()
            actions.confirm("确认 "+code,ALICE)
            actions.confirm("确认 "+code,ALICE)
            self.assertEqual(bridge.call_count,1)

    def test_a_report_and_windows_files_land_in_the_folder_of_the_conversation(self):
        delivery.begin(types.SimpleNamespace(message_id="om_one",source=types.SimpleNamespace(**ALICE),text="report"))
        files={"plot.png":b"png"}
        def work(name,data=None,*,ctx,**more):
            self.assertEqual(ctx,ALICE)
            if data is not None:files[name]=data
            elif name not in files:raise actions.Problem("工作文件不可用。")
            return files[name]
        def run(args,**more):
            files[re.search("base64 -d >(.*)$",args["command"])[1].strip("'")]=b"%PDF-1.7 %%EOF"
            return '{"status":0}'
        source=r"\documentclass{article}\title{T1 拟合}\begin{document}\includegraphics{plot.png}\end{document}"
        try:
            with patch.object(research,"current",return_value=ALICE),patch.object(actions,"work_file",work),patch.object(research,"run",run), \
                 patch.object(research,"caller",return_value=("a"*64,False)),patch.object(research,"post",return_value={"status":0,"files":{"out 1.csv":"MSwy"}}), \
                 patch.object(sys.modules[research.__package__+".live"],"remember"):
                made=json.loads(research.report({"source":source}))
                pc=json.loads(research.instrument({"request":"{}"},job=types.SimpleNamespace(kind="lab_instrument",id="a"*12,ctx=ALICE,m=None,target=None)))
        finally:delivery.TURNS.clear()
        self.assertRegex(made["files"][0],r"^report-[0-9a-f]{8}/T1 拟合\.pdf$")
        with research.zipfile.ZipFile(research.io.BytesIO(files[made["source_zip"]])) as z:
            self.assertEqual(set(z.namelist()),{"main.tex","plot.png","README.txt"})
        self.assertRegex(pc["files"][0],r"^windows-[0-9a-f]{8}/out 1\.csv$")
        self.assertEqual(files[pc["files"][0]],b"1,2")

    async def test_direct_commands_never_block_the_event_loop(self):
        import threading
        release=threading.Event()
        def run(*args,**kwargs):
            release.wait(1)
            return '{"status":0,"output":"done","files":["a.png"]}'
        with patch.object(plugin,"run",run):
            job=asyncio.create_task(plugin.async_admitted(platform="feishu",source=ALICE,text="!run sleep 1"))
            await asyncio.sleep(.02)
            self.assertFalse(job.done())
            release.set()
            self.assertEqual(delivery.opened((await job)["reply"]),("退出码 0\ndone",["a.png"],0))

    def test_the_helper_works_where_the_attachments_are(self):
        text="拟合这个\n\n<attachments note=\"x\">\n[1] 文件 T1.xlsx（5 KB） → /workspace/inbox/T1.xlsx\n</attachments>"
        turn=delivery.begin(types.SimpleNamespace(message_id="om_one",source=types.SimpleNamespace(**ALICE),text=text))
        asked=[];steps=iter(["labtwin-open inbox/a.png --pages 2-3","python fit.py",None])
        def post(path,data,*rest):
            if path=="live":return {"chat":"person: 拟合这个"}
            asked.append(json.loads(json.dumps(data)));cmd=next(steps)
            call=[{"id":"c","function":{"name":"lab_shell","arguments":json.dumps({"command":cmd})}}] if cmd else []
            return {"choices":[{"message":{"role":"assistant","content":None if cmd else "T1 = 8 s","tool_calls":call}}]}
        try:
            with patch.object(research,"current",return_value=ALICE),patch.object(research,"post",post), \
                 patch.object(research.attachments,"opened",return_value={"opened":"[[labtwin-media x]]"}) as opened, \
                 patch.object(research,"run",return_value='{"status":0,"output":"8 s"}') as run:
                done=json.loads(research.delegate({"agent":"codex","task":"拟合 T1"}))
        finally:delivery.TURNS.clear()
        self.assertEqual((done["result"],done["exit_codes"]),("T1 = 8 s",[0]))
        self.assertIn("/workspace/inbox/T1.xlsx",asked[0]["messages"][1]["content"])
        self.assertTrue(asked[0]["messages"][1]["content"].startswith("<chat>\nperson: 拟合这个\n</chat>\n\n拟合 T1"))
        self.assertEqual(opened.call_args.args[0],{"files":["inbox/a.png"],"pages":"2-3"})
        self.assertIn("labtwin-media",asked[1]["messages"][-1]["content"])
        self.assertEqual(set(run.call_args.args[0]),{"command","timeout"})

    async def test_background_uses_owner_and_replies_to_original(self):
        with patch.object(plugin,"run",return_value='{"status":0,"output":"ready"}') as run,patch.object(live,"remember"), \
             patch.object(actions,"execute",wraps=actions.execute),patch.object(actions,"api",return_value={}) as api:
            job=actions.request({"op":"background","command":"echo ready"},ALICE)["started"]
            for _ in range(100):
                if actions.job_of(ALICE,job).delivered:break
                await asyncio.sleep(.01)
            self.assertTrue(actions.job_of(ALICE,job).delivered)
            self.assertEqual(run.call_args.kwargs["ctx"],ALICE)
            self.assertNotIn("task",run.call_args.args[0])  # In the folder of the conversation.
            self.assertIn("/om_one/reply",api.call_args.args[1])
            with self.assertRaises(actions.Problem):actions.job_of(BOB,job)


@unittest.skipUnless(LIVE,"requires disposable Docker fixture")
class WorkerIntegration(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        mounts=Path("/proc/mounts").read_text().splitlines()
        for root in ("/workspace","/run/lab-work"):
            assert any(m.split()[1:3]==[root,"tmpfs"] for m in mounts) and not list(Path(root).iterdir())
        legacy=Path("/workspace/legacy.txt")
        legacy.write_text("legacy")
        os.chown(legacy,10000,10000)
        legacy.chmod(0o644)
        cls.legacy=legacy
        cls.start()
        cls.addClassCleanup(cls.stop)

    @classmethod
    def start(cls):
        cls.child=subprocess.Popen([sys.executable,"-IBS",str(POLICY/"worker.py")],stdout=subprocess.PIPE)
        assert cls.child.stdout.readline().strip()==b'LABRELAY_WORK_READY'

    @classmethod
    def stop(cls):
        cls.child.terminate()
        cls.child.wait(5)
        cls.child.stdout.close()

    def allocate(self,ctx,command=False):
        body={"scope":actions.workspace_id(ctx),"prepare":True}
        if command:body["command"]="id"
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as client:
            client.connect(actions.WORK_SOCKET)
            client.sendall((json.dumps(body)+"\n").encode())
            return json.loads(client.makefile("rb").readline())

    def test_legacy_and_isolation(self):
        self.assertEqual(self.legacy.read_text(),"legacy")
        self.assertEqual(self.legacy.stat().st_mode&0o777,0o640)
        self.assertIn("error",self.allocate(ALICE,True))
        alice=self.allocate(ALICE)["uid"]
        bob=self.allocate(BOB)["uid"]
        self.assertTrue(alice>=20000 and bob>=20000 and alice!=bob)
        actions.work_file("data.txt",b"alpha\n",ctx=ALICE)
        with self.assertRaises(actions.Problem):actions.work_file("data.txt",b"overwrite",ctx=ALICE)
        self.assertEqual(actions.work_file("data.txt",ctx=ALICE),b"alpha\n")
        key=actions.workspace_id(ALICE)
        path="/workspace/.labtwin-spaces/"+key+"/work/data.txt"
        Path(path).chmod(0o777)
        actions.work_file("data.txt",b"beta\n",ctx=BOB)
        folder=Path("/workspace/.labtwin-spaces")/actions.workspace_id(BOB)/"work"
        (folder/"linked.txt").symlink_to(path)
        (folder/"linked-dir").symlink_to(Path(path).parent)
        (folder/"fifo").unlink(missing_ok=True)
        os.mkfifo(folder/"fifo")
        self.assertEqual(actions.work_file("data.txt",ctx=BOB),b"beta\n")
        for name in (path,"linked.txt","../data.txt","/etc/passwd","linked-dir/data.txt","fifo"):
            with self.assertRaises(actions.Problem):actions.work_file(name,ctx=BOB)
        token=actions.work_file("data.txt",ctx=ALICE,share=True)["token"]
        actions.work_file("shared.txt",ctx=BOB,token=token)
        self.assertEqual(actions.work_file("shared.txt",ctx=BOB),b"alpha\n")
        with self.assertRaises(actions.Problem):actions.work_file("data.txt",ctx=BOB,token=token)
        self.stop()
        self.start()
        self.assertEqual(actions.work_file("data.txt",ctx=BOB),b"beta\n")
        self.assertEqual(actions.work_file("data.txt",ctx=ALICE),b"alpha\n")

    def test_user_files_separate(self):
        actions.work_file("result.csv",b"42",ctx=ALICE)
        self.assertEqual(actions.work_file("result.csv",ctx=ALICE),b"42")
        with self.assertRaises(actions.Problem):actions.work_file("result.csv",ctx=BOB)

if __name__=="__main__":unittest.main(verbosity=2)
