"""Run with python -B tests/runtime_guard.py (PyYAML and python-dotenv). No Docker/network."""
import ast
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory
import types
import unittest
from unittest import mock
import yaml

RUNTIME = Path(__file__).resolve().parents[1] / "assets/runtime"
POLICY = RUNTIME / "policy"
spec = importlib.util.spec_from_file_location("guard", POLICY / "guard.py")
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)


class GuardTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name) / "home"
        self.policy = Path(temp.name) / "managed"
        self.policy.mkdir()
        self.home.mkdir()
        self.core = Path(temp.name) / "image"
        patch_core = mock.patch.object(guard, "CORE", self.core)
        patch_core.start()
        self.addCleanup(patch_core.stop)
        self.plugin = self.core / "plugins" / "feishu"
        self.plugin.mkdir(parents=True)
        shutil.copyfile(POLICY / "config.yaml", self.policy / "config.yaml")
        shutil.copyfile(POLICY / "managed.env", self.policy / ".env")
        self.config = "model:\n  default: local\n"
        self.soul = "# 测试\n这是已审核的知识。"
        self.env = ("FEISHU_APP_ID=cli_test\nFEISHU_APP_SECRET=private34\n"
                    "FEISHU_ALLOWED_USERS=ou_X8,ou_9-a\nMODEL_KEY=choose_your_own\n")
        self.write(".env", self.env)
        self.write("config.yaml", self.config)
        self.write("SOUL.md", self.soul)
        (self.plugin / "plugin.yaml").write_text("name: feishu\nversion: 2.0.1\n")

    def write(self, name, data):
        (self.home / name).write_text(data, encoding="utf-8")

    def refuses(self, code):
        with self.assertRaises(guard.Refused) as caught:
            guard.check_files(self.home, self.policy)
        self.assertEqual(caught.exception.args, (code,))

    def test_accepts_nonempty_local_credentials_and_no_private_side_effects(self):
        users, soul = guard.check_files(self.home, self.policy)
        self.assertEqual(users, ["ou_X8", "ou_9-a"])
        self.assertEqual(soul, self.soul)
        self.assertEqual((self.home / ".env").read_text(encoding="utf-8"), self.env)

    def test_allowlist_rejects_invalid_fallbacks_and_duplicate_keys(self):
        for case in ("", "*", "ou_one,*", "ou_alice,", "ou_", "user_id", "ou_a;whoami", "ou_id, "):
            with self.subTest(case=case):
                self.write(".env", self.env.replace("ou_X8,ou_9-a", case))
                self.refuses(20)
        for flag in ("GATEWAY_ALLOW_ALL_USERS=yes", "FEISHU_ALLOW_ALL_USERS=1",
                     "GATEWAY_ALLOWED_USERS=ou_alt", "FEISHU_ALLOWED_USERS=ou_extra",
                     "FEISHU_GROUP_POLICY=open", "FEISHU_ALLOW_BOTS=mentions",
                     "FEISHU_REQUIRE_MENTION=false", "FEISHU_CONNECTION_MODE=webhook",
                     "GATEWAY_MULTIPLEX_PROFILES=true", "HERMES_YOLO_MODE=1"):
            with self.subTest(flag=flag):
                self.write(".env", self.env + flag)
                self.refuses(20)
        self.write(".env", self.env.replace("private34", ""))
        self.refuses(20)

    def test_rejects_broadened_config_and_hook_commands(self):
        for block in ("quick_commands: {run: test}", "hooks: {test: test}", "mcp_servers: {local: {}}",
                      "gateway: {allow_all_users: true}", "feishu: {group_policy: open}",
                      "platforms: {feishu: {extra: {require_mention: false}}}",
                      "gateway: {platforms: {feishu: {extra: {group_rules: {x: {policy: open}}}}}}",
                      "platforms: {telegram: {enabled: true}}", "feishu: [broken"):
            with self.subTest(block=block):
                self.write("config.yaml", self.config + block)
                self.refuses(21)

    def test_requires_reviewed_plugin_version_and_loaded_knowledge(self):
        self.write("config.yaml", "plugins: {disabled: [feishu]}")
        self.refuses(22)
        self.write("config.yaml", self.config)
        self.write("SOUL.md", " \n")
        self.refuses(23)
        self.write("SOUL.md", "X" * 262145)
        self.refuses(23)
        (self.plugin / "plugin.yaml").write_text("name: feishu\nversion: 99.0.0")
        self.refuses(22)

    def test_rejects_user_shadow_even_if_version_matches(self):
        shadow = self.home / "plugins" / "feishu"
        shadow.mkdir(parents=True)
        shutil.copyfile(self.plugin / "plugin.yaml", shadow / "plugin.yaml")
        self.refuses(22)
        self.assertTrue((shadow / "plugin.yaml").is_file())
        shutil.rmtree(shadow)
        (self.plugin / "plugin.yaml").unlink()
        self.refuses(22)

    def test_prohibits_empty_admin_fallback_and_tool_sets(self):
        text = (POLICY / "config.yaml").read_text(encoding="utf-8")
        for broken in (text.replace("feishu: [lab_shell]", "feishu: [terminal]"),
                       text.replace('["labrelay-local-only"]', '[]'),
                       text.replace("memory_enabled: false", "memory_enabled: true")):
            (self.policy / "config.yaml").write_text(broken, encoding="utf-8")
            self.refuses(24)

    def test_compose_has_one_writable_directory_and_no_socket_or_exposed_port(self):
        compose = yaml.safe_load((RUNTIME / "compose.yaml").read_text(encoding="utf-8"))
        self.assertEqual(set(compose["services"]), {"hermes","work"})
        service = compose["services"]["hermes"]
        self.assertEqual(service["image"], "ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-r13")
        self.assertEqual(service["pull_policy"], "never")
        recipe = (RUNTIME.parent/"image"/"Dockerfile").read_text()
        self.assertRegex(recipe, r"^FROM ghcr\.io/quantumshwu/labrelay-hermes-feishu@sha256:[0-9a-f]{64}")
        self.assertIn("ADD overlay.tar.gz /",recipe)
        self.assertEqual(service["command"], ["/opt/hermes/.venv/bin/python", "/opt/lab/policy/guard.py"])
        self.assertTrue(service["init"])
        self.assertEqual(service["entrypoint"], ["/usr/bin/python3","-IBS","/opt/labrelay/root/boot.py"])
        for key in ("ports", "network_mode", "privileged", "container_name", "env_file"):
            self.assertNotIn(key, service)
        self.assertEqual([v["source"] for v in service["volumes"] if not v.get("read_only")], ["./state"])
        for volume in service["volumes"]:
            if volume["type"]=="volume":
                self.assertEqual(volume["source"],"work-link")
                self.assertTrue(volume["read_only"])
                continue
            self.assertFalse(volume["bind"]["create_host_path"])
            self.assertIn(volume["source"], ["./state", "./access", "./published/SOUL.md", "./policy/config.yaml",
                                             "./policy/managed.env", "./policy/guard.py", "./policy/permission_batch.py", "./policy/feishu-scopes.json", "./policy/bind_feishu.py", "./policy/provider.py",
                                             "./policy/lab_shell.py", "./policy/lab_shell.yaml", "./policy/feishu_link.py", "./policy/attachments.py", "./policy/audience.py", "./policy/delivery.py", "./policy/inbox.py", "./policy/room.py", "./policy/cards.py",
                                             "./policy/feishu_actions.py", "./policy/learning.py", "./policy/live.py", "./policy/research.py", "./policy/compile.sh"])
        work=compose["services"]["work"]
        self.assertEqual(work["image"],service["image"])
        self.assertEqual({v["source"] for v in work["volumes"]},{"workspace","work-link","./policy/worker.py","./resources"})
        for v in work["volumes"]:
            if v["type"]=="bind":self.assertTrue(v["read_only"])
        for key in ("ports","network_mode","privileged","container_name","env_file","environment"):
            self.assertNotIn(key,work)
        self.assertNotIn("docker.sock",str(work))

    def test_every_module_the_plugin_imports_is_mounted_over_the_image(self):
        compose = yaml.safe_load((RUNTIME / "compose.yaml").read_text(encoding="utf-8"))
        mounted = {v["target"]: v["source"] for v in compose["services"]["hermes"]["volumes"]}
        used = set()
        for path in POLICY.glob("*.py"):
            for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
                if isinstance(node, ast.ImportFrom) and node.level == 1:
                    used |= {node.module} if node.module else {a.name for a in node.names}
        # "from . import run" names a function of __init__.py, not a module.
        used = {name for name in used if (POLICY / f"{name}.py").is_file()}
        self.assertLessEqual({"audience", "delivery", "feishu_actions", "feishu_link", "learning", "live", "research"}, used)
        for name in sorted(used):
            self.assertEqual(mounted.get(f"/opt/hermes/plugins/lab_shell/{name}.py"), f"./policy/{name}.py")

    def test_command_hook_is_post_admission_and_uses_only_literal_text(self):
        spec = importlib.util.spec_from_file_location("worktool", POLICY / "lab_shell.py", submodule_search_locations=[str(POLICY)])
        tool = importlib.util.module_from_spec(spec)
        self.enterContext(mock.patch.dict(sys.modules, worktool=tool))
        spec.loader.exec_module(tool)
        def incoming(text,user="ou_tester",platform="feishu",bot=False):
            return tool.on_admitted(platform=platform,text=text,source={"user_id":user,"is_bot":bot,"chat_id":"oc_1","chat_type":"dm","message_id":"om_1"})
        with mock.patch.dict(os.environ,FEISHU_ALLOWED_USERS="ou_tester",FEISHU_APP_ID="cli_test"), \
             mock.patch.object(tool, "run", return_value='{"status":0,"output":"OK"}') as run:
            self.assertIsNone(incoming("quote !run echo X"))
            self.assertIsNone(incoming("!run echo X",platform="telegram"))
            incoming("!run echo X",user="ou_unknown")
            incoming("!run echo X",bot=True)
            self.assertEqual(run.call_count,0)
            good=incoming("!run pwd && printf OK")
            self.assertEqual(good["action"],"handled")
            self.assertIn("OK",good["reply"])
            self.assertEqual(run.call_args.args[0]["command"],"pwd && printf OK")
            self.assertEqual(run.call_count,1)

    def test_simulated_hermes_api_preflight_and_refusal(self):
        def module(**kwargs):
            mod = types.ModuleType("fake")
            vars(mod).update(kwargs)
            return mod
        conf = guard.read_yaml(self.policy / "config.yaml", 24)
        resolved = module(extra={"app_id": "cli_test", "app_secret": "private34"}, enabled=True)
        gateway = module(platforms={mock.Mock(value="feishu"): resolved})
        with mock.patch("importlib.util.find_spec", return_value=True), \
             mock.patch("importlib.metadata.version", side_effect=lambda n: "1.7.5" if n == "lark-oapi" else "1.0.0"), \
             mock.patch.object(guard, "HOME", self.home), mock.patch.object(guard, "MANAGED", self.policy), \
             mock.patch.object(os, "geteuid", create=True, return_value=10000), \
             mock.patch.object(sys, "path", sys.path.copy()), mock.patch.dict(os.environ, HERMES_HOME=str(self.home)), \
             mock.patch.dict(sys.modules, {
                 "hermes_cli.plugins": module(discover_plugins=lambda: None),
                 "hermes_cli.lifecycle": module(has_hook=lambda name:name=="post_gateway_admission"),
                 "gateway.config": module(load_gateway_config=lambda strict: gateway),
                 "gateway.platform_registry": module(platform_registry={"feishu": module(check_fn=lambda: True)}),
                 "hermes_cli.config": module(load_config_readonly=lambda: conf),
                 "hermes_cli.managed_scope": module(load_managed_env=lambda: guard.FIXED,
                                                     load_managed_config=lambda strict: conf),
                 "hermes_cli.profile_env": module(load_env_file=lambda path: guard.read_env(path, 20)),
                 "tools.toolsets": module(_get_platform_tools=lambda config, platform: {"lab_shell"}),
                 "tools.registry": module(registry=module(get_entry=lambda name: True)),
                 "agent.prompt_builder": module(load_soul_md=lambda home_override: self.soul),
                 "gateway.config_loader": module(read_yaml_layers=lambda home, strict_managed: conf),
             }):
            guard.check_runtime()
            sys.modules["tools.toolsets"]._get_platform_tools = lambda *_: {"terminal"}
            with self.assertRaises(guard.Refused) as err:
                guard.check_runtime()
            self.assertEqual(err.exception.args, (24,))

    def test_guard_never_echoes_secrets_or_executes_on_check_or_failure(self):
        for error, expected in ((None, 0), (guard.Refused(21), 21), (ValueError("private34"), 25)):
            buf = io.StringIO()
            with mock.patch.dict(sys.modules, {"test.lab_shell.feishu_actions": mock.Mock()}), \
                    mock.patch.object(guard, "check_runtime", side_effect=error), \
                    mock.patch.object(os, "execv") as execute, contextlib.redirect_stdout(buf):
                self.assertEqual(guard.main(["--check"] if error is None else []), expected)
                execute.assert_not_called()
            self.assertNotIn("private34", buf.getvalue())
            self.assertIn("LABRELAY_", buf.getvalue())


if __name__ == "__main__":
    unittest.main(verbosity=2)
