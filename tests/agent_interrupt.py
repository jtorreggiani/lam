"""Send a real Esc byte during interactive agent turns against a local model."""
import json
import os
from pathlib import Path
from queue import Queue
import select
import subprocess
import sys
import tempfile
import termios
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer


def tool(name, args):
    return {"id": name, "function": {"name": name, "arguments": args}}


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, body):
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.reply({"default_generation_settings": {"n_ctx": 16384}})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.put(body)
        mode = self.server.responses.get(timeout=4)
        if isinstance(mode, dict):
            self.reply({"choices": [{"message": mode}]})
            return
        if mode != "headers":
            self.send_response(200)
            self.send_header("Content-Type", mode)
            self.end_headers()
            if mode == "text/event-stream":
                self.wfile.write(b'data: {"choices":[{"delta":{"content":"unfinished"}}]}\n\n')
            else:
                self.wfile.write(b'{"choices":[')
        self.server.waiting.set()
        self.connection.settimeout(4)
        if self.connection.recv(1) == b"":
            self.server.closed.set()


def check(binary, root, server, compiled):
    entry = Path(__file__).resolve().parents[1] / "languages/prolog/examples/agent/main.pl"
    program = root / "interrupt.pl"
    program.write_text(
        f""":- ensure_loaded('{str(entry).replace("'", "''")}').
endpoint('http://127.0.0.1:{server.server_port}/v1/chat/completions').
request_limits(30, 2048).
"""
    )
    args = [binary, program, "--execute"]
    if compiled:
        subprocess.run([binary, program], cwd=root, check=True)
        args = [binary, program.with_suffix(".lam")]
    master, slave = os.openpty()
    termios.tcsetwinsize(slave, (30, 120))
    original = termios.tcgetattr(slave)
    child = subprocess.Popen(args, stdin=slave, stdout=slave, stderr=slave, cwd=root,
                             env={**os.environ, "TERM": "xterm-256color", "HOME": str(root)})
    pending = b""

    def until(marker, seconds=4):
        nonlocal pending
        deadline = time.monotonic() + seconds
        while marker not in pending:
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([master], [], [], left)[0]:
                raise AssertionError(f"Waiting for {marker!r}, received {pending[-500:]!r}")
            pending += os.read(master, 65536)
        data, pending = pending.split(marker, 1)
        return data

    def send(line):
        os.write(master, line + b"\r")
        until(b"\x1b[?2004l")

    def interrupt():
        os.write(master, b"\x1b")
        output = until(b"You> ", 2)
        assert b"Turn interrupted" in output, output
        return output

    try:
        until(b"You> ")
        for prompt, mode in [(b"wait", "headers"), (b"stream", "text/event-stream"),
                             (b"/ask plan inspect", "application/json")]:
            server.waiting.clear()
            server.closed.clear()
            server.responses.put(mode)
            send(prompt)
            request = server.requests.get(timeout=3)
            assert request["stream"] == (not prompt.startswith(b"/ask"))
            assert server.waiting.wait(3)
            if mode == "text/event-stream":
                until(b"unfinished")
            interrupt()
            assert server.closed.wait(2), "connection remained open"

        write = tool("write", {"path": "note", "content": "saved"})
        server.responses.put({"tool_calls": [write]})
        send(b"cancel approval")
        server.requests.get(timeout=3)
        until(b"Type yes to approve: ")
        assert b"Tool failed" not in interrupt()
        assert not (root / "note").exists()
        send(b"/history")
        assert b"No tool receipts" in until(b"You> ")

        # Keep the first receipt, stop Bash and never start the third call.
        bash = tool("bash", {"command": "touch started; sleep 1; touch too-late"})
        server.responses.put({"tool_calls": [write, bash, tool("ls", {})]})
        send(b"run batch")
        server.requests.get(timeout=3)
        until(b"Type yes to approve: ")
        send(b"yes")
        until(b"Type run: ")
        send(b"run")
        deadline = time.monotonic() + 2
        while not (root / "started").exists():
            assert time.monotonic() < deadline
            time.sleep(0.01)
        output = interrupt()
        assert b"[ls]" not in output and b"cancelled" in output, output
        assert (root / "note").read_text() == "saved"
        send(b"/history")
        history = until(b"You> ")
        assert b"saved(note)" in history and b"cancelled" in history, history

        server.responses.put({"content": "recovered"})
        send(b"continue")
        body = server.requests.get(timeout=3)
        assert body["messages"][-1]["content"] == "continue"
        assert "unfinished" not in json.dumps(body)
        assert b"recovered" in until(b"You> ")
        send(b"/quit")
        assert child.wait(timeout=3) == 0
        restored = termios.tcgetattr(slave)
        flags = termios.ICANON | termios.ECHO | termios.ISIG
        assert restored[3] & flags == original[3] & flags
        assert restored[6] == original[6]
        time.sleep(1.1)
        assert not (root / "too-late").exists()
    finally:
        if child.poll() is None:
            child.kill()
        child.wait()
        os.close(master)
        os.close(slave)


if __name__ == "__main__":
    for compiled in (False, True):
        with tempfile.TemporaryDirectory() as directory, HTTPServer(("127.0.0.1", 0), Model) as server:
            server.responses = Queue()
            server.requests = Queue()
            server.waiting = threading.Event()
            server.closed = threading.Event()
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                check(Path(sys.argv[1]).resolve(), Path(directory), server, compiled)
            finally:
                server.shutdown()
