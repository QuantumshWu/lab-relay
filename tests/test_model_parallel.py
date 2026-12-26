"""Run python -B tests/test_model_parallel.py without Docker, Feishu or CLI credentials."""
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
from pathlib import Path
import queue
import socket
import subprocess
import sys
import threading
import time
import unittest
from unittest.mock import Mock, patch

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

    def test_a_caller_that_hangs_up_ends_its_command(self):
        bridge = p.Bridge(1, queue_timeout=5)
        pairs = [socket.socketpair() for _ in range(5)]
        sent = queue.Queue()
        def call(sock):
            p.ACTIVE.caller = sock
            return bridge.exchange({"type": "job", "timeout": 60})
        with patch.object(p, "send_frame", sent.put), ThreadPoolExecutor(6) as pool:
            pool.submit(bridge.write_owner, Mock())  # The same way to the computer as in the robot.
            tasks = []
            for here, _ in pairs:
                tasks.append(pool.submit(call, here))
                time.sleep(.05)
            running = [sent.get(timeout=2)["request_id"] for _ in range(4)]
            pairs[4][1].shutdown(socket.SHUT_WR)  # It still waits for a place.
            with self.assertRaises(ConnectionError):
                tasks[4].result(timeout=3)
            pairs[1][1].shutdown(socket.SHUT_WR)  # It runs. It has ended when the computer says so, not before.
            self.assertEqual(sent.get(timeout=2), {"type": "cancel", "request_id": running[1]})
            time.sleep(.7)
            self.assertFalse(tasks[1].done())
            bridge.accept({"request_id": running[1], "error": "ended"})
            self.assertEqual(tasks[1].result(timeout=2)["error"], "ended")
            for n in (0, 2, 3):
                bridge.accept({"request_id": running[n], "status": 0})
                self.assertEqual(tasks[n].result(timeout=2)["status"], 0)
            self.assertTrue(sent.empty())
            bridge.close()
        self.assertFalse(bridge.pending or bridge.job_waiting)
        for pair in pairs:
            for sock in pair: sock.close()

    def test_only_advertised_tools_can_be_called(self):
        live=p.Live();self.addCleanup(setattr,p.ACTIVE,"current",None)
        for action, field in (("report", "source"), ("computer", "task"), ("host", "command"), ("mcp", "request"), ("instrument","request")):
            with patch.object(p, "exchange", return_value={"action": action, "value": "单独任务"}) as asked:
                body = message("测试", ["lab_" + action])
                # On the PC only for whom the owner has allowed it.
                for reach in ("","programs","all"):
                    p.ACTIVE.current=live;live.reach=reach
                    allowed=action=="report" or reach=="all" or reach=="programs" and action=="instrument"
                    if allowed:reply, finish = p.completion(body)
                    else:
                        with self.assertRaises(ValueError):p.completion(body)
                    self.assertEqual(asked.call_args.args[0][action],allowed)
                call = reply["tool_calls"][0]["function"]
                self.assertEqual(finish, "tool_calls")
                self.assertEqual(call["name"], "lab_" + action)
                self.assertEqual(json.loads(call["arguments"]), {field: "单独任务",**({"files":[]} if action=="computer" else {})})
                body["tool_choice"] = "none"
                with self.assertRaises(ValueError):
                    p.completion(body)
                with self.assertRaises(ValueError):
                    p.completion(message("子任务", ["lab_shell"]))

    def test_a_sub_agent_can_read_what_was_said_and_the_pc_knows_the_conversation(self):
        live=p.Live();live.reach="all";live.place="b"*64;p.ACTIVE.current=live;self.addCleanup(setattr,p.ACTIVE,"current",None)
        body=message("",["lab_host"]);body["messages"]=[{"role":"system","content":"规则"},{"role":"user","content":"<sent>周六 17:47</sent>\n那你测一下延迟"},
            {"role":"assistant","content":"先读一次。","tool_calls":[{"function":{"name":"lab_host","arguments":'{"command":"python laser.py\\nlab_x"}'}}]},
            {"role":"tool","content":"80 MHz"},{"role":"assistant","content":"测完了，12 ms。\n\n<delivery>{\"files\":[],\"to\":0}</delivery>"},{"role":"user","content":"另一台呢？"}]
        with patch.object(p,"exchange",return_value={"action":"host","value":"Get-Date","seconds":30}) as asked:step=p.completion(body)[0]
        self.assertEqual([asked.call_args.args[0][k] for k in ("scope","patient")],["b"*64,True])
        self.assertEqual(json.loads(step["tool_calls"][0]["function"]["arguments"]),{"command":"Get-Date","seconds":30})
        with patch.dict(p.ROUTES,{"0"*32:live}):self.assertEqual(p.flow("0"*32,"chat"),{"chat":"person: 那你测一下延迟\n\nrobot: 先读一次。\n\nrobot: 测完了，12 ms。\n\nperson: 另一台呢？"})
        self.assertEqual(p.flow("1"*32,"chat"),{"chat":""})

    def test_a_task_on_the_pc_waits_for_nobody_and_shows_what_it_does(self):
        bridge=p.Bridge(1)
        here,there=socket.socketpair();self.addCleanup(there.close)
        def ask(op,caller=None):
            p.ACTIVE.caller=caller
            return bridge.exchange({"type":"job","target":"computer","op":op,"task":"a"*12,"command":"x","timeout":0})
        with ThreadPoolExecutor(4) as pool:
            for _ in range(4):bridge.pending[str(_)]=("job",None)  # All places for calculations are taken.
            run=pool.submit(ask,"run",here)
            first=bridge.outgoing.get(timeout=2)
            self.assertTrue(first["live"])
            bridge.accept({"request_id":first["request_id"],"event":"preview","shown":{"words":["现在是 5 MHz。"],"doing":""}})
            with patch.object(p,"bridge",bridge,create=True):self.assertEqual(p.flow("0"*32,"pc")["pc"]["a"*12]["words"],["现在是 5 MHz。"])
            told=pool.submit(ask,"tell")
            second=bridge.outgoing.get(timeout=2)
            bridge.accept({"request_id":second["request_id"],"told":True})
            self.assertEqual(told.result(2)["told"],True)
            # Nobody waits any more. The PC is not told to stop anything.
            here.close()
            with self.assertRaises(ConnectionError):run.result(3)
            self.assertTrue(bridge.outgoing.empty())
            self.assertEqual((bridge.tasks,bridge.shown),({},{}))
            # It goes on there. Who asks for it again sees it like the first one.
            again=pool.submit(ask,"wait")
            third=bridge.outgoing.get(timeout=2)
            self.assertEqual((third["op"],third["live"],list(bridge.tasks.values())),("wait",True,["a"*12]))
            bridge.accept({"request_id":third["request_id"],"report":"fertig"})
            self.assertEqual(again.result(2)["report"],"fertig")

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
                self.assertEqual(p.convert(child)[1]["coder"],agent)
                with self.assertRaises(ValueError):p.completion(child)
            with patch.object(p,"exchange",return_value={"action":agent,"value":'{"chat":false,"task":"check"}'}):
                call=p.completion(message("test",["lab_delegate"]))[0]["tool_calls"][0]["function"]
                self.assertEqual(json.loads(call["arguments"]),{"task":"check","agent":agent,"chat":False})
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

    def post(self, body, path="/v1/chat/completions", headers={}):
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=6)
        try:
            connection.request("POST", path, json.dumps(body).encode(), headers)
            response = connection.getresponse()
            raw = response.read().decode()
            if not body.get("stream"):return response.status, json.loads(raw)
            *parts, end = [line[6:] for line in raw.splitlines() if line]
            self.assertEqual(end, "[DONE]")
            return response.status, [json.loads(part) for part in parts]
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
            self.assertNotIn("usage", body)
            status, body = ask({"action": "error", "message": said}, labtwin_coder="codex", labtwin_research=True)
            self.assertEqual((status, body), (200, {"labtwin_error": said + "不要重复有副作用的任务。"}))
            self.assertEqual(ask({"action": "answer"})[0], 502)
            self.assertEqual(ask(None)[0], 502)

    def test_the_size_of_a_step_reaches_hermes_with_every_kind_of_answer(self):
        # Hermes reads usage from the answer or from any chunk of the stream. A number that nobody said must not look like a zero.
        whole = {"prompt_tokens": 8604, "completion_tokens": 70, "total_tokens": 8674,
                 "prompt_tokens_details": {"cached_tokens": 8000, "cache_write_tokens": 600}}
        sizes = (({"input": 8604, "cached": 8000, "written": 600, "output": 70}, whole), ({"input": 50}, {"prompt_tokens": 50}), (None, None))
        two = {"X-LabTwin-Turn": "a" * 32, "X-LabTwin-Open": "0,3"}  # Two messages are open, so the answer becomes a tool call.
        with ThreadPoolExecutor(1) as pool:
            for action, tools, headers, name in (("answer", [], {}, None), ("shell", ["lab_shell"], {}, "lab_shell"),
                                                 ("answer", ["lab_answer"], two, "lab_answer")):
                for size, usage in sizes:
                    for stream in (False, True):
                        with self.subTest(action=action, name=name, size=size, stream=stream):
                            job = pool.submit(self.post, {**message("你好", tools), "stream": stream}, headers=headers)
                            key = self.inbox.get(timeout=3)["request_id"]
                            self.send({"request_id": key, "action": action, "value": "完成", **({"usage": size} if size else {})})
                            body = job.result(timeout=4)[1]
                            parts = body if stream else [body]
                            said = parts[0]["choices"][0]["delta" if stream else "message"]
                            self.assertEqual(said["tool_calls"][0]["function"]["name"] if name else said["content"], name or "完成")
                            self.assertEqual([part["usage"] for part in parts if "usage" in part], [usage] if usage else [])
                            self.assertEqual(parts[-1]["choices"][0]["finish_reason"], "tool_calls" if name else "stop")

    def test_compile_validates_source_before_forwarding(self):
        for bad in (None, "", "文" * 50001):
            status, result = self.post({"source": bad}, "/v1/compile")
            self.assertFalse(result["ok"])
            self.assertEqual(status, 400)
        self.assertTrue(self.inbox.empty())


if __name__ == "__main__":
    unittest.main(verbosity=2)
