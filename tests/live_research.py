"""One real Hermes -> Codex -> isolated work calculation. Disposable QA only.

Pipe this file to /opt/hermes/.venv/bin/python -B -u - as hermes in the
network-less QA gateway. The loopback provider and QA work socket must be live.
No Feishu transport is connected, even for progress messages.
"""
import json
import math
import os
from pathlib import Path
import re
import sys
import time
from unittest.mock import patch
import uuid


USER = "ou_permitted_fixture"
QUESTION = """请直接调用 lab_delegate 委托编程助手，用 Python 实际求解含失谐和自发辐射的二能级拉比振荡。
初态为基态，矩形脉冲，Ω/(2π)=100 kHz、Δ/(2π)=60 kHz、Γ/(2π)=20 kHz。
只有激发态回到基态的自发辐射，无额外退相干。用 Lindblad 主方程或等价光学 Bloch 方程，
求 5 μs 时的激发概率。再令 Γ=0 做一次数值求解，与同样失谐下的无耗散解析解比较并检查误差。
请将以下验收要求完整转交给编程助手：计算程序必须实际运行，在标准输出打印两种概率
P5 和 CLOSED5，均为 0 到 1 的小数，至少保留六位小数。子任务和最终回复均请列出两种
结果，说明单位与校验方法。不画图、不写报告、不发送文件、不调用飞书。"""

# Independent oracle from exponentiating the density-matrix Liouvillian.
# These expected outputs never appear in either model prompt.
OPEN = 0.55650152
CLOSED = math.sin(math.pi * 0.5 * math.sqrt(1.36)) ** 2 / 1.36


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def matches(text, expected, tol):
    """Allow equivalent probability and percent notation, including TeX."""
    numbers = re.findall(r"(?<![\d.])(\d*\.\d+(?:[Ee][+-]?\d+)?)\s*(%?)",
                         text.replace(r"\%", "%").replace("％", "%"))
    return any(abs(float(n) / (100 if pct else 1) - expected) <= tol for n, pct in numbers)


def main():
    require(os.getenv("LABRELAY_TEST_ONLY") == "sealed-fixture", "Requires sealed-fixture opt-in")
    require(os.geteuid() != 0 and os.getenv("HERMES_HOME") == "/opt/data", "Use the QA hermes user and home")
    require({p.name for p in Path("/sys/class/net").iterdir()} == {"lo"}, "Requires network_mode: none")
    sys.path[:0] = ["/opt/lab/policy", "/opt/hermes"]
    import guard

    env = guard.read_env(Path("/opt/data/.env"), 20)
    require(env.get("FEISHU_APP_ID") == "cli_fixture" and env.get("FEISHU_ALLOWED_USERS") == USER,
            "Refusing non-fixture identity or audience")
    require(Path("/run/lab-work/command.sock").is_socket(), "Start the matching QA work service")
    guard.check_runtime()
    from gateway.config import load_gateway_config
    from gateway.platforms.event import MessageEvent
    from gateway.session import SessionSource, build_session_key
    from gateway.session_context import set_session_vars, clear_session_vars
    from hermes_cli.config import load_config_readonly
    from hermes_cli.runtime_provider import resolve_runtime_provider
    from run_agent import AIAgent
    from tools.registry import registry
    from tools.toolsets import _get_platform_tools

    cfg = load_config_readonly()
    tools = _get_platform_tools(cfg, "feishu")
    require(set(tools) == {"lab_shell"}, "Managed Feishu toolset did not load")
    gateway = load_gateway_config(strict=True)
    platform = next(k for k, v in gateway.platforms.items() if k.value == "feishu" and v.enabled)
    route = resolve_runtime_provider()
    require(route["base_url"] == "http://127.0.0.1:18761/v1" and route["api_mode"] == "chat_completions",
            "Model route is not the local LabTwin provider")
    entry = registry.get_entry("lab_delegate")
    require(entry and entry.toolset == "lab_shell", "Missing registered lab_delegate tool")
    research = sys.modules[entry.handler.__module__]
    delivery = research.delivery
    delegate, execute, post = entry.handler, research.run, research.post
    source = SessionSource(platform=platform, chat_id="oc_qa_" + uuid.uuid4().hex,
                           chat_type="dm", user_id=USER, user_name="QA")
    event = MessageEvent(text=QUESTION, source=source, message_id="om_qa_" + uuid.uuid4().hex)
    key, sid = build_session_key(source), uuid.uuid4().hex
    tokens = set_session_vars(platform="feishu", chat_type=source.chat_type, chat_id=source.chat_id,
                              user_id=USER, user_name=source.user_name, message_id=event.message_id,
                              session_key=key, session_id=sid, turn_event=event, async_delivery=False)
    turn = delivery.begin(event)
    calls, runs, forbidden = [], [], []
    started = time.monotonic()

    def observed_shell(args, **kwargs):
        ctx = kwargs.get("ctx", {})
        require(delivery.find(ctx) is turn, "Delegate lost the active synthetic session")
        task = args.get("task", "")
        require(re.fullmatch(r"analysis-[0-9a-f]{12}", task), "No isolated analysis workspace")
        raw = execute(args, **kwargs)
        result = json.loads(raw)
        runs.append((task, result))
        print("work", len(runs), "exit", result.get("status"), "timeout", bool(result.get("timed_out")),
              "error", result.get("error", ""), flush=True)
        return raw

    def observed_post(path, data, timeout):
        # The plugin turns transport exceptions into a short user-facing error.
        # Keep the failure class and HTTP status for QA, never request bodies.
        try:
            return post(path, data, timeout)
        except Exception as exc:
            print("Child provider:", type(exc).__name__, getattr(exc, "code", ""), flush=True)
            raise

    def observed_delegate(args, **kwargs):
        print("lab_delegate", len(calls) + 1, flush=True)
        try:
            require(delivery.find(research.current()) is turn, "Wrong delivery turn")
        except Exception as exc:
            print("No authorized active turn at delegate entry:", type(exc).__name__, flush=True)
            raise
        raw = delegate(args, **kwargs)
        calls.append(json.loads(raw))
        return raw

    def no_send(args, **kwargs):
        forbidden.append(True)
        return json.dumps({"error": "Feishu is disabled in this QA turn."})

    try:
        require(research.current()["message_id"] == event.message_id, "Plugin cannot resolve synthetic turn")
        with patch.object(entry, "handler", observed_delegate), patch.object(research, "run", observed_shell), \
                patch.object(research, "post", observed_post), \
                patch.object(registry.get_entry("lab_feishu"), "handler", no_send):
            agent = AIAgent(model=cfg["model"]["default"], provider=route["provider"],
                            api_mode=route["api_mode"], base_url=route["base_url"], api_key=route["api_key"],
                            enabled_toolsets=tools, disabled_toolsets=cfg["agent"]["disabled_toolsets"],
                            ephemeral_system_prompt=cfg["agent"]["system_prompt"], skip_memory=True,
                            skip_background_review=True, quiet_mode=True, max_iterations=8,
                            session_id=sid, gateway_session_key=key, platform="feishu", user_id=USER,
                            chat_type=source.chat_type, chat_id=source.chat_id, user_name=source.user_name)
            try:
                require(any(t.get("function", {}).get("name") == "lab_delegate" for t in agent.tools),
                        "Registry contains lab_delegate but AIAgent does not expose it")
                result = agent.run_conversation(user_message=event.text, task_id=sid)
            finally:
                agent.close()
    finally:
        clear_session_vars(tokens)
        with delivery.GUARD:
            delivery.TURNS.pop((source.chat_id, event.message_id), None)
        print(f"calls={len(calls)} work_runs={len(runs)} Feishu_attempts={len(forbidden)} "
              f"elapsed={time.monotonic() - started:.1f}s", flush=True)

    require(not forbidden, "Model attempted Feishu access despite explicit no-send request")
    require(not result.get("failed"), "Hermes failed: " + str(result.get("error", "no error detail"))[:300])
    require(calls, "AIAgent answered without lab_delegate")
    require(runs, "Delegate never executed work: " + str([c.get("error") for c in calls])[:300])
    # A corrected retry may pass. Do not combine evidence from unrelated delegates.
    verified = False
    for call in calls:
        work = [r for ticket, r in runs if ticket == call.get("task_id")]
        codes = [r.get("status") for r in work]
        if not work or not call.get("executed") or call.get("exit_codes") != codes or codes[-1] != 0:
            continue
        output = "\n".join(r.get("output", "") for r in work if r.get("status") == 0 and not r.get("timed_out"))
        if all(matches(output, p, 2e-6) for p in (OPEN, CLOSED)):
            verified = True
            break
    if not verified:
        print("Delegate results:", [(c.get("error"), c.get("exit_codes")) for c in calls])
        print("Last QA work output:", runs[-1][1].get("output", "")[-360:])
        raise RuntimeError("Missing successful task or incorrect independent open/closed numerical checks")
    final = result.get("final_response") or ""
    require(all(matches(final, p, 6e-5) for p in (OPEN, CLOSED)),
            "Final response lost the verified populations: " + final[:360])
    print(f"PASS: Hermes lab_delegate, P5≈{OPEN:.6f}, CLOSED5≈{CLOSED:.6f}, no Feishu transport")


if __name__ == "__main__":
    main()
