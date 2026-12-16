#!/usr/bin/env python3
"""Private TUI fixture: alt screen + SGR mouse modes, logs events to FLUX_PROBE."""
import os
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
    # Same screen/mouse modes that Pi fullscreen enables.
    os.write(1, b"\x1b[?1049h\x1b[2J\x1b[HMOUSE-FIXTURE-\xc3\xa1\xc3\xb1\r\n")
    os.write(1, b"\x1b[?1000h\x1b[?1002h\x1b[?1006h")
    emit("mouse-probe-ready")
    buf = b""
    end = time.time() + 12
    last_repaint = 0.0
    while time.time() < end:
        now = time.time()
        if now - last_repaint > 0.15:
            # Periodic repaint/no-op like Pi's TUI updates: triggers Wakeup
            # without altering the selected screen text.
            os.write(1, b"\x1b[0m")
            last_repaint = now
        ready, _, _ = select.select([fd], [], [], 0.05)
        if not ready:
            continue
        data = os.read(fd, 1024)
        if not data or b"q" in data:
            break
        if data == b"r":
            os.write(1, b"\x1b[2J\x1b[HREPLACEMENT-TEXT\r\n")
            emit("mouse-repainted")
            continue
        buf += data
        while True:
            start = buf.find(b"\x1b[<")
            if start < 0:
                break
            stop = next((i for i in range(start, len(buf)) if buf[i] in (ord("M"), ord("m"))), None)
            if stop is None:
                break
            seq = buf[start:stop + 1].decode("ascii", "replace")
            emit("mouse=" + seq.replace("\x1b", "ESC"))
            buf = buf[stop + 1:]
        if len(buf) > 2048:
            buf = buf[-64:]
finally:
    os.write(1, b"\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[?1049l")
    termios.tcsetattr(fd, termios.TCSADRAIN, old)
    emit("mouse-probe-exit")
