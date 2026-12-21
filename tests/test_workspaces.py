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
from test_work_plugin import delivery,feishu_actions as actions,research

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
        self.assertNotEqual(key,actions.workspace_id(ALICE,"job"))
        self.assertNotEqual(actions.workspace_id(ALICE,"job"),actions.workspace_id(BOB,"job"))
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

    def test_bytes_and_ownership(self):
        event=types.SimpleNamespace(message_id="om_one",source=types.SimpleNamespace(**ALICE),text="report")
        t=delivery.begin(event)
        try:
            report={"notes.pdf":b"%PDF-test", "notes.tex":b"hello"}
            self.assertEqual(delivery.attach_bytes(ALICE,report)["staged"],["notes.pdf"])
            self.assertEqual(len(t.items),1)
            t.question="请提供报告和 LaTeX 源码"
            self.assertEqual(delivery.attach_bytes(ALICE,{"notes.tex":report["notes.tex"]})["staged"],["notes.tex"])
            self.assertIn("error",delivery.attach_bytes(dict(ALICE,user_id="ou_bob"),report))
            self.assertIn("error",delivery.attach_bytes(ALICE,{"../report.tex":b"bad"}))
            self.assertEqual(len(t.items),2)
        finally:delivery.TURNS.clear()

    async def test_direct_commands_never_block_the_event_loop(self):
        import threading
        release=threading.Event()
        def run(*args,**kwargs):
            release.wait(1)
            return '{"status":0,"output":"done"}'
        with patch.object(plugin,"run",run):
            job=asyncio.create_task(plugin.async_admitted(platform="feishu",source=ALICE,text="!run sleep 1"))
            await asyncio.sleep(.02)
            self.assertFalse(job.done())
            release.set()
            self.assertIn("done",(await job)["reply"])

    async def test_background_uses_owner_and_replies_to_original(self):
        with patch.object(plugin,"run",return_value='{"status":0,"output":"ready"}') as run, \
             patch.object(actions,"execute",wraps=actions.execute),patch.object(actions,"api",return_value={}) as api:
            job=actions.request({"op":"background","command":"echo ready"},ALICE)["started"]
            for _ in range(100):
                if actions._job_status(ALICE,job).get("delivered"):break
                await asyncio.sleep(.01)
            self.assertTrue(actions._job_status(ALICE,job)["delivered"])
            self.assertEqual(run.call_args.kwargs["ctx"],ALICE)
            self.assertEqual(run.call_args.args[0]["task"],job)
            self.assertIn("/om_one/reply",api.call_args.args[1])
            with self.assertRaises(actions.Problem):actions._job_status(BOB,job)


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
        with self.assertRaises(actions.Problem):actions.work_file("data.txt",ctx=ALICE,task="new-task")
        token=actions.work_file("data.txt",ctx=ALICE,share=True)["token"]
        actions.work_file("shared.txt",ctx=BOB,token=token)
        self.assertEqual(actions.work_file("shared.txt",ctx=BOB),b"alpha\n")
        with self.assertRaises(actions.Problem):actions.work_file("data.txt",ctx=BOB,token=token)
        self.stop()
        self.start()
        self.assertEqual(actions.work_file("data.txt",ctx=BOB),b"beta\n")
        self.assertEqual(actions.work_file("data.txt",ctx=ALICE),b"alpha\n")

    def test_user_and_task_files_separate(self):
        actions.work_file("result.csv",b"42",ctx=ALICE,task="test-task")
        self.assertEqual(actions.work_file("result.csv",ctx=ALICE,task="test-task"),b"42")
        with self.assertRaises(actions.Problem):actions.work_file("result.csv",ctx=ALICE)
        with self.assertRaises(actions.Problem):actions.work_file("result.csv",ctx=BOB,task="test-task")

if __name__=="__main__":unittest.main(verbosity=2)
