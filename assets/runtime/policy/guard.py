"""Local checks for the Feishu gateway and its isolated command service.

Run inside the image before EVERY start, including Docker restarts. Diagnostics
are constants: never interpolate environment values, user content or YAML errors.
"""
import contextlib
import io
import os
from pathlib import Path
import re
import sys

from dotenv.parser import parse_stream

HOME = Path("/opt/data")
MANAGED = Path("/opt/lab/managed")
CORE = Path("/opt/hermes")
LOCAL_ONLY = ["labrelay-local-only"]
FIXED = {
    "GATEWAY_ALLOW_ALL_USERS": "false",
    "GATEWAY_MULTIPLEX_PROFILES": "false",
    "FEISHU_ALLOW_ALL_USERS": "false",
    "FEISHU_REQUIRE_MENTION": "true",
    "FEISHU_GROUP_POLICY": "allowlist",
    "FEISHU_ALLOW_BOTS": "none",
    "FEISHU_CONNECTION_MODE": "websocket",
}
ERRORS = {20: "ENV", 21: "CONFIG", 22: "PLUGIN", 23: "KNOWLEDGE", 24: "POLICY", 25: "RUNTIME"}


class Refused(Exception):
    pass


def require(ok, code):
    if not ok:
        raise Refused(code)


def read_file(path, code):
    require(not path.is_symlink() and path.is_file(), code)
    try:
        return path.read_text(encoding="utf-8-sig")
    except (OSError, UnicodeError):
        raise Refused(code) from None


def read_yaml(path, code):
    # The pinned Hermes image ships its own YAML reader and ruamel.yaml, not
    # PyYAML. Use the runtime's parser so its policy and this check agree.
    try:
        if (CORE / "utils.py").is_file() or (CORE / "utils").is_dir():
            from utils import fast_safe_load
        else:
            from yaml import safe_load as fast_safe_load
        value = fast_safe_load(read_file(path, code))
    except (ImportError, ValueError, TypeError):
        raise Refused(code) from None
    except Exception as error:
        if isinstance(error, Refused):
            raise
        raise Refused(code) from None
    require(isinstance(value, dict), code)
    return value


def read_env(path, code):
    values = {}
    for item in parse_stream(io.StringIO(read_file(path, code))):
        require(not item.error, code)
        if item.key is None:
            continue
        if item.key.startswith(("FEISHU_", "GATEWAY_")):
            require(item.key not in values, code)
        values[item.key] = (item.value or "").strip()
    return values


def check_env(values):
    for name in ("FEISHU_APP_ID", "FEISHU_APP_SECRET"):
        token = values.get(name, "")
        require(token and not re.search(r"[\s$<>]", token), 20)
    users = values.get("FEISHU_ALLOWED_USERS", "").split(",")
    require(all(re.fullmatch(r"ou_[a-zA-Z0-9_-]+", user.strip()) for user in users), 20)
    for name, expected in FIXED.items():
        require(values.get(name, expected).lower() == expected, 20)
    # A global allowlist can expand the approved principals for this platform.
    for name in ("GATEWAY_ALLOWED_USERS", "HERMES_PROFILE", "HERMES_REMOTE_CONFIG_URL",
                 "FEISHU_GROUP_RULES", "HERMES_MANAGED_DIR"):
        require(not values.get(name), 20)
    for name in ("HERMES_YOLO_MODE", "HERMES_ACCEPT_HOOKS"):
        require(values.get(name, "").lower() in ("", "0", "false", "no"), 20)
    return [user.strip() for user in users]


def check_personal(config):
    # New instance only. Keep model/provider choices, never import a private
    # shell setup, alternate user gate, or an external action dispatcher.
    for key in ("mcp_servers", "quick_commands", "hooks", "command_allowlist"):
        require(not config.get(key), 21)
    gateway = config.get("gateway") or {}
    require(isinstance(gateway, dict), 21)
    for section in [config, gateway, config.get("platforms") or {}, gateway.get("platforms") or {}]:
        require(isinstance(section, dict) and not section.get("allow_all_users"), 21)
        feishu = section.get("feishu") or {}
        require(isinstance(feishu, dict) and feishu.get("enabled") is not False, 21)
        for settings in [feishu, feishu.get("extra") or {}]:
            require(isinstance(settings, dict), 21)
            for field in ("group_rules", "admins", "allow_from", "group_allow_from",
                          "allowed_users", "allow_all_users", "group_allowed_users",
                          "channel_overrides", "default_group_policy"):
                require(not settings.get(field), 21)
            require(settings.get("require_mention", True) is True, 21)
            for key, expected in (("allow_bots", "none"), ("connection_mode", "websocket"),
                                  ("group_policy", "allowlist")):
                require(settings.get(key, expected) == expected, 21)
    for name, data in (config.get("platforms") or {}).items():
        if name != "feishu" and isinstance(data, dict):
            require(not data.get("enabled"), 21)
    require("feishu" not in ((config.get("plugins") or {}).get("disabled") or []), 22)


def check_policy(config):
    require("feishu" in config.get("plugins", {}).get("enabled", []), 24)
    require(config.get("platforms", {}).get("feishu", {}).get("enabled") is True, 24)
    require("lab_shell" in config.get("plugins", {}).get("enabled", []), 24)
    require(config.get("platform_toolsets", {}).get("feishu") == ["lab_shell"], 24)
    require(config.get("tools",{}).get("tool_search",{}).get("enabled") in ("off",False),24)
    model = config.get("model") or {}
    require(model.get("provider") == "custom" and model.get("default") == "labrelay-local", 24)
    require(model.get("base_url") == "http://127.0.0.1:18761/v1", 24)
    require(config.get("gateway", {}).get("allow_all_users") is False, 24)
    require(config.get("gateway", {}).get("multiplex_profiles") is False, 24)
    require(config.get("webapp", {}).get("enabled") is False, 24)
    for name in ("api_server", "webhook"):
        require(config.get("platforms", {}).get(name, {}).get("enabled") is False, 24)
    require(config.get("group_sessions_per_user") is True, 24)
    require(config.get("thread_sessions_per_user") is True, 24)
    require(config.get("memory", {}).get("memory_enabled") is False, 24)
    require(config.get("memory", {}).get("user_profile_enabled") is False, 24)
    require(config.get("approvals", {}).get("mode") == "manual", 24)
    require(config.get("plugins", {}).get("auto_apply") is False, 24)
    extra = config.get("platforms", {}).get("feishu", {}).get("extra", {})
    for scope in ("", "group_"):
        require(extra.get(scope + "allow_admin_from") == LOCAL_ONLY, 24)
        require(extra.get(scope + "user_allowed_commands") == [], 24)
    require(extra.get("allow_bots") == "none" and extra.get("require_mention") is True, 24)
    require(extra.get("connection_mode") == "websocket" and extra.get("group_policy") == "allowlist", 24)


def check_files(home, managed):
    values = read_env(home / ".env", 20)
    users = check_env(values)
    check_personal(read_yaml(home / "config.yaml", 21))
    require(not (home / "gateway.json").exists(), 21)
    require(not (home / "active_profile").exists() or
            read_file(home / "active_profile", 21).strip() in ("", "default"), 21)
    official = CORE / "plugins" / "feishu" / "plugin.yaml"
    # A leftover user plugin can override the image even if it reports the
    # same version. Refuse it without modifying the owner's previous files.
    personal = home / "plugins" / "feishu"
    require(not personal.exists() and not personal.is_symlink(), 22)
    local_shell = home / "plugins" / "lab_shell"
    require(not local_shell.exists() and not local_shell.is_symlink(), 22)
    plugin = read_yaml(official, 22)
    require(plugin.get("name") == "feishu" and str(plugin.get("version")) == "2.0.1", 22)
    soul = read_file(home / "SOUL.md", 23).strip()
    require(soul and len(soul) <= 262144, 23)
    require(read_env(managed / ".env", 24) == FIXED, 24)
    check_policy(read_yaml(managed / "config.yaml", 24))
    return users, soul


def check_runtime():
    require(os.geteuid() != 0 and os.environ.get("HERMES_HOME") == str(HOME), 24)
    os.environ["HERMES_MANAGED_DIR"] = str(MANAGED)
    if os.environ.get("LABTWIN_CUSTOM_HERMES")=="1":
        # The owner can install extra Python packages for a custom gateway.
        # Never load this path during registration or the pristine fallback.
        extra=Path("/run/lab-work/.labtwin-python/lib")/f"python{sys.version_info.major}.{sys.version_info.minor}"/"site-packages"
        if extra.is_dir():
            sys.path.append(str(extra))
            os.environ["PYTHONPATH"]=os.pathsep.join(filter(None,(os.getenv("PYTHONPATH"),str(extra))))
    sys.path.insert(0, str(CORE))
    users, soul = check_files(HOME, MANAGED)
    # Eagerly seed the plugin's activation keys before the first discovery pass.
    # Docker does not put host secrets in the container's inspectable env.
    raw = read_env(HOME / ".env", 20)
    for key in ("FEISHU_APP_ID", "FEISHU_APP_SECRET", "FEISHU_ALLOWED_USERS", "FEISHU_DOMAIN"):
        if raw.get(key):
            os.environ[key] = raw[key]
    # Mirror Hermes' own loader. If a release changes the contract, an empty
    # managed scope must not silently grant default tools.
    from hermes_cli.config import load_config_readonly
    from hermes_cli.managed_scope import load_managed_env, load_managed_config
    from hermes_cli.profile_env import load_env_file
    from tools.toolsets import _get_platform_tools
    from agent.prompt_builder import load_soul_md
    # A freshly mounted home must have both the platform and the matching SDK.
    from importlib.metadata import version
    from importlib.util import find_spec
    require(find_spec("lark_oapi") and find_spec("requests_toolbelt"), 22)
    require(version("lark-oapi") == "1.7.5" and version("requests-toolbelt") == "1.0.0", 22)
    from gateway.config_loader import read_yaml_layers

    check_policy(load_managed_config(strict=True))
    check_policy(read_yaml_layers(HOME, strict_managed=True))
    require(load_managed_env() == FIXED, 24)
    require(check_env(load_env_file(HOME / ".env")) == users, 20)
    config = load_config_readonly()
    check_policy(config)
    require(load_soul_md(home_override=HOME) == soul, 23)
    from hermes_cli.plugins import discover_plugins
    from gateway.config import load_gateway_config
    from gateway.platform_registry import platform_registry
    discover_plugins()
    require(set(_get_platform_tools(config, "feishu")) == {"lab_shell"}, 24)
    from tools.registry import registry
    require(all(registry.get_entry(t) is not None for t in ("lab_shell", "lab_reference", "lab_feishu", "lab_delegate", "lab_computer", "lab_host", "lab_mcp", "lab_instrument", "lab_report", "lab_answer")), 24)
    from hermes_cli.lifecycle import has_hook
    require(has_hook("post_gateway_admission"), 24)
    gateway = load_gateway_config(strict=True)
    entry = platform_registry.get("feishu")
    require(entry is not None and entry.check_fn(), 22)
    enabled = [p for k, p in gateway.platforms.items() if k.value == "feishu" and p.enabled]
    require(len(enabled) == 1 and enabled[0].extra.get("app_id") == raw["FEISHU_APP_ID"], 22)
    require(enabled[0].extra.get("app_secret") == raw["FEISHU_APP_SECRET"], 22)


def record_bundled_platform():
    """Hermes 1.0.4 migration discovery looks under HOME/plugins only.
    Record the already loaded, version-checked image plugin in this dedicated
    profile. Preserve the previous install records and all user settings."""
    from hermes_cli.config import atomic_config_write, read_user_config_raw
    from hermes_cli.left_core_migration.migrate import _INSTALLED_KEY
    path = HOME / "config.yaml"
    cfg = read_user_config_raw(path)
    require(isinstance(cfg, dict), 21)
    entries = cfg.get(_INSTALLED_KEY, [])
    require(isinstance(entries, list), 21)
    if "feishu" not in entries:
        cfg[_INSTALLED_KEY] = [*entries,"feishu"]
        atomic_config_write(path, cfg)


def renew_instructions():
    """Hermes keeps the instructions and the catalog that a conversation began with. After an update every conversation
    takes over the new ones on its next turn. Otherwise it goes on looking for entries that are gone."""
    import hashlib
    from persistence_assembly import open_persistence, profile_scope
    now = hashlib.sha256((HOME / "SOUL.md").read_bytes() + (MANAGED / "config.yaml").read_bytes()).hexdigest()
    mark = HOME / "labtwin-instructions.sha256"
    if not (HOME / "state.db").is_file() or mark.is_file() and mark.read_text() == now:
        return
    with open_persistence(profile_scope(home=HOME), eager=True) as store:
        store.sessions.request_prompt_refresh()
    mark.write_text(now)


def main(args):
    try:
        require(args in ([], ["--check"]), 25)
        with open(os.devnull, "w") as sink, contextlib.redirect_stdout(sink), contextlib.redirect_stderr(sink):
            check_runtime()
            office=next(mod for name,mod in list(sys.modules.items()) if name.endswith(".lab_shell.feishu_actions"))
            office.bootstrap()
            if not args:
                record_bundled_platform()
                with contextlib.suppress(Exception):  # The old instructions are no reason not to start.
                    renew_instructions()
    except Refused as error:
        code = error.args[0]
    except Exception:
        code = 25
    else:
        print("LABRELAY_OK", flush=True)
        if args == ["--check"]:
            return 0
        gateway = str(CORE / ".venv/bin/hermes")
        os.environ["LABRELAY_GATEWAY"] = "1"
        os.execv(gateway, [gateway, "gateway", "run", "--no-supervise"])
        return 25
    print("LABRELAY_" + ERRORS[code], flush=True)
    return code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
