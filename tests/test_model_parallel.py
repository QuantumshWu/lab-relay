"""Run python -B tests/test_model_parallel.py without Docker, Feishu or CLI credentials."""
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
from pathlib import Path
import queue
import subprocess
import sys
import threading
import unittest
from unittest.mock import patch

POLICY = Path(__file__).resolve().parents[1] / "assets" / "runtime" / "policy"
sys.path.insert(0, str(POLICY))
import provider as p


def message(label, tools=()):
    return {"messages": [{"role": "user", "content": label}],
            "tools": [{"type": "function", "function": {"name": name}} for name in tools]}


class Multiplex(unittest.TestCase):
    def test_timeout_drops_late_result_and_admits_next(self):
        bridge = p.Bridge(1, queue_timeout=.1, reply_timeout=.2)
        with ThreadPoolExecutor(2) as pool:
            first = pool.submit(bridge.exchange, {"type": "completion"})
            old = bridge.outgoing.get(timeout=2)["request_id"]
            with self.assertRaises(TimeoutError):
                first.result(timeout=2)
            bridge.reply_timeout = 2
            next_call = pool.submit(bridge.exchange, {"type": "completion"})
            new = bridge.outgoing.get(timeout=2)["request_id"]
            self.assertNotEqual(old, new)
            bridge.accept({"request_id": old, "value": "stale"})
            with self.assertRaises(p.Busy):
                bridge.exchange({"type": "completion"})
            bridge.accept({"request_id": new, "value": "valid"})
            bridge.accept({"request_id": new, "value": "duplicate"})
            self.assertEqual(next_call.result(timeout=2), {"value": "valid"})
        self.assertFalse(bridge.pending)
        self.assertFalse(bridge.waiting)

    def test_disconnect_releases_active_and_waiting_callers(self):
        bridge = p.Bridge(1, queue_timeout=2, reply_timeout=2)
        with ThreadPoolExecutor(2) as pool:
            active = pool.submit(bridge.exchange, {"type": "completion"})
            bridge.outgoing.get(timeout=1)
            waiting = pool.submit(bridge.exchange, {"type": "completion"})
            bridge.close()
            for task in (waiting, active):
                with self.assertRaises(ConnectionError):
                    task.result(timeout=1)
        self.assertFalse(bridge.pending)

    def test_only_advertised_tools_can_be_called(self):
        for action, field in (("report", "source"), ("host", "command"),("instrument","request")):
            with patch.object(p, "exchange", return_value={"action": action, "value": "单独任务"}):
                body = message("测试", ["lab_" + action])
                reply, finish = p.completion(body)
                call = reply["tool_calls"][0]["function"]
                self.assertEqual(finish, "tool_calls")
                self.assertEqual(call["name"], "lab_" + action)
                self.assertEqual(json.loads(call["arguments"]), {field: "单独任务"})
                body["tool_choice"] = "none"
                with self.assertRaises(ValueError):
                    p.completion(body)
                with self.assertRaises(ValueError):
                    p.completion(message("子任务", ["lab_shell"]))

    def test_selected_tool_is_preserved_and_a_child_cannot_delegate(self):
        for agent in ("codex","claude"):
            with patch.object(p,"exchange",return_value={"action":agent,"value":"check"}):
                body=message("test",["lab_delegate"])
                reply,finish=p.completion(body)
                call=reply["tool_calls"][0]["function"]
                self.assertEqual(finish,"tool_calls")
                self.assertEqual(call["name"],"lab_delegate")
                self.assertEqual(json.loads(call["arguments"]),{"task":"check","agent":agent})
                body.update(labtwin_coder=agent,labtwin_research=True)
                with self.assertRaises(ValueError):p.convert(body)
                child=message("child",["lab_shell"])
                child.update(labtwin_coder=agent,labtwin_research=True)
                self.assertEqual(p.convert(child)["coder"],agent)
                with self.assertRaises(ValueError):p.completion(child)
        with self.assertRaises(ValueError):
            p.convert(dict(message("test",["lab_shell"]),labtwin_coder="other",labtwin_research=True))


class HTTPBridge(unittest.TestCase):
    """Real Python HTTP server + real pipe protocol, with a simulated owner."""
    def setUp(self):
        self.proc = subprocess.Popen(
            [sys.executable, "-B", "-u", "-c", "import provider; provider.serve(0)"],
            cwd=POLICY, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(self.stop)
        self.inbox = queue.Queue()
        def read():
            for line in self.proc.stdout:
                self.inbox.put(json.loads(line))
        self.reader = threading.Thread(target=read, daemon=True)
        self.reader.start()
        self.assertEqual(self.inbox.get(timeout=5), {"type": "ready", "version": 2})
        self.send({"type": "configure", "version": 2, "parallelism": 4})
        started = self.inbox.get(timeout=3)
        self.assertEqual(started["type"], "started")
        self.port = started["port"]

    def send(self, data):
        self.proc.stdin.write((json.dumps(data) + "\n").encode())
        self.proc.stdin.flush()

    def stop(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
            self.fail("provider did not stop on disconnect")
        finally:
            self.reader.join(timeout=2)
            self.proc.stdout.close()

    def post(self, body, path="/v1/chat/completions"):
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=6)
        try:
            connection.request("POST", path, json.dumps(body).encode())
            response = connection.getresponse()
            return response.status, json.loads(response.read())
        finally:
            connection.close()

    def test_four_models_plus_compiler_reverse_replies_and_fifth_model_waits(self):
        with ThreadPoolExecutor(6) as pool:
            jobs = [pool.submit(self.post, message(str(n))) for n in range(4)]
            frames = [self.inbox.get(timeout=3) for _ in range(4)]
            self.assertEqual(len({f["request_id"] for f in frames}), 4)
            fifth = pool.submit(self.post, message("fifth"))
            other = pool.submit(self.post, {"source": "LaTeX 测试"}, "/v1/compile")
            compile_frame = self.inbox.get(timeout=2)
            self.assertEqual(compile_frame["type"], "compile")
            self.assertEqual(compile_frame["source"], "LaTeX 测试")
            with self.assertRaises(queue.Empty):
                self.inbox.get(timeout=.15)
            for i, frame in enumerate(reversed(frames)):
                n = frame["messages"][0]["content"]
                self.send({"request_id": frame["request_id"], "action": "answer", "value": "答" + n})
                if i == 0:
                    fifth_frame = self.inbox.get(timeout=2)
                    self.assertEqual(fifth_frame["messages"][0]["content"], "fifth")
                    self.send({"request_id": fifth_frame["request_id"], "action": "answer", "value": "第五个"})
            self.assertEqual(fifth.result(timeout=3)[1]["choices"][0]["message"]["content"], "第五个")
            self.send({"request_id": compile_frame["request_id"], "ok": True, "pdf": "JVBERg=="})
            self.assertEqual(other.result(timeout=3), (200, {"ok": True, "pdf": "JVBERg=="}))
            for n, job in enumerate(jobs):
                status, response = job.result(timeout=3)
                self.assertEqual(status, 200)
                self.assertEqual(response["choices"][0]["message"]["content"], f"答{n}")

    def test_only_a_broken_or_lost_reply_is_an_http_error(self):
        said = "CLI 登录不可用或已过期。请在本机独立打开对应 CLI，完成登录后重试。"
        with ThreadPoolExecutor(1) as pool:
            def ask(reply, **more):
                job = pool.submit(self.post, {**message("你好", ["lab_shell"]), **more})
                key = self.inbox.get(timeout=3)["request_id"]
                if reply is None:self.proc.stdin.close()
                else:self.send({"request_id": key, **reply})
                return job.result(timeout=4)
            status, body = ask({"action": "error", "message": said})
            self.assertEqual((status, body["choices"][0]["finish_reason"]), (200, "stop"))
            self.assertTrue(body["choices"][0]["message"]["content"].startswith(said + "\n"))
            status, body = ask({"action": "error", "message": said}, labtwin_coder="codex", labtwin_research=True)
            self.assertEqual((status, body), (200, {"labtwin_error": said + "不要重复有副作用的任务。"}))
            self.assertEqual(ask({"action": "answer"})[0], 502)
            self.assertEqual(ask(None)[0], 502)

    def test_compile_validates_source_before_forwarding(self):
        for bad in (None, "", "文" * 50001):
            status, result = self.post({"source": bad}, "/v1/compile")
            self.assertFalse(result["ok"])
            self.assertEqual(status, 400)
        self.assertTrue(self.inbox.empty())


if __name__ == "__main__":
    unittest.main(verbosity=2)
