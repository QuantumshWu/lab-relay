"""Local tests for the Lark SDK integration. No actual user, endpoint or token."""
import importlib.util
import sys
import asyncio
import os
from types import SimpleNamespace as N
from unittest.mock import AsyncMock
import json
import logging
import unittest
from pathlib import Path
from unittest.mock import Mock, patch
from tempfile import TemporaryDirectory
from contextlib import redirect_stdout
from io import StringIO

import requests

POLICY=Path(__file__).resolve().parents[1]/"assets/runtime/policy"
spec=importlib.util.spec_from_file_location("lab_shell",POLICY/"lab_shell.py",submodule_search_locations=[str(POLICY)])
sys.modules[spec.name]=importlib.util.module_from_spec(spec)
spec.loader.exec_module(sys.modules[spec.name])
from lab_shell import feishu_link as link


class TransportTest(unittest.TestCase):
    def setUp(self):
        cache=TemporaryDirectory()
        self.addCleanup(cache.cleanup)
        link.STATUS=Path(cache.name)/"status"
        link.bot_name=""
        link.state="connecting"
        self.client=link.Client(requests)
        self.client.session.request=Mock()
        self.handler=link.LinkFilter()

    def emit(self,msg,source="Lark"):
        r=logging.LogRecord(source,20,"",0,msg,(),None)
        with redirect_stdout(StringIO()):
            self.handler.filter(r)
        return r.getMessage()

    def test_only_post_handshake_marks_ready(self):
        self.emit("[Feishu] Connected in websocket mode (feishu)")
        self.emit("connected to wss://example.invalid/fake", "unrelated")
        self.assertFalse(link.STATUS.exists())
        msg=self.emit("connected to wss://example.invalid/link?ticket=private")
        self.assertNotIn("private",msg)
        self.assertNotIn("private",link.STATUS.read_text())
        self.assertEqual(json.loads(link.STATUS.read_bytes())["state"],"connected")
        for event in ("connect failed, err: timeout","trying to reconnect for the 1st time","disconnected to wss://x"):
            self.emit(event)
            self.assertEqual(json.loads(link.STATUS.read_bytes())["state"],"disconnected")

    def test_readonly_probe_recovers_and_captures_only_display_name(self):
        target="https://open.feishu.cn/open-apis/bot/v3/info"
        mock=self.client.session.request
        good=Mock(status_code=200)
        good.json.return_value={"bot":{"app_name":"Example","open_id":"SENSITIVE"}}
        mock.side_effect=[requests.exceptions.ConnectTimeout(),good]
        self.assertIs(self.client.request("GET",target,timeout=30),good)
        self.assertEqual(mock.call_count,2)
        self.assertIn("Example",link.STATUS.read_text())
        self.assertNotIn("SENSITIVE",link.STATUS.read_text())
        self.assertNotEqual(mock.call_args.kwargs.get("verify"),False)

    def test_endpoint_retries_but_message_write_never_replayed(self):
        mock=self.client.session.request
        mock.side_effect=requests.exceptions.SSLError()
        with self.assertRaises(requests.exceptions.SSLError):
            self.client.post("https://open.feishu.cn/callback/ws/endpoint",timeout=10)
        self.assertEqual(mock.call_count,2)
        mock.reset_mock()
        with self.assertRaises(requests.exceptions.SSLError):
            self.client.post("https://open.feishu.cn/open-apis/im/v1/messages")
        self.assertEqual(mock.call_count,1)

    def test_other_endpoints_are_untouched(self):
        with patch.object(requests,"request") as base:
            self.client.post("https://unrelated.invalid/open-apis/bot/v3/info",timeout=19)
            self.assertEqual(base.call_args.kwargs,{"timeout":19})
            self.assertEqual(self.client.session.request.call_count,0)


class FeedbackTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.patch=patch.dict(os.environ,FEISHU_ALLOWED_USERS="ou_fixture")
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.adapter=N(_add_reaction=AsyncMock(return_value="receipt"),_remove_reaction=AsyncMock(),send=AsyncMock(),_mentions_self=lambda m:False)
        self.event=N(message_id="om_test",source=N(chat_id="oc_test",user_id="ou_fixture",is_bot=False),
            raw_message=N(event=N(message=N(message_id="om_test",chat_type="p2p"))))

    async def test_slow_create_never_blocks_and_completion_does_not_leave_a_badge(self):
        gate=asyncio.Event()
        async def slow(mid,emoji):
            await gate.wait()
            return "receipt"
        self.adapter._add_reaction.side_effect=slow
        for _ in range(2):
            await asyncio.wait_for(link.processing(self.adapter,"on_processing_start",self.event),.5)
        await link.processing(self.adapter,"on_processing_complete",self.event,N(name="SUCCESS"))
        gate.set()
        await asyncio.gather(*link.BACKGROUND)
        self.adapter._add_reaction.assert_awaited_once_with("om_test","Typing")
        self.adapter._remove_reaction.assert_awaited_once_with("om_test","receipt")
        self.adapter.send.assert_not_awaited()

    async def test_failure_and_missing_permission(self):
        for rejected in [False,True]:
            self.adapter._add_reaction.side_effect=PermissionError() if rejected else None
            await link.processing(self.adapter,"on_processing_start",self.event)
            await link.processing(self.adapter,"on_processing_complete",self.event,N(name="FAILURE"))
            await asyncio.gather(*link.BACKGROUND)
            self.adapter._add_reaction.assert_awaited_with("om_test","CrossMark")
        self.adapter._remove_reaction.assert_awaited_once()

    async def test_no_unauthorized_or_unmentioned_receipts(self):
        for kind,uid in [("group","ou_fixture"),("p2p","ou_unknown")]:
            self.event.raw_message.event.message.chat_type=kind
            self.event.source.user_id=uid
            await link.processing(self.adapter,"on_processing_start",self.event)
        self.assertFalse(link.BACKGROUND)

    async def test_progress_stops_with_turn(self):
        done=asyncio.get_running_loop().create_future()
        async def sent(*a,**k):done.set_result("SUCCESS")
        self.adapter.send.side_effect=sent
        link.delivery.begin(self.event)
        async def first(adapter,turn,card):
            self.assertEqual(turn.mid,"om_test")
            done.set_result("SUCCESS")
            return N(success=True,message_id="om_progress")
        with patch.object(link.delivery,"create_card",side_effect=first) as posted, patch.object(link.delivery,"patch_card",new=AsyncMock()):
            await link.progress(self.adapter,self.event,done)
            posted.assert_awaited_once()
            self.adapter.send.assert_not_awaited()


if __name__=="__main__":
    unittest.main(verbosity=2)
