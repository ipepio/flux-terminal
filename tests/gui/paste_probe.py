#!/usr/bin/env python3
"""Private TUI fixture: Ctrl+V (0x16) reads clipboard image like Pi on Linux."""
import os
import select
import subprocess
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
    os.write(1, b"\x1b[?2004h")
    emit("paste-probe-ready")
    count = 0
    end = time.time() + 10.0
    while time.time() < end:
        ready, _, _ = select.select([fd], [], [], 0.1)
        if not ready:
            continue
        data = os.read(fd, 1024)
        if not data or b"q" in data:
            break
        if data != b"\x16":
            raise AssertionError("expected a single raw Ctrl+V")
        count += 1
        emit(f"paste-ctrl-v-{count}=ok")
        if count == 1:
            types = subprocess.run(
                ["wl-paste", "--list-types"], capture_output=True, timeout=2
            ).stdout.decode("utf-8", "replace")
            emit("paste-types=" + ",".join(sorted(t.strip() for t in types.splitlines() if t.strip())))
            image = subprocess.run(
                ["wl-paste", "--type", "image/png", "--no-newline"],
                capture_output=True,
                timeout=2,
            ).stdout
            emit("paste-image=" + ("ok" if image.startswith(b"\x89PNG") else "missing"))
finally:
    os.write(1, b"\x1b[?2004l")
    termios.tcsetattr(fd, termios.TCSADRAIN, old)
    emit("paste-probe-exit")
