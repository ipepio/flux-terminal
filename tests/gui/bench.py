#!/usr/bin/env python3
"""One GUI sample, launched by the private compositor harness only."""

import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

pid, backend, start, mapped, wtype, xkeys = sys.argv[1:]
runtime = Path(os.environ["XDG_RUNTIME_DIR"])
wl = Path(os.environ["WAYLAND_DISPLAY"])
if not (runtime.parent == Path("/tmp") and runtime.name.startswith("fx.") and
        wl.parent == runtime and wl.is_socket()):
    raise SystemExit("benchmark requires a private Wayland socket")
probe = Path(os.environ["FLUX_PROBE"])
assert probe.parent == runtime
proc = Path("/proc", pid)
env = os.environ.copy()
if backend == "xwayland":
    env["FLUX_NESTED_X11"] = env["DISPLAY"]
program = wtype if backend == "wayland" else xkeys


def cpu():
    # comm can contain spaces and parentheses.
    fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def send(*args):
    subprocess.run([program, "-d", "5", *args], env=env, check=True, timeout=4)


def timed(command, expected):
    before = len(probe.read_bytes())
    start_ns = time.monotonic_ns()
    send(command, "-k", "Return")
    while time.monotonic_ns() - start_ns < 8_000_000_000:
        if expected in probe.read_bytes()[before:].splitlines():
            return (time.monotonic_ns() - start_ns) / 1e6
        time.sleep(0.001)
    raise TimeoutError(f"missing PTY evidence for {command}")


send("-k", "Return")
time.sleep(2)
memory = {
    key: int(value.strip().split()[0])
    for key, _, value in (line.partition(":") for line in (proc / "smaps_rollup").read_text().splitlines())
    if key in {"Rss", "Pss"}
}
idle_start = time.monotonic()
start_cpu = cpu()
time.sleep(2)
idle_pct = 100 * (cpu() - start_cpu) / (time.monotonic() - idle_start)
latency = [timed("z", b"key") for _ in range(10)]
# Same 120x24 workload even if the chrome frees more rows. CPU includes the
# terminal's parser and renderer, not its child or the nested compositor.
active_start = cpu()
redraw_ms = timed("j", b"redraw-done")
time.sleep(0.15)  # let the last scheduled redraw finish
redraw_cpu_ms = 1000 * (cpu() - active_start)
output_ms = timed("y", b"output-done")
print("BENCH " + json.dumps({
    "backend": backend,
    "observed_map_and_shell_ms": round(1000 * (float(mapped) - float(start)), 2),
    "rss_kib": memory["Rss"], "pss_kib": memory["Pss"],
    "idle_one_core_pct": round(idle_pct, 3),
    "redraw_100_updates_cpu_ms": round(redraw_cpu_ms, 2),
    "redraw_100_updates_wall_ms": round(redraw_ms, 2),
    "key_to_shell_marker_ms_median": round(statistics.median(latency), 2),
    "key_to_shell_marker_ms_max": round(max(latency), 2),
    "pty_output_mib_per_sec_including_submit": round(4000 / output_ms, 2),
}, sort_keys=True))
