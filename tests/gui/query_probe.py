#!/usr/bin/env python3
"""Private VT query fixture: OSC 10/11/4 colors + DA1 (same query Pi sends)."""
import os
import re
import select
import termios
import time
import tty

probe = os.environ["FLUX_PROBE"]


def emit(line):
    with open(probe, "a", encoding="utf-8") as file:
        file.write(line + "\n")


fd = 0
old = termios.tcgetattr(fd)
try:
    tty.setraw(fd)
    query = (
        b"\x1b]10;?\x07\x1b]11;?\x07"
        + b"".join(f"\x1b]4;{index};?\x07".encode() for index in range(16))
        + b"\x1b[c"
    )
    os.write(1, query)
    buf = b""
    end = time.time() + 2.0
    while time.time() < end:
        ready, _, _ = select.select([fd], [], [], 0.1)
        if not ready:
            continue
        chunk = os.read(fd, 4096)
        if not chunk or b"q" in chunk:
            break
        buf += chunk
        if b"\x1b[?6c" in buf and len(re.findall(rb"\x1b\]", buf)) >= 18:
            break

    def color(prefix):
        match = re.search(
            rb"\x1b\]" + prefix + rb";rgb:([0-9a-f]{2})[0-9a-f]{2}/([0-9a-f]{2})[0-9a-f]{2}/([0-9a-f]{2})[0-9a-f]{2}",
            buf,
        )
        if not match:
            return "missing"
        return "/".join(part.decode() for part in match.groups())

    emit("query-fg=" + color(b"10"))
    emit("query-bg=" + color(b"11"))
    for index in (0, 4, 15):
        emit(f"query-color{index}=" + color(f"4;{index}".encode()))
    emit("query-da=" + ("ok" if b"\x1b[?6c" in buf else "missing"))
finally:
    termios.tcsetattr(fd, termios.TCSADRAIN, old)
    emit("query-probe-exit")
