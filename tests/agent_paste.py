"""Exercise the agent's interactive editor through a Unix pseudo-terminal."""

import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time
import termios


def check_paste(binary, workspace):
    entry = Path(__file__).resolve().parents[1] / "languages/prolog/examples/agent/main.pl"
    config = workspace / ".lam/agent/models.json"
    config.parent.mkdir(parents=True)
    presets = entry.with_name("models.example.json").read_text(encoding="utf-8")
    config.write_text(presets.replace("YOUR_ENDPOINT_ID", "pod-test"), encoding="utf-8")
    program = workspace / "paste.pl"
    program.write_text(
        f""":- ensure_loaded('{str(entry).replace("'", "''")}').
context_window(32768).
main :-
    load_presets, read_message(line(Text)), json_encode(string(Text), JSON), format('GOT ~a~n', [JSON]),
    ( approve('Approve> ', "yes") -> writeln(approved) ; writeln(declined) ),
    read_message(interrupted), new_session(32768, S), chat(readonly, S), writeln(done).
""",
        encoding="utf-8",
    )
    master, slave = os.openpty()
    termios.tcsetwinsize(slave, (28, 100))
    child = subprocess.Popen(
        [binary, program, "--execute"],
        stdin=slave,
        stdout=slave,
        stderr=slave,
        env={**os.environ, "TERM": "xterm-256color", "HOME": str(workspace),
             "LAM_HTTP_FIREWORKS": "dummy", "LAM_HTTP_RUNPOD": ""},
        cwd=workspace,
    )
    pending = b""

    def until(marker):
        nonlocal pending
        deadline = time.monotonic() + 5
        while marker not in pending:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([master], [], [], remaining)[0]:
                raise AssertionError(f"Waiting for {marker!r}, received {pending[-300:]!r}")
            pending += os.read(master, 65536)
        data, pending = pending.split(marker, 1)
        return data

    try:
        # Exceed the usual canonical input buffer and include a trailing
        # newline. A paste must leave the cursor in the same editable draft.
        assert b"\x1b[?2004h" in until(b"You> ")
        block = "one\r\n\r\n  λ\tfoo\n/quit\ryes\rrun\n" + "x" * 5500 + "finished\r"
        os.write(master, b"prefix \x1b[200~" + block.encode() + b"\x1b[201~")
        assert b"GOT " not in until(b"finished")
        os.write(master, b"tail\r")
        until(b"GOT ")
        text = json.loads(until(b"\n"))
        assert text == "prefix " + block.replace("\r\n", "\n").replace("\r", "\n") + "tail"

        until(b"Approve> ")
        os.write(master, b"\x1b[200~yes\rrun\x1b[201~\r")
        until(b"declined")
        until(b"You> ")
        os.write(master, b"cancel\x03")
        until(b"\x1b[?2004l")
        until(b"You> ")
        os.write(master, b"/model\r")
        until(b"Select model")
        until(b"key missing")
        os.write(master, b"flash\r")
        assert b"Fireworks" in until(b"Clear this session and switch?")
        os.write(master, b"yes\r")
        assert b"glm-5p3-flash" in until(b"You> ")
        os.write(master, b"/model\r")
        until(b"Select model")
        os.write(master, b"\x1b")
        until(b"You> ")
        os.write(master, b"/clear\r")
        until(b"\x1b[2J\x1b[3J\x1b[H")
        assert b"Context cleared" not in until(b"You> ")
        os.write(master, b"\x04")
        until(b"done")
        assert child.wait(timeout=5) == 0
    finally:
        if child.poll() is None:
            child.kill()
        child.wait()
        os.close(master)
        os.close(slave)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check_paste(Path(sys.argv[1]).resolve(), Path(directory))
