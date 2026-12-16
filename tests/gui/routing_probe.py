#!/usr/bin/env python3
"""Private bounded PTY fixture for R1 routing checks.

Modes:
- paste: raw PTY that reports `routing-paste=ok` when the synthetic fixture
  marker actually arrives. It never runs clipboard tools or logs content.
- tui: raw TUI enabling 1003/1006 that reports only classified SGR mouse
  markers (motion/wheel/button) and never logs raw input.
"""
import os
import re
import select
import sys
import termios
import time
import tty

MODE = sys.argv[1] if len(sys.argv) == 2 else ""
if MODE not in ("paste", "tui"):
    sys.exit(2)

probe = os.environ["FLUX_PROBE"]
PASTE_MARKER = b"flux-route-marker-7f3a"
SGR_RE = re.compile(r"\x1b\[<(\d+);(\d+);(\d+)[Mm]\Z")


def emit(line):
    with open(probe, "a", encoding="utf-8") as file:
        file.write(line + "\n")


def mouse_kind(code):
    if code & 64:
        return "wheel"
    if code & 32:
        return "motion"
    return "button"


fd = 0
old = termios.tcgetattr(fd)
try:
    tty.setraw(fd)
    if MODE == "paste":
        emit("routing-paste-probe-ready")
        buf = b""
        end = time.time() + 15.0
        while time.time() < end:
            ready, _, _ = select.select([fd], [], [], 0.05)
            if not ready:
                continue
            data = os.read(fd, 1024)
            if not data:
                break
            buf += data
            while PASTE_MARKER in buf:
                buf = buf.split(PASTE_MARKER, 1)[1]
                emit("routing-paste=ok")
            if len(buf) > 4096:
                buf = buf[-64:]
            if b"q" in data:
                break
    else:
        # Same alternate screen plus any-event motion (1003) and SGR (1006)
        # modes that a fullscreen TUI requests.
        os.write(1, b"\x1b[?1049h\x1b[2J\x1b[HROUTING-TUI-FIXTURE\r\n")
        os.write(1, b"\x1b[?1003h\x1b[?1006h")
        emit("routing-tui-probe-ready")
        buf = b""
        end = time.time() + 15.0
        while time.time() < end:
            ready, _, _ = select.select([fd], [], [], 0.05)
            if not ready:
                continue
            data = os.read(fd, 1024)
            if not data or b"q" in data:
                break
            buf += data
            while True:
                start = buf.find(b"\x1b[<")
                if start < 0:
                    break
                stop = next(
                    (i for i in range(start, len(buf)) if buf[i] in (ord("M"), ord("m"))),
                    None,
                )
                if stop is None:
                    break
                seq = buf[start:stop + 1].decode("ascii", "replace")
                match = SGR_RE.match(seq)
                if match:
                    emit("routing-mouse-" + mouse_kind(int(match.group(1))) + "=ok")
                else:
                    emit("routing-mouse-parse=fail")
                buf = buf[stop + 1:]
            if len(buf) > 2048:
                buf = buf[-64:]
finally:
    if MODE == "tui":
        try:
            os.write(1, b"\x1b[?1006l\x1b[?1003l\x1b[?1049l")
        except OSError:
            pass
    termios.tcsetattr(fd, termios.TCSADRAIN, old)
    emit("routing-paste-probe-exit" if MODE == "paste" else "routing-tui-probe-exit")
