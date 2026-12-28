"""Run locally or inside a sealed QA container with LABRELAY_TEST_ONLY=sealed-fixture."""
import base64
import contextlib
import gzip
import io
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch
import urllib.parse

sealed = os.getenv("LABRELAY_TEST_ONLY") == "sealed-fixture"
policy = Path("/opt/lab/policy") if sealed else Path(__file__).resolve().parents[1] / "assets/runtime/policy"
sys.path.insert(0, str(policy))
import guard
import bind_feishu as binding
import permission_batch


class Binding(unittest.TestCase):
    def setUp(self):
        home = TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.path = Path(home.name) / ".env"
        self.base = "# comment\nCUSTOM_KEY='unrelated'\nFEISHU_ALLOW_ALL_USERS=false\nGATEWAY_ALLOW_ALL_USERS=false\n"
        self.original(self.base)
        self.secret = "temporary-fixture-only"
        self.demo = dict(app_id="cli_test", app_secret=self.secret, domain="feishu",
                         open_id="ou_tester", bot_open_id="ou_not_human")
        self.register = Mock(return_value=self.demo)
        self.probe = Mock(return_value={"name": "fixture"})

    def original(self, body):
        self.path.write_bytes(body.encode())

    def submit(self, *answers):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            binding.bind(self.path, self.register, self.probe, Mock(side_effect=answers), Mock(return_value=self.secret))
        for marker in (self.secret, "unrelated", "ou_tester"):
            self.assertNotIn(marker, output.getvalue())
        return guard.read_env(self.path, 20)

    def test_new_qr(self):
        cfg = self.submit("2")
        self.register.assert_called_once_with()
        self.probe.assert_not_called()
        self.assertEqual(cfg["CUSTOM_KEY"], "unrelated")
        self.assertEqual(guard.check_env(cfg), ["ou_tester"])
        self.assertEqual(cfg["FEISHU_GROUP_POLICY"], "allowlist")
        self.assertEqual(self.submit(""), cfg)
        with self.assertRaises(binding.SetupError):
            self.submit("2")
        self.register.assert_called_once()

    def test_the_scan_brings_every_permission(self):
        plugin, shown = Mock(), []
        plugin._begin_registration.return_value = dict(device_code="d", interval=1, expire_in=600,
            qr_url="https://open.feishu.cn/page/launcher?user_code=A&from=hermes&tp=hermes")
        plugin._poll_registration.return_value = self.demo
        with patch.object(guard, "HOME", self.path.parent):
            binding.connect({"mode": "qr"}, plugin, shown.append)
        asked = urllib.parse.parse_qs(urllib.parse.urlsplit(shown[0]).query)
        self.assertEqual((asked["user_code"], asked["tp"]), (["A"], ["hermes"]))
        packed = asked["addons"][0]
        wanted = json.loads((policy / "feishu-scopes.json").read_text("utf-8"))["scopes"]["tenant"]
        self.assertEqual(json.loads(gzip.decompress(base64.urlsafe_b64decode(packed + "=" * (-len(packed) % 4)))),
                         {"scopes": {"tenant": wanted}})

    def test_reuse_and_narrow(self):
        self.original(self.base + "FEISHU_APP_ID=cli_test\nFEISHU_GROUP_POLICY=open\nFEISHU_ALLOWED_USERS=ou_member\n")
        cfg = self.submit("1")
        self.probe.assert_called_once_with("cli_test", self.secret, "feishu")
        self.register.assert_not_called()
        self.assertEqual(guard.check_env(cfg), ["ou_member"])
        self.assertEqual(cfg["FEISHU_APP_SECRET"], self.secret)

    def test_no_implicit_allow(self):
        self.assertNotIn("FEISHU_ALLOWED_USERS", self.submit("1", "cli_test"))
        self.original(self.base)
        self.demo["open_id"] = self.demo["bot_open_id"]
        self.assertNotIn("FEISHU_ALLOWED_USERS", self.submit("2"))

    def test_failure_or_cancel_does_not_overwrite(self):
        self.probe.return_value = None
        self.register.return_value = None
        for case in (("1", "cli_test"), ("2",), ("",), ("1", "invalid\nKEY=bad")):
            with self.assertRaises(binding.SetupError):
                self.submit(*case)
            self.assertEqual(self.path.read_bytes(), self.base.encode())

    def test_do_not_override_concurrent_edits_or_disabled(self):
        raw, previous = binding.existing(self.path)
        body = self.base + "FEISHU_GROUP_POLICY=disabled\n"
        self.original(body)
        with self.assertRaises(binding.SetupError):
            binding.save(self.path, raw, previous, self.demo)
        with self.assertRaises(binding.SetupError):
            self.submit("2")
        self.assertEqual(self.path.read_bytes(), body.encode())
        self.register.assert_not_called()

    def test_refuse_injected_fields(self):
        for field, value in (("app_id", "cli_x\nKEY=y"), ("app_secret", "x\nKEY=z"), ("domain", "other")):
            self.register.return_value = dict(self.demo, **{field: value})
            with self.assertRaises(binding.SetupError):
                self.submit("2")
            self.assertEqual(self.path.read_bytes(), self.base.encode())


class Grants(unittest.TestCase):
    """What is missing has to be confirmed by somebody, unless an administrator already has it."""

    def look(self, granted, me):
        def api(method, path):
            self.assertEqual(method, "GET")
            if path == "/application/v6/scopes":
                return dict(code=0, data=dict(scopes=[dict(scope_type="tenant", scope_name=n, grant_status=1) for n in granted]))
            return me
        return permission_batch.audit(api, ["a", "b"], "cli_test", "feishu").get("approval")

    def test_a_request_in_review(self):
        waiting = dict(code=0, data=dict(app=dict(unaudit_version_id="oav_1")))
        self.assertEqual(self.look("a", waiting), "review")
        self.assertIsNone(self.look("ab", waiting))
        self.assertIsNone(self.look("a", dict(code=0, data=dict(app=dict(online_version_id="oav_1")))))
        self.assertIsNone(self.look("a", dict(code=99991672, msg="no permission")))


if __name__ == "__main__":
    if sealed:
        qr, probe = binding.api()
        assert qr.__name__ == "qr_register" and probe.__name__ == "probe_bot"
        print("PASS: official registration and verification functions available (no calls)")
    unittest.main(verbosity=2)
