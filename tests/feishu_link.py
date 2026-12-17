"""Local tests for the Lark SDK integration. No actual user, endpoint or token."""
import importlib.util
import json
import logging
import unittest
from pathlib import Path
from unittest.mock import Mock, patch
from tempfile import TemporaryDirectory
from contextlib import redirect_stdout
from io import StringIO

import requests

spec=importlib.util.spec_from_file_location("link",Path(__file__).resolve().parents[1]/"assets/runtime/policy/feishu_link.py")
link=importlib.util.module_from_spec(spec)
spec.loader.exec_module(link)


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


if __name__=="__main__":
    unittest.main(verbosity=2)
