"""Offline protocol checks against the compiled Windows GUI executable.

    python tests/bridge_e2e.py
    python tests/bridge_e2e.py --exe dist/public/LabTwin.exe

All subprocess I/O is through anonymous pipes. This fixture only binds to IPv4
loopback, implements the desktop end of the authenticated wire protocol, and
never invokes a real assistant, the WebView, Docker, or Feishu.
"""
import argparse
import base64
import hashlib
import hmac
import json
import os
from pathlib import Path
import queue
import secrets
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import unittest


EXE = Path(__file__).resolve().parents[1] / "dist" / "public" / "LabTwin.exe"
TIMEOUT = 6
LIMIT = 512 * 1024


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def read_exact(sock, count):
    result = bytearray()
    while len(result) < count:
        part = sock.recv(count - len(result))
        if not part:
            raise AssertionError("Local bridge closed before sending a complete frame")
        result.extend(part)
    return bytes(result)


def tag(key, direction, nonce, body=b""):
    return hmac.digest(key, bytes([direction]) + nonce + body, hashlib.sha256)


def drain_lines(stream, events):
    try:
        for line in iter(stream.readline, b""):
            events.put(line)
    finally:
        events.put(None)


class BridgeE2E(unittest.TestCase):
    def setUp(self):
        self.assertTrue(EXE.is_file(), "Build the program before this test")
        scratch = tempfile.TemporaryDirectory(prefix="labrelay-stdio-test-")
        self.addCleanup(scratch.cleanup)
        listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.addCleanup(listener.close)
        listener.bind(("127.0.0.1", 0))
        listener.listen(4)
        listener.settimeout(TIMEOUT)
        self.listener = listener
        self.key = secrets.token_bytes(32)
        self.token = base64.urlsafe_b64encode(self.key).rstrip(b"=")
        # Never inherit an operator's CLI credentials or provider variables.
        env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "OS") if k in os.environ}
        env.update({
            "HOME": scratch.name, "TMPDIR": scratch.name,
            "USERPROFILE": scratch.name, "LOCALAPPDATA": scratch.name,
            "TEMP": scratch.name, "TMP": scratch.name,
            "LABRELAY_SESSION": f"{listener.getsockname()[1]}:{self.token.decode('ascii')}",
        })
        self.child = subprocess.Popen(
            [str(EXE), "--stdio-bridge"], env=env, cwd=scratch.name,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            close_fds=True,
        )
        self.addCleanup(self.cleanup_child)
        self.lines = queue.Queue()
        self.reader = threading.Thread(
            target=drain_lines, args=(self.child.stdout, self.lines), daemon=True,
        )
        self.reader.start()

    def cleanup_child(self):
        if self.child.poll() is None:
            self.child.kill()
            self.child.wait(TIMEOUT)
        for pipe in (self.child.stdin, self.child.stdout, self.child.stderr):
            pipe.close()

    def close_cleanly(self):
        self.child.stdin.close()
        self.assertEqual(self.child.wait(TIMEOUT), 0)
        self.reader.join(TIMEOUT)
        self.assertFalse(self.reader.is_alive())
        self.assertTrue(self.lines.get(timeout=TIMEOUT) is None, "Extra output on stdout")
        self.assertTrue(not self.child.stderr.read(), "Unexpected stderr output")

    def send(self, method, request_id=None, params=None, eol=b"\n"):
        req = {"jsonrpc": "2.0", "method": method}
        if request_id is not None:
            req["id"] = request_id
        if params is not None:
            req["params"] = params
        self.child.stdin.write(encode(req) + eol)
        self.child.stdin.flush()

    def response(self, expected_id):
        try:
            line = self.lines.get(timeout=TIMEOUT)
        except queue.Empty:
            self.fail("No flushed JSON-RPC response arrived through the stdout pipe")
        self.assertIsNotNone(line, "The desktop binary closed stdout unexpectedly")
        self.assertTrue(line.endswith(b"\n"), "Response missing newline")
        self.assertTrue(self.token not in line, "Session token exposed on stdout")
        reply = json.loads(line.decode("utf-8", errors="strict"))
        self.assertEqual(reply["jsonrpc"], "2.0")
        self.assertEqual(reply["id"], expected_id)
        return reply

    def call(self, request_id, name, args):
        self.send("tools/call", request_id, {"name": name, "arguments": args})

    def open_request(self, expected_name, expected_args):
        sock, peer = self.listener.accept()
        self.addCleanup(sock.close)
        self.assertEqual(peer[0], "127.0.0.1")
        sock.settimeout(TIMEOUT)
        challenge = secrets.token_bytes(32)
        nonce = read_exact(sock, 32) + challenge
        sock.sendall(challenge + tag(self.key, 1, nonce))
        size, = struct.unpack(">I", read_exact(sock, 4))
        self.assertLessEqual(size, LIMIT)
        signature, body = read_exact(sock, 32), read_exact(sock, size)
        self.assertTrue(hmac.compare_digest(signature, tag(self.key, 2, nonce, body)))
        self.assertTrue(self.token not in body, "Session token exposed in request payload")
        self.assertEqual(json.loads(body.decode("utf-8")), {
            "name": expected_name, "arguments": expected_args,
        })
        return sock, nonce

    def answer(self, sock, nonce, value, *, valid=True):
        payload = encode({"result": value})
        signature = tag(self.key, 3, nonce, payload) if valid else b"\x00" * 32
        sock.sendall(struct.pack(">I", len(payload)) + signature + payload)
        sock.close()

    def test_gui_exe_anonymous_pipes_utf8_and_authenticated_concurrency(self):
        self.send("initialize", 1, {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "离线测试", "version": "1"},
        }, eol=b"\r\n")
        self.assertEqual(self.response(1)["result"]["protocolVersion"], "2025-11-25")
        self.send("notifications/initialized")
        self.send("tools/list", "列出工具")
        methods = self.response("列出工具")["result"]["tools"]
        self.assertEqual({entry["name"] for entry in methods}, {
            "set_plan", "update_step", "show_message", "show_progress", "ask_user",
            "request_approval", "show_qrcode", "instance_dialog", "configure_robot", "continue_deployment", "inspect_instance", "confirm_delivery", "show_report", "complete_task",
        })
        self.assertTrue(all(t["inputSchema"]["additionalProperties"] is False for t in methods))
        args = {"question": "样品 B17 🧪\r\n宽度 20 μm，继续吗？", "options": ["确认", "返回"]}
        self.call("请确认", "ask_user", args)
        waiting = self.open_request("ask_user", args)
        # Do not answer the first call yet. Both ping and a second tool must work.
        self.send("ping", 3)
        self.assertEqual(self.response(3)["result"], {})
        progress = {"text": "等待实验同学确认\n再次核对 Ω/□", "percent": 40}
        self.call(4, "show_progress", progress)
        self.answer(*self.open_request("show_progress", progress), {"ok": True})
        self.assertTrue(self.response(4)["result"]["structuredContent"]["ok"])
        expected = {"answer": "确认，µm\n第二行 🧪"}
        self.answer(*waiting, expected)
        result = self.response("请确认")["result"]
        self.assertEqual(result["structuredContent"], expected)
        self.assertEqual(json.loads(result["content"][0]["text"]), expected)
        self.assertFalse(result["isError"])
        self.close_cleanly()

    def test_unauthenticated_peer_cannot_receive_arguments_or_forge_approval(self):
        self.send("initialize", 10, {"protocolVersion": "2025-06-18"})
        self.response(10)
        self.send("notifications/initialized")
        args = {"question": "离线验证，本次不执行任何操作"}
        self.call(11, "request_approval", args)
        sock, _ = self.listener.accept()
        with sock:
            sock.settimeout(TIMEOUT)
            read_exact(sock, 32)
            sock.sendall(b"\x00" * 64)
            self.assertTrue(not sock.recv(1), "Tool call reached an unauthenticated endpoint")
        self.assertTrue(self.response(11)["result"]["isError"])
        self.call(12, "request_approval", args)
        self.answer(*self.open_request("request_approval", args), {"approved": True}, valid=False)
        result = self.response(12)["result"]
        self.assertTrue(result["isError"])
        self.assertNotIn("structuredContent", result)
        self.send("ping", 13)
        self.assertEqual(self.response(13)["result"], {})
        self.close_cleanly()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=EXE)
    args = parser.parse_args()
    EXE = args.exe.resolve(strict=True)
    unittest.main(argv=[sys.argv[0]], verbosity=2)
