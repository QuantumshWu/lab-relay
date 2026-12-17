"""This file runs only in the isolated Linux work service, never in the gateway."""
import json
import os
from pathlib import Path
import signal
import socket
import socketserver
import subprocess
import tempfile
import sys
import threading

LINK = Path("/run/lab-work")
WORK = Path("/workspace")
SOCK = LINK / "command.sock"
MAX_COMMAND = 256 * 1024
LIMIT = 64 * 1024
slots = threading.BoundedSemaphore(4)


def execute(command, timeout):
    # This deliberately accepts a complete Bash program, including arbitrary
    # tools, pipes, redirects and Python. No part reaches a Windows shell.
    if not isinstance(command, str) or not command.strip() or len(command.encode()) > MAX_COMMAND or "\0" in command:
        return {"error": "Empty or oversized shell program"}
    if not isinstance(timeout, int):
        timeout = 180
    home = str(WORK / ".home")
    env = {"HOME": home, "USER": "hermes", "LANG": "C.UTF-8", "LC_ALL": "C.UTF-8",
           "PATH": f"/workspace/.venv/bin:{home}/.local/bin:/opt/hermes/.venv/bin:/usr/local/bin:/usr/bin:/bin",
           "PYTHONUNBUFFERED": "1", "PIP_DISABLE_PIP_VERSION_CHECK": "1",
           "TERM": "dumb", "TMPDIR": "/tmp"}
    if (WORK / ".venv/bin/python").is_file():
        env["VIRTUAL_ENV"] = str(WORK / ".venv")
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as program:
        program.write(command.encode())
        program.seek(0)
        proc = subprocess.Popen(["/bin/bash", "--noprofile", "--norc", "-s"], stdin=program,
                                stdout=output, stderr=subprocess.STDOUT, cwd=WORK, env=env, start_new_session=True)
        expired = False
        try:
            proc.wait(timeout=max(1, min(3600, timeout)))
        except subprocess.TimeoutExpired:
            expired = True
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
        output.seek(0)
        data = output.read(LIMIT+1)
    return {"status": proc.returncode, "output": data[:LIMIT].decode("utf-8", "replace"),
            "truncated": len(data) > LIMIT, "timed_out": expired}


class Job(socketserver.StreamRequestHandler):
    def handle(self):
        self.request.settimeout(15)
        try:
            task = json.loads(self.rfile.readline(2 * 1024 * 1024))
            if not slots.acquire(timeout=10):
                result = {"error": "Workspace busy. Retry after the running jobs finish."}
            else:
                try:
                    result = execute(task.get("command"), task.get("timeout", 180))
                finally:
                    slots.release()
        except Exception:
            result = {"error": "The work container could not execute this request."}
        self.wfile.write((json.dumps(result, ensure_ascii=False)+"\n").encode())


class Server(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True


def main():
    # Only the new project-scoped Docker volumes are touched during bootstrap.
    # No user-supplied paths, host volumes or credentials are present here.
    for directory in (LINK, WORK):
        os.chown(directory, 10000, 10000)
        os.chmod(directory, 0o770)
    os.setgroups([])
    os.setgid(10000)
    os.setuid(10000)
    os.umask(0o007)
    (WORK / ".home").mkdir(exist_ok=True)
    SOCK.unlink(missing_ok=True)
    # Create a per-robot Python and pip from the image's own ensurepip bundle.
    # No download, host package installation, or gateway dependency mutation.
    venv = WORK / ".venv"
    if not venv.exists():
        setup = subprocess.run([sys.executable, "-I", "-m", "venv", str(venv)],
                               env={"HOME":str(WORK/".home"),"PATH":"/usr/local/bin:/usr/bin:/bin",
                                    "PIP_NO_INDEX":"1"}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if setup.returncode:
            print("LABRELAY_WORK_VENV_UNAVAILABLE", flush=True)
    with Server(str(SOCK), Job) as server:
        print("LABRELAY_WORK_READY", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
