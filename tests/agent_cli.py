#!/usr/bin/env python3
"""Exercise the Flux CLI approval over a private PTY and local SSE stub."""

import argparse
import errno
import json
import os
import pty
import re
import select
import signal
import socket
import tempfile
import time

MESSAGE = "Solo este borrador: áñ 世界\nSegunda línea."


def wait_for(pid, fd, approval, transcript):
    until = time.monotonic() + 6
    while time.monotonic() < until:
        if not select.select([fd], [], [], 0.1)[0]:
            continue
        try:
            data = os.read(fd, 4096)
        except OSError as err:
            if err.errno != errno.EIO:
                raise
            break
        if not data:
            break
        transcript.extend(data)
        if approval and (match := re.search(rb"Type (SEND-[0-9a-f]{16}) to approve", transcript)):
            return match.group(1)
    if approval:
        raise AssertionError(f"challenge missing: {transcript!r}")
    while time.monotonic() < until:
        actual, status = os.waitpid(pid, os.WNOHANG)
        if actual:
            return os.waitstatus_to_exitcode(status)
        time.sleep(0.01)
    raise TimeoutError("agent CLI did not exit")


def run(binary, approve):
    with socket.socket() as listener, tempfile.TemporaryFile() as draft:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        endpoint = f"http://127.0.0.1:{listener.getsockname()[1]}/v1/chat/completions"
        draft.write(MESSAGE.encode())
        draft.seek(0)
        pid, fd = pty.fork()
        if pid == 0:
            os.dup2(draft.fileno(), 0)
            env = dict(os.environ)
            env.pop("FLUX_AGENT_TOKEN", None)
            os.execve(binary, [binary, endpoint, "test-model"], env)
        transcript = bytearray()
        try:
            code = wait_for(pid, fd, True, transcript)
            assert endpoint.encode() in transcript
            assert b"test-model" in transcript and b"no bearer credential" in transcript
            assert not select.select([listener], [], [], 0)[0], "network before approval"
            os.write(fd, (code if approve else b"SEND") + b"\n")
            if approve:
                listener.settimeout(4)
                with listener.accept()[0] as peer:
                    peer.settimeout(4)
                    reader = peer.makefile("rb")
                    assert reader.readline() == b"POST /v1/chat/completions HTTP/1.1\r\n"
                    fields = {}
                    for raw in reader:
                        if raw == b"\r\n":
                            break
                        name, value = raw.decode("ascii").split(":", 1)
                        fields[name.lower()] = value.strip()
                    assert "authorization" not in fields
                    size = int(fields["content-length"])
                    assert size < 4096
                    assert json.loads(reader.read(size)) == {
                        "model": "test-model", "stream": True,
                        "messages": [{"role": "user", "content": MESSAGE}],
                    }
                    frame = json.dumps({"choices": [{"index": 0, "delta": {"content": "ok\x1b[2J世界"}}]})
                    peer.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")
                    peer.sendall(f"data: {frame}\n\ndata: [DONE]\n\n".encode())
            status = wait_for(pid, fd, False, transcript)
            pid = None
            assert status == 0, transcript
            if approve:
                assert "ok\\u{1b}[2J世界".encode() in transcript and b"\x1b[2J" not in transcript
            else:
                assert not select.select([listener], [], [], 0)[0], "network after denial"
        finally:
            os.close(fd)
            if pid is not None:
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                os.waitpid(pid, 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    binary = os.path.abspath(parser.parse_args().binary)
    for approve in (False, True):
        run(binary, approve)
    print("SSE local: no network before approval or on denial; exact draft and literal output verified")


if __name__ == "__main__":
    main()
