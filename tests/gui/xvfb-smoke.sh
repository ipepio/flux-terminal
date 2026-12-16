#!/usr/bin/env bash
# Standalone virtual X11 server (Xvfb); no Wayland, no shared display or TCP.
set -euo pipefail
base=$(cd -- "$(dirname -- "$0")" && pwd)
bin=$(realpath -- "${1:?flux-app-light binary}")
run=$(mktemp -d /tmp/flux-xvfb.XXXXXX)
printf 'logs: %s\n' "$run"
export FLUX_PROBE="$run/pty-evidence" FLUX_SHELL_PID="$run/shell.pid" XDG_CONFIG_HOME="$run/config" XDG_RUNTIME_DIR="$run" XAUTHORITY="$run/authority"
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY ENV BASH_ENV HYPRLAND_INSTANCE_SIGNATURE
cc -O2 "$base/xkeys.c" -lX11 -lXtst -o "$run/xkeys"
cc -O2 "$base/xfocus.c" -lX11 -o "$run/xfocus"
# One fresh MIT cookie. FamilyWild binds this temporary file only to the
# server secret, allowing Xvfb to choose an unused display via -displayfd.
python3 - "$XAUTHORITY" <<'PY'
import os, struct, sys
fd = os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
with os.fdopen(fd, 'wb') as f:
    f.write(struct.pack('!H', 65535))
    for value in (b'', b'', b'MIT-MAGIC-COOKIE-1', os.urandom(16)):
        f.write(struct.pack('!H', len(value)) + value)
PY
app='' xserver=''
cleanup() {
    if [[ -n $app ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi
    if [[ -n $xserver ]]; then kill "$xserver" 2>/dev/null || true; wait "$xserver" 2>/dev/null || true; fi
}
trap cleanup EXIT
trap 'exit 143' TERM
trap 'exit 130' INT
Xvfb -displayfd 3 -auth "$XAUTHORITY" -nolisten tcp -noreset -screen 0 1280x800x24 3>"$run/display" >"$run/xserver.log" 2>&1 & xserver=$!
for ((i=0;i<60;i++)); do
    [[ -s $run/display ]] && break
    kill -0 "$xserver" 2>/dev/null || { tail -30 "$run/xserver.log"; exit 1; }
    sleep .10
done
number=$(<"$run/display")
[[ $number =~ ^[0-9]+$ && -S /tmp/.X11-unix/X$number ]]
kill -0 "$xserver"
# -displayfd is emitted only after the new private server successfully binds;
# some Xvfb builds do not create an additional /tmp/.Xn-lock in this mode.
export DISPLAY=":$number" FLUX_NESTED_X11=":$number"
touch "$FLUX_PROBE"
mkdir -m 700 "$XDG_CONFIG_HOME"
(cd "$run" && exec env SHELL=/bin/sh ENV="$base/shell-env" LC_ALL=C.UTF-8 "$bin") >"$run/app.log" 2>&1 & app=$!
for ((i=0;i<80;i++)); do
    if [[ -s $FLUX_SHELL_PID ]] && "$run/xfocus" "$app"; then break; fi
    kill -0 "$app" 2>/dev/null || { tail -30 "$run/app.log"; exit 1; }
    sleep .10
done
[[ -s $FLUX_SHELL_PID ]]; "$run/xfocus" "$app"
shell_pid=$(<"$FLUX_SHELL_PID")
[[ $shell_pid =~ ^[0-9]+$ ]]
keys() { LC_ALL=C.UTF-8 timeout 5 "$run/xkeys" -d 25 "$@"; }
expect_prefix() {
    for ((i=0;i<50;i++)); do
        if evidence=$(grep -m1 "^$1" "$FLUX_PROBE"); then printf '%s\n' "$evidence"; return; fi
        sleep .08
    done
    printf 'not observed: %s\n' "$1" >&2; return 1
}
sleep .30
keys -k Return -s 150 'u áñ 世界' -k Return 'h before' -k Return
[[ $(expect_prefix 'áñ 世界$') == 'áñ 世界' ]]
before=$(expect_prefix 'before=')
"$run/xfocus" "$app" 650 435
sleep .25
keys 'h after' -k Return
[[ ${before#*=} != "$(expect_prefix 'after=' | cut -d= -f2-)" ]]
keys exit -k Return
for ((i=0;i<50;i++)); do [[ ! -e /proc/$shell_pid ]] && break; sleep .08; done
[[ ! -e /proc/$shell_pid ]]
printf 'Xvfb: native X11 Unicode input, stty resize and shell exit verified\n'
