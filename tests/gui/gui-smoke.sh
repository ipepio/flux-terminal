#!/usr/bin/env bash
# Review-only. All input goes to a private nested compositor, never to the user's seat.
set -euo pipefail
base=$(cd -- "$(dirname -- "$0")" && pwd)
bin=$(realpath -- "${1:?binary}")
backend=${2:?wayland or xwayland}
[[ $backend == wayland || $backend == xwayland ]]
parent=${FLUX_GUI_PARENT:-${WAYLAND_DISPLAY:-wayland-0}}
[[ $parent == /* ]] || parent="${XDG_RUNTIME_DIR:?parent Wayland runtime directory}/$parent"
[[ -S $parent ]] || { printf 'parent Wayland socket unavailable: %s\n' "$parent" >&2; exit 2; }
wtype=$(command -v wtype)
run=$(mktemp -d /tmp/fx.XXXXXX)
cc -O2 "$base/xkeys.c" -lX11 -lXtst -o "$run/xkeys"
wayland-scanner client-header "$base/wlr-virtual-pointer-unstable-v1.xml" "$run/wlr-virtual-pointer-unstable-v1-client-protocol.h"
wayland-scanner private-code "$base/wlr-virtual-pointer-unstable-v1.xml" "$run/virtual-pointer.c"
cc -O2 -I "$run" "$base/drag.c" "$run/virtual-pointer.c" -lwayland-client -o "$run/drag"
cc -O2 -I "$run" "$base/wheel.c" "$run/virtual-pointer.c" -lwayland-client -o "$run/wheel"
cp -- "$base/mouse_probe.py" "$run/mouse_probe.py"
cp -- "$base/query_probe.py" "$run/query_probe.py"
cp -- "$base/paste_probe.py" "$run/paste_probe.py"
cp -- "$base/routing_probe.py" "$run/routing_probe.py"
export XDG_RUNTIME_DIR="$run" XDG_CONFIG_HOME="$run/config"
mkdir -m 700 -- "$XDG_CONFIG_HOME"
unset DISPLAY HYPRLAND_INSTANCE_SIGNATURE WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS ENV BASH_ENV
export WAYLAND_DISPLAY="$parent"
printf 'logs: %s\n' "$run"
app='' comp='' clip_owner='' stub_pid=''
cleanup() {
    if [[ -n $stub_pid ]]; then kill "$stub_pid" 2>/dev/null || true; wait "$stub_pid" 2>/dev/null || true; fi
    if [[ -n $clip_owner ]]; then kill "$clip_owner" 2>/dev/null || true; wait "$clip_owner" 2>/dev/null || true; fi
    if [[ -n $app ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi
    if [[ -n $comp ]]; then kill "$comp" 2>/dev/null || true; wait "$comp" 2>/dev/null || true; fi
}
trap cleanup EXIT
trap 'exit 143' TERM
trap 'exit 130' INT
# The nested compositor has an isolated Wayland socket/IPC and no autostart.
Hyprland -c "$base/hyprland.lua" >"$run/compositor.log" 2>&1 & comp=$!
shopt -s nullglob
for ((i=0;i<80;i++)); do
    ctl=("$run"/hypr/*/.socket.sock)
    wl=("$run"/wayland-*)
    for w in "${wl[@]}"; do if [[ -S $w ]]; then local_wl=$w; break; fi; done
    [[ ${#ctl[@]} == 1 && -S ${ctl[0]} && -n ${local_wl:-} ]] && break
    kill -0 "$comp" 2>/dev/null || { tail -30 "$run/compositor.log"; exit 1; }
    sleep .10
done
[[ ${#ctl[@]} == 1 && -S ${ctl[0]} && -S ${local_wl:-} ]]
instance=$(basename -- "$(dirname -- "${ctl[0]}")")
export HYPRLAND_INSTANCE_SIGNATURE="$instance"
hctl() { hyprctl "$@"; }
export WAYLAND_DISPLAY="$local_wl"
hctl configerrors
if [[ $backend == xwayland ]]; then
    for ((i=0;i<40;i++)); do
        DISPLAY=$(ps --ppid "$comp" -o args= | awk '/(^|\/)Xwayland / {for(i=1;i<=NF;i++) if ($i ~ /^:[0-9]+$/) {print $i; exit}}')
        [[ -n $DISPLAY ]] && break
        sleep .15
    done
    [[ -n $DISPLAY && -S /tmp/.X11-unix/X${DISPLAY#:} ]]
fi
export FLUX_PROBE="$run/pty-evidence" FLUX_SHELL_PID="$run/shell.pid" HISTFILE="$run/history"
touch "$FLUX_PROBE"
if [[ ${FLUX_APP_SSH_TEST:-0} == 1 ]]; then
    sshd=$(command -v sshd)
    ssh-keygen -q -t ed25519 -N '' -f "$run/host"
    ssh-keygen -q -t ed25519 -N '' -f "$run/identity"
    printf 'flux-fixture %s\n' "$(awk '{print $1, $2}' "$run/host.pub")" > "$run/known_hosts"
    printf 'HostKey %s/host\nAuthorizedKeysFile %s/identity.pub\nStrictModes no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nDisableForwarding yes\nPermitUserEnvironment no\nPermitUserRC no\n' "$run" "$run" > "$run/sshd_config"
    export FLUX_TEST_SSHD="$sshd"
fi
app_args=()
app_cwd=$PWD
if [[ ${FLUX_APP_LAYOUT_TEST:-0} == 1 ]]; then app_args=(--layout "$run/layout.json"); fi
if [[ ${FLUX_APP_SETTINGS_TEST:-0} == 1 ]]; then app_args=(--config "$run/settings.toml"); fi
if [[ ${FLUX_APP_DRAWER_TEST:-0} == 1 ]]; then
    app_cwd="$run/sample"
    mkdir -p -- "$app_cwd/a-dir"
    printf '<b>literal áñ 世界</b>\nexample second line\n' > "$app_cwd/b-preview.txt"
    printf '\377\000' > "$app_cwd/c-binary"
    printf 'outside fixture\n' > "$run/outside.txt"
    ln -s -- "$run/outside.txt" "$app_cwd/d-link"
fi
start_app() {
    : > "$FLUX_SHELL_PID"
    start_epoch=$EPOCHREALTIME
    if [[ $backend == wayland ]]; then
        (cd -- "$app_cwd" && exec env -u DISPLAY SHELL=/bin/sh ENV="$base/shell-env" LC_ALL=C.UTF-8 "$bin" "${app_args[@]}") >>"$run/app.log" 2>&1 &
    else
        (cd -- "$app_cwd" && exec env -u WAYLAND_DISPLAY DISPLAY="$DISPLAY" SHELL=/bin/sh ENV="$base/shell-env" LC_ALL=C.UTF-8 "$bin" "${app_args[@]}") >>"$run/app.log" 2>&1 &
    fi
    app=$!
    for ((i=0;i<80;i++)); do
        address=$(hctl -j clients | jq -r --argjson p "$app" --arg b "$backend" '.[] | select(.pid == $p and .mapped and (.xwayland == ($b == "xwayland"))) | .address' || true)
        [[ -n $address && -s $FLUX_SHELL_PID ]] && break
        kill -0 "$app" 2>/dev/null || { tail -30 "$run/app.log"; exit 1; }
        sleep .10
    done
    [[ $address =~ ^0x[0-9a-f]+$ && -s $FLUX_SHELL_PID ]]
    map_epoch=$EPOCHREALTIME
    hctl dispatch "hl.dsp.focus({ window = 'address:$address' })" >/dev/null
    # Winit and Xwayland need to process keyboard focus, not just map the window.
    if [[ $backend == xwayland ]]; then sleep .80; else sleep .30; fi
    shell_pid=$(<"$FLUX_SHELL_PID")
    [[ $shell_pid =~ ^[0-9]+$ ]]
    printf 'mapped %s window %s (app %s, shell %s)\n' "$backend" "$address" "$app" "$shell_pid"
}
keys() {
    hctl -j activewindow | jq -e --arg a "$address" '.address == $a' >/dev/null
    if [[ $backend == wayland ]]; then
        LC_ALL=C.UTF-8 timeout 5 "$wtype" -d 25 "$@"
    else
        DISPLAY="$DISPLAY" FLUX_NESTED_X11="$DISPLAY" LC_ALL=C.UTF-8 timeout 5 "$run/xkeys" -d 25 "$@"
    fi
}
expect_line() {
    for ((i=0;i<50;i++)); do
        grep -Fxq -- "$1" "$FLUX_PROBE" && return
        sleep .08
    done
    printf 'not observed: %q\n' "$1" >&2
    return 1
}
no_proc() {
    for ((i=0;i<50;i++)); do
        [[ ! -e /proc/$1 ]] && return
        # A shell that escaped the app still has a /proc entry even if reparented.
        sleep .08
    done
    ps -o pid,ppid,stat,comm -p "$1" >&2 || true
    return 1
}
if [[ ${FLUX_APP_COMPOSER_TEST:-0} == 1 ]]; then
    unset FLUX_AGENT_TOKEN
    python3 - "$run/stub.port" "$run/stub-requests.jsonl" "$run/stub.events" <<'PY' >"$run/stub.log" 2>&1 &
import json, socket, sys

port_file, req_file, ev_file = sys.argv[1:4]
srv = socket.socket()
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 0))
srv.listen(4)
srv.settimeout(25)
with open(port_file, "w") as f:
    f.write(str(srv.getsockname()[1]))

def emit(ev):
    with open(ev_file, "a") as f:
        f.write(ev + "\n")

for idx in (1, 2, 3):
    conn, _ = srv.accept()
    with conn:
        conn.settimeout(10)
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = conn.recv(4096)
            if not chunk:
                break
            buf += chunk
        head, rest = buf.split(b"\r\n\r\n", 1)
        lines = head.decode("ascii", "replace").split("\r\n")
        headers = {}
        for line in lines[1:]:
            if ":" in line:
                k, v = line.split(":", 1)
                headers[k.strip().lower()] = v.strip()
        clen = int(headers.get("content-length", "0"))
        while len(rest) < clen:
            chunk = conn.recv(4096)
            if not chunk:
                break
            rest += chunk
        body = json.loads(rest[:clen].decode("utf-8"))
        with open(req_file, "a") as f:
            f.write(json.dumps({
                "idx": idx,
                "req_line": lines[0],
                "has_auth": "authorization" in headers,
                "body": body,
            }) + "\n")
        if idx in (1, 3):
            frame = json.dumps({"choices": [{"index": 0, "delta": {"content": "respuesta local ok"}}]})
            conn.sendall(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
                + f"data: {frame}\n\ndata: [DONE]\n\n".encode()
            )
            emit(f"req{idx}-done")
        else:
            frame = json.dumps({"choices": [{"index": 0, "delta": {"content": "en curso"}}]})
            conn.sendall(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
                + f"data: {frame}\n\n".encode()
            )
            emit("req2-started")
            conn.settimeout(8)
            try:
                while conn.recv(1024):
                    pass
                emit("req2-cancelled")
            except OSError:
                emit("req2-cancelled")
srv.close()
PY
    stub_pid=$!
    for ((i=0;i<50;i++)); do [[ -s $run/stub.port ]] && break; sleep .05; done
    [[ -s $run/stub.port ]]
    export FLUX_AGENT_ENDPOINT="http://127.0.0.1:$(<"$run/stub.port")/v1/chat/completions"
    export FLUX_AGENT_MODEL="stub-local"
fi
start_app
if [[ ${FLUX_APP_SETTINGS_TEST:-0} == 1 ]]; then
    keys -k Return -s 150 'b settings-start' -k Return
    expect_line "settings-start=$shell_pid"
    pty_size() { stty -F "$(readlink "/proc/$shell_pid/fd/0")" size 2>/dev/null || true; }
    sleep .2
    read -r _ cols_initial < <(pty_size)
    [[ ${cols_initial-} =~ ^[0-9]+$ ]]
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    click() { timeout 4 "$run/drag" "$((px + $1))" "$((py + $2))" "$((px + $1))" "$((py + $2))" "$ow" "$oh"; }
    # Click tab bar settings gear: modal opens and captures raw keys (nothing reaches PTY).
    click $((aw - 14)) 19
    sleep .30
    keys 'leaked-settings' -s 150
    sleep .15
    ! grep -q 'leaked-settings' "$FLUX_PROBE"
    # Theme: preset right -> tokyo-night. Tab -> Terminal; row1 FontSize edit 18.
    keys -k Right -s 150 -k Tab -s 150 -k Down -s 100 -k Return -s 150
    keys -k BackSpace -k BackSpace '18' -k Return -s 150
    # Font size changed live before saving: PTY columns shrink.
    sleep .35
    read -r rows_live cols_live < <(pty_size)
    [[ ${cols_live-} =~ ^[0-9]+$ && $cols_live -lt $cols_initial ]]
    # Interface: disabling compact mode costs rows but not columns; restore it.
    keys -k Tab -s 120 -k Right -s 350
    read -r rows_expanded cols_expanded < <(pty_size)
    [[ $rows_expanded -lt $rows_live && $cols_expanded -eq $cols_live ]]
    keys -k Left -s 350
    read -r rows_compact _ < <(pty_size)
    [[ $rows_compact -eq $rows_live ]]
    printf '%s: compact grid %s x %s vs expanded %s x %s\n' "$backend" "$cols_live" "$rows_live" "$cols_expanded" "$rows_expanded"
    keys -k Tab -s 150 # Agent; endpoint/model.
    keys -k Return -s 150 'http://127.0.0.1:9/v1/chat/completions' -k Return -s 150
    keys -k Down -s 100 -k Return -s 150 'local-model' -k Return -s 150
    # Tab -> Shortcuts; capture new_tab = Ctrl+Shift+Y.
    keys -k Tab -s 150 -k Return -s 150
    keys -M ctrl -M shift -k y -m shift -m ctrl -s 150
    keys -M ctrl -k s -m ctrl -s 350
    [[ -s $run/settings.toml ]]
    grep -Fx 'preset = "tokyo-night"' "$run/settings.toml"
    grep -Fx 'font_size = 18.00' "$run/settings.toml"
    grep -Fx 'compact = true' "$run/settings.toml"
    grep -Fx 'endpoint = "http://127.0.0.1:9/v1/chat/completions"' "$run/settings.toml"
    grep -Fx 'model = "local-model"' "$run/settings.toml"
    grep -Fx 'new_tab = "Ctrl+Shift+Y"' "$run/settings.toml"
    # App still responsive after save and applied config.
    keys 'b settings-saved' -k Return
    expect_line "settings-saved=$shell_pid"
    # Reopen: theme/font live preview, and Esc restores the saved config.
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    click $((aw - 14)) 19
    sleep .30
    keys -k Right -s 150 -k Tab -s 150 -k Down -s 100
    keys -k Right -k Right -k Right -k Right -s 300
    sleep .35
    read -r _ cols_preview < <(pty_size)
    [[ ${cols_preview-} =~ ^[0-9]+$ && $cols_preview -lt $cols_live ]]
    keys -k Escape -s 300
    sleep .35
    read -r _ cols_restored < <(pty_size)
    [[ ${cols_restored-} =~ ^[0-9]+$ && $cols_restored -eq $cols_live ]]
    grep -Fx 'preset = "tokyo-night"' "$run/settings.toml"
    ! grep -q 'catppuccin-mocha' "$run/settings.toml"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: settings modal edits, capture, save to disk, apply and cancel verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_QUERY_TEST:-0} == 1 ]]; then
    keys -k Return -s 150 "python3 $run/query_probe.py" -k Return
    expect_line 'query-fg=d9/db/e1'
    expect_line 'query-bg=11/12/14'
    expect_line 'query-color0=18/19/1c'
    expect_line 'query-color4=89/a7/e0'
    expect_line 'query-color15=f1/f1/f4'
    expect_line 'query-da=ok'
    expect_line 'query-probe-exit'
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: OSC 10/11/4 color queries and DA1 answered with Flux palette\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_ROUTING_TEST:-0} == 1 || ${FLUX_APP_MODAL_ROUTING_TEST:-0} == 1 ]]; then
    marker_count() { grep -Ec -- "$1" "$FLUX_PROBE" || true; }
    fail_on_mouse_parse() {
        [[ $(marker_count '^routing-mouse-parse=fail$') -eq 0 ]] || {
            printf 'routing mouse sequence parse failed\n' >&2
            return 1
        }
    }
    wait_marker_at_least() {
        for ((i=0;i<60;i++)); do
            fail_on_mouse_parse || return 1
            count=$(marker_count "$1")
            [[ $count =~ ^[0-9]+$ && $count -ge $2 ]] && return
            sleep .08
        done
        fail_on_mouse_parse || return 1
        printf 'routing marker not observed: %s >= %s\n' "$2" "$1" >&2
        return 1
    }
    wait_marker_gt() {
        for ((i=0;i<60;i++)); do
            fail_on_mouse_parse || return 1
            count=$(marker_count "$1")
            [[ $count =~ ^[0-9]+$ && $count -gt $2 ]] && return
            sleep .08
        done
        fail_on_mouse_parse || return 1
        printf 'routing marker did not increase: %s > %s\n' "$1" "$2" >&2
        return 1
    }
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    if [[ ${FLUX_APP_ROUTING_TEST:-0} == 1 ]]; then
        wl-copy --foreground 'flux-route-marker-7f3a' >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
        sleep .60
        keys -k Return -s 150 "python3 $run/routing_probe.py paste" -k Return
        expect_line 'routing-paste-probe-ready'
        # Right click on the tabbar chrome must not paste into the focused panel.
        timeout 4 "$run/drag" "$((px + 100))" "$((py + 18))" "$((px + 100))" "$((py + 18))" "$ow" "$oh" right
        sleep 1.20
        seen=$(marker_count '^routing-paste=ok$')
        [[ $seen =~ ^[0-9]+$ && $seen -eq 0 ]] || {
            printf 'routing paste reached PTY from chrome\n' >&2
            exit 1
        }
        # Positive control: right click on a focused panel cell pastes the isolated marker.
        timeout 4 "$run/drag" "$((px + 300))" "$((py + 300))" "$((px + 300))" "$((py + 300))" "$ow" "$oh" right
        wait_marker_at_least '^routing-paste=ok$' 1
        sleep .20
        seen=$(marker_count '^routing-paste=ok$')
        [[ $seen -eq 1 ]]
        keys q
        expect_line 'routing-paste-probe-exit'
        kill "$clip_owner" 2>/dev/null || true; wait "$clip_owner" || true; clip_owner=''
        hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
        no_proc "$app"; wait "$app"; app=''
        no_proc "$shell_pid"
        printf '%s: right click chrome does not paste; focused panel cell pastes isolated marker\n' "$backend"
        exit 0
    fi
    keys -k Return -s 150 "python3 $run/routing_probe.py tui" -k Return
    expect_line 'routing-tui-probe-ready'
    sleep .25
    # Positive control before the modal: movement and wheel reach the raw TUI.
    timeout 4 "$run/wheel" "$((px + 180))" "$((py + 180))" "$ow" "$oh" 1
    wait_marker_at_least '^routing-mouse-motion=ok$' 1
    wait_marker_at_least '^routing-mouse-wheel=ok$' 1
    motion_before=$(marker_count '^routing-mouse-motion=ok$')
    wheel_before=$(marker_count '^routing-mouse-wheel=ok$')
    button_before=$(marker_count '^routing-mouse-button=ok$')
    [[ $motion_before -ge 1 && $wheel_before -ge 1 && $button_before -eq 0 ]]
    # Open the composer without sending: pointer motion and wheel over terminal
    # cells must not cross the modal into the PTY.
    keys -M ctrl -M shift -k a -m shift -m ctrl -s 250
    timeout 4 "$run/wheel" "$((px + 320))" "$((py + 220))" "$ow" "$oh" 1
    timeout 4 "$run/wheel" "$((px + 420))" "$((py + 280))" "$ow" "$oh" -1
    sleep .50
    [[ $(marker_count '^routing-mouse-motion=ok$') -eq $motion_before ]] || {
        printf 'filtered mouse motion reached PTY through open composer\n' >&2
        exit 1
    }
    [[ $(marker_count '^routing-mouse-wheel=ok$') -eq $wheel_before ]] || {
        printf 'filtered mouse wheel reached PTY through open composer\n' >&2
        exit 1
    }
    [[ $(marker_count '^routing-mouse-button=ok$') -eq $button_before ]] || {
        printf 'filtered mouse button reached PTY through open composer\n' >&2
        exit 1
    }
    fail_on_mouse_parse
    # Close the modal with Esc; movement, button and wheel are delivered again.
    keys -k Escape -s 250
    timeout 4 "$run/drag" "$((px + 120))" "$((py + 160))" "$((px + 220))" "$((py + 180))" "$ow" "$oh"
    timeout 4 "$run/wheel" "$((px + 380))" "$((py + 260))" "$ow" "$oh" 1
    wait_marker_gt '^routing-mouse-motion=ok$' "$motion_before"
    wait_marker_gt '^routing-mouse-wheel=ok$' "$wheel_before"
    wait_marker_gt '^routing-mouse-button=ok$' "$button_before"
    fail_on_mouse_parse
    keys q
    expect_line 'routing-tui-probe-exit'
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: open composer blocks pointer motion/wheel to PTY; Esc restores them\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_PASTE_TEST:-0} == 1 ]]; then
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    # Right click pastes local clipboard text into the shell.
    wl-copy --foreground 'b right-paste' >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
    sleep .60
    timeout 4 "$run/drag" "$((px + 300))" "$((py + 300))" "$((px + 300))" "$((py + 300))" "$ow" "$oh" right
    sleep 1.20
    keys -k Return -s 300
    for ((i=0;i<20;i++)); do grep -Fxq "right-paste=$shell_pid" "$FLUX_PROBE" && break; keys -k Return -s 150; done
    expect_line "right-paste=$shell_pid"
    kill "$clip_owner"; wait "$clip_owner" || true; clip_owner=''
    # Ctrl+V reaches a TUI stdout/stty and Pi-like wl-paste sees the clipboard image.
    printf '\211PNG\r\n\032\nfixture' | wl-copy --foreground --type image/png >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
    sleep .25
    printf '#!/bin/sh\nWAYLAND_DISPLAY=%s exec python3 %s\n' "$local_wl" "$run/paste_probe.py" > "$run/paste_probe.sh"
    chmod +x "$run/paste_probe.sh"
    keys -k Return -s 150 "$run/paste_probe.sh" -k Return
    expect_line 'paste-probe-ready'
    keys -M ctrl -k v -m ctrl -s 400
    expect_line 'paste-ctrl-v-1=ok'
    expect_line 'paste-image=ok'
    grep -E '^paste-types=.*image/png' "$FLUX_PROBE"
    keys -M ctrl -M shift -k v -m shift -m ctrl
    expect_line 'paste-ctrl-v-2=ok'
    timeout 4 "$run/drag" "$((px + 300))" "$((py + 300))" "$((px + 300))" "$((py + 300))" "$ow" "$oh" right
    expect_line 'paste-ctrl-v-3=ok'
    keys q
    expect_line 'paste-probe-exit'
    kill "$clip_owner" 2>/dev/null || true; wait "$clip_owner" || true; clip_owner=''
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: right-click local text paste and Ctrl+V image clipboard paste verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_TABCLOSE_TEST:-0} == 1 ]]; then
    tab_title() { hctl -j activewindow | jq -r '.title'; }
    wait_title() {
        for ((i=0;i<40;i++)); do [[ $(tab_title) == "$1" ]] && return; sleep .08; done
        printf 'title expected %q got %q\n' "$1" "$(tab_title)" >&2
        return 1
    }
    pids=("$shell_pid")
    # Prime XWayland/X11 focus with a harmless empty prompt before chords.
    keys -k Return -s 200
    for n in 2 3 4; do
        keys -M ctrl -M shift -s 120 -k t -m shift -m ctrl -s 200
        for ((i=0;i<50;i++)); do
            next=$(<"$FLUX_SHELL_PID")
            [[ $next =~ ^[0-9]+$ && $next != "${pids[-1]}" ]] && break
            sleep .08
        done
        [[ $next =~ ^[0-9]+$ && $next != "${pids[-1]}" ]]
        pids+=("$next")
        keys "b tab$n" -k Return
        expect_line "tab$n=$next"
    done
    wait_title 'flux · 4/4'
    # Close active last tab via Ctrl+Shift+W: only it closes.
    keys -M ctrl -M shift -s 120 -k w -m shift -m ctrl -s 250
    wait_title 'flux · 1/3'
    no_proc "${pids[3]}"
    for idx in 0 1 2; do kill -0 "${pids[$idx]}"; done
    # Switch to tab 3 (index 2) while tab 2 (index 1) stays inactive.
    keys -M ctrl -s 120 -k Prior -m ctrl -s 200
    wait_title 'flux · 3/3'
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    # Tabbar geometry: 64 px tools, 28 px + area, contiguous tabs max 200 px.
    slot=$(( (aw - 64 - 28) / 3 )); [[ $slot -gt 200 ]] && slot=200
    [[ $slot -ge 48 ]]
    close_x=$(( slot + slot - 11 )) # × center of inactive tab 2 (index 1)
    timeout 4 "$run/drag" "$((px + close_x))" "$((py + 21))" "$((px + close_x))" "$((py + 21))" "$ow" "$oh"
    # Second immediate click in the same coordinate: tab 3 moved under it, but
    # the 450 ms / 4 px guard must swallow the repeated Close.
    timeout 4 "$run/drag" "$((px + close_x))" "$((py + 21))" "$((px + close_x))" "$((py + 21))" "$ow" "$oh"
    wait_title 'flux · 2/2'
    no_proc "${pids[1]}"
    kill -0 "${pids[0]}"; kill -0 "${pids[2]}"
    # Both surviving tabs preserve their PTY and respond.
    keys 'b tab3-survives' -k Return
    expect_line "tab3-survives=${pids[2]}"
    keys -M ctrl -s 120 -k Prior -m ctrl -s 200
    wait_title 'flux · 1/2'
    keys 'b tab1-survives' -k Return
    expect_line "tab1-survives=${pids[0]}"
    keys -M ctrl -s 120 -k Next -m ctrl -s 200
    wait_title 'flux · 2/2'
    # Closing another tab's × in a different position is not blocked by the guard.
    slot2=$(( (aw - 64 - 28) / 2 )); [[ $slot2 -gt 200 ]] && slot2=200
    close0_x=$(( slot2 - 11 ))
    timeout 4 "$run/drag" "$((px + close0_x))" "$((py + 21))" "$((px + close0_x))" "$((py + 21))" "$ow" "$oh"
    sleep .25
    wait_title 'flux · 1/1'
    no_proc "${pids[0]}"
    kill -0 "${pids[2]}"
    keys 'b final-survives' -k Return
    expect_line "final-survives=${pids[2]}"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    for pid in "${pids[@]}"; do no_proc "$pid"; done
    printf '%s: closing active and middle tabs preserves tabs to the right\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_MOUSE_TEST:-0} == 1 || ${FLUX_APP_PI_SELECTION_TEST:-0} == 1 ]]; then
    if [[ ${FLUX_APP_PI_SELECTION_TEST:-0} == 1 ]]; then
        # Explicit local Pi bundle only. No user home, network, clipboard or Pi agent.
        chunk=$(realpath -- "${FLUX_PI_TUI_CHUNK:?path to the Pi chunk exporting TuiAltScreen}")
        [[ -f $chunk && ${chunk##*/} =~ ^chunk-[a-zA-Z0-9_-]+\.js$ && ${chunk%/*} == */chunks ]]
        printf '%q ' bwrap --die-with-parent --unshare-all --clearenv --setenv HOME /tmp \
            --setenv TERM xterm-256color --ro-bind /usr /usr --symlink usr/lib /lib \
            --symlink usr/lib /lib64 --proc /proc --dev /dev --tmpfs /tmp --chdir /tmp \
            --ro-bind "${chunk%/*}" /chunks --ro-bind "$base/pi_selection.mjs" /test.mjs \
            /usr/bin/node /test.mjs "/chunks/${chunk##*/}" >"$run/pi-test"
        keys -k Return -s 150 "bash $run/pi-test 2>>$FLUX_PROBE" -k Return
        expect_line pi-selection-ready
    else
        keys -k Return -s 150 "python3 $run/mouse_probe.py" -k Return
        expect_line mouse-probe-ready
    fi
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    if [[ ${FLUX_APP_PI_SELECTION_TEST:-0} == 1 ]]; then
        timeout 4 "$run/drag" "$((px + 13))" "$((py + 190))" "$((px + 170))" "$((py + 190))" "$ow" "$oh"
        sleep .45
        keys q
        expect_line pi-selection-ok
        hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
        no_proc "$app"; wait "$app"; app=''
        no_proc "$shell_pid"
        printf '%s: Pi TuiAltScreen retained and copied the plain drag after release\n' "$backend"
        exit 0
    fi
    wait_mouse() {
        for ((i=0;i<50;i++)); do grep -Fq -- "$1" "$FLUX_PROBE" && return; sleep .08; done
        printf 'mouse event not observed: %s\n' "$1" >&2
        cat "$FLUX_PROBE" >&2
        return 1
    }
    # Wheel and click are forwarded as SGR mouse events to the TUI.
    "$run/wheel" "$((px + 300))" "$((py + 300))" "$ow" "$oh" 1
    wait_mouse 'mouse=ESC[<64;'
    "$run/wheel" "$((px + 300))" "$((py + 300))" "$ow" "$oh" -1
    wait_mouse 'mouse=ESC[<65;'
    timeout 4 "$run/drag" "$((px + 300))" "$((py + 300))" "$((px + 300))" "$((py + 300))" "$ow" "$oh"
    wait_mouse 'mouse=ESC[<0;'
    grep -Eq 'mouse=ESC\[<0;[0-9]+;[0-9]+m' "$FLUX_PROBE"
    # A reverse diagonal drag must release at the last motion, not at the anchor.
    timeout 4 "$run/drag" "$((px + 300))" "$((py + 300))" "$((px + 90))" "$((py + 190))" "$ow" "$oh"
    wait_mouse 'mouse=ESC[<32;'
    awk -F ';' '
        /^mouse=ESC\[<0;.*M$/ { x=$2+0; y=$3+0; moved=0; ok=0 }
        /^mouse=ESC\[<32;.*M$/ { dx=$2+0; dy=$3+0; moved=1 }
        /^mouse=ESC\[<0;.*m$/ { ok=moved && dx<x && dy<y && $2+0==dx && $3+0==dy }
        END { exit !ok }
    ' "$FLUX_PROBE"
    # Shift+drag selects locally (does not reach the TUI) and copies the alt-screen fixture.
    before=$(grep -c '^mouse=' "$FLUX_PROBE" || true)
    keys -M shift
    timeout 4 "$run/drag" "$((px + 13))" "$((py + 84))" "$((px + 170))" "$((py + 84))" "$ow" "$oh"
    keys -m shift
    after=$(grep -c '^mouse=' "$FLUX_PROBE" || true)
    [[ $before -eq $after ]]
    # Selection must survive periodic TUI repaints (Wakeups with same text).
    sleep .55
    keys -M ctrl -M shift -k c -m shift -m ctrl
    copied=''
    for ((i=0;i<12;i++)); do copied=$(timeout 1 wl-paste --no-newline 2>/dev/null || true); [[ -n $copied ]] && break; sleep .15; done
    [[ $copied == *'MOUSE-FIXTURE-áñ'* ]] || { printf 'shift selection copied=%q\n' "$copied" >&2; exit 1; }
    # Replace both the displayed cells and the clipboard to rule out stale success.
    keys r
    expect_line mouse-repainted
    wl-copy --foreground 'sentinel' >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
    for ((i=0;i<12;i++)); do [[ $(timeout 1 wl-paste --no-newline 2>/dev/null || true) == sentinel ]] && break; sleep .15; done
    [[ $i -lt 12 ]]
    keys -M ctrl -M shift -k c -m shift -m ctrl
    again=''
    for ((i=0;i<12;i++)); do again=$(timeout 1 wl-paste --no-newline 2>/dev/null || true); [[ $again == *'MOUSE-FIXTURE-áñ'* ]] && break; sleep .15; done
    [[ $again == *'MOUSE-FIXTURE-áñ'* ]] || { printf 'second copy=%q\n' "$again" >&2; exit 1; }
    keys q
    expect_line 'mouse-probe-exit'
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: TUI SGR mouse reporting (wheel/click) and Shift+drag local selection verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_SCROLL_TEST:-0} == 1 ]]; then
    keys -k Return -s 150 'seq 1 120' -k Return -s 450
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    copy_top_row() {
        # Do not mistake clipboard content from the preceding scroll position
        # for the asynchronous copy requested below.
        wl-copy --foreground 'pending' >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
        for ((i=0;i<12;i++)); do [[ $(timeout 1 wl-paste --no-newline 2>/dev/null || true) == pending ]] && break; sleep .1; done
        [[ $i -lt 12 ]]
        timeout 4 "$run/drag" "$((px + 13))" "$((py + 84))" "$((px + aw - 60))" "$((py + 84))" "$ow" "$oh"
        keys -M ctrl -M shift -k c -m shift -m ctrl
        row=''
        for ((i=0;i<12;i++)); do row=$(timeout 1 wl-paste --no-newline 2>/dev/null || true); [[ -n $row && $row != pending ]] && break; sleep .15; done
        kill "$clip_owner" 2>/dev/null || true; wait "$clip_owner" || true; clip_owner=''
        row=${row//[[:space:]]/}
    }
    "$run/wheel" "$((px + 300))" "$((py + 300))" "$ow" "$oh" 40
    sleep .25
    copy_top_row
    [[ $row == flux-test* ]] || { printf 'wheel up top=%q\n' "$row" >&2; exit 1; }
    "$run/wheel" "$((px + 300))" "$((py + 300))" "$ow" "$oh" -45
    sleep .25
    copy_top_row
    [[ $row =~ ^[0-9]+$ ]] || { printf 'wheel down top=%q\n' "$row" >&2; exit 1; }
    bottom_row=$row
    # Teclado: Shift+PageUp sube una página, Shift+End vuelve al final.
    keys -M shift -k Prior -m shift -s 200
    copy_top_row
    [[ $row =~ ^[0-9]+$ && $row -lt $bottom_row ]] || { printf 'shift+pageup top=%q\n' "$row" >&2; exit 1; }
    keys -M shift -k End -m shift -s 200
    copy_top_row
    [[ $row =~ ^[0-9]+$ && $row -eq $bottom_row ]] || { printf 'shift+end top=%q\n' "$row" >&2; exit 1; }
    # Arrastrar la barra de scroll de abajo arriba -> histórico más antiguo.
    timeout 4 "$run/drag" "$((px + aw - 15))" "$((py + ah - 70))" "$((px + aw - 15))" "$((py + 86))" "$ow" "$oh"
    sleep .25
    copy_top_row
    [[ $row == flux-test* ]] || { printf 'scrollbar drag top=%q\n' "$row" >&2; exit 1; }
    # Clic cerca del final de la barra -> vuelve al viewport final.
    timeout 4 "$run/drag" "$((px + aw - 15))" "$((py + ah - 70))" "$((px + aw - 15))" "$((py + ah - 70))" "$ow" "$oh"
    sleep .25
    copy_top_row
    [[ $row =~ ^[0-9]+$ ]] || { printf 'scrollbar click bottom=%q\n' "$row" >&2; exit 1; }
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: wheel (up/down), Shift+PageUp/End and scrollbar drag verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_COMPOSER_TEST:-0} == 1 ]]; then
    wait_stub_ev() {
        for ((i=0;i<60;i++)); do
            grep -Fxq -- "$1" "$run/stub.events" 2>/dev/null && return
            sleep .08
        done
        cat "$run/stub.log" >&2 || true
        printf 'stub event not observed: %s\n' "$1" >&2
        return 1
    }
    # 1. Raw mode passes literal `agent >` directly to PTY without interception.
    keys -k Return -s 150 "echo 'agent > raw-ok' >> '$FLUX_PROBE'" -k Return
    expect_line 'agent > raw-ok'
    # 2. Open composer with Ctrl+Shift+A, type prompt with spaces; no leak to PTY or network.
    keys -M ctrl -M shift -k a -m shift -m ctrl -s 200
    keys 'hola mundo' -s 150
    [[ ! -s $run/stub-requests.jsonl ]]
    # 3. First Ctrl+Enter arms Preview (still NO HTTP request).
    keys -M ctrl -k Return -m ctrl -s 350
    [[ ! -s $run/stub-requests.jsonl ]]
    # 4. Esc returns to Draft without sending; append text and arm Preview again.
    keys -k Escape -s 150 ' dos' -s 150
    keys -M ctrl -k Return -m ctrl -s 350
    [[ ! -s $run/stub-requests.jsonl ]]
    # 5. Second Ctrl+Enter approves exact preview -> stub streams SSE response.
    keys -M ctrl -k Return -m ctrl -s 250
    wait_stub_ev req1-done
    jq -e 'select(.idx == 1) | .has_auth == false and .body.model == "stub-local" and .body.stream == true and .body.messages[0].content == "hola mundo dos"' "$run/stub-requests.jsonl" >/dev/null
    sleep .20
    # Close Finished composer with Esc.
    keys -k Escape -s 150
    # 6. Second request: held SSE stream cancelled mid-flight by Esc -> stub observes EOF.
    keys -M ctrl -M shift -k a -m shift -m ctrl -s 200
    keys 'cancelar flujo' -s 150
    keys -M ctrl -k Return -m ctrl -s 350
    keys -M ctrl -k Return -m ctrl -s 200
    wait_stub_ev req2-started
    keys -k Escape -s 150
    wait_stub_ev req2-cancelled
    keys -k Escape -s 150
    # 7. Selection in the shell is attached to an agent question (opt-in Ctrl+I).
    keys -k Return -s 150 m -k Return
    expect_line 'selection-fixture-ready'
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then read -r px py aw ah <<<"$cur_geom"; break; fi
        prev_geom=$cur_geom; sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    sleep .25
    timeout 4 "$run/drag" "$((px + 13))" "$((py + 84))" "$((px + 151))" "$((py + 84))" "$ow" "$oh"
    keys -M ctrl -M shift -k a -m shift -m ctrl -s 250
    keys 'explica esto' -s 150
    keys -M ctrl -k i -m ctrl -s 200
    keys -M ctrl -k Return -m ctrl -s 350
    keys -M ctrl -k Return -m ctrl -s 250
    wait_stub_ev req3-done
    jq -e 'select(.idx == 3) | .has_auth == false and (.body.messages[0].content | startswith("explica esto\n\n[selection]\nflux-copy áñ 世界"))' "$run/stub-requests.jsonl" >/dev/null
    sleep .2
    keys -k Escape -s 200
    # 8. Shell still alive and composer text never leaked to PTY.
    keys 'b after-composer' -k Return
    expect_line "after-composer=$shell_pid"
    ! grep -Eq 'hola mundo|cancelar flujo' "$FLUX_PROBE"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    wait "$stub_pid" || true; stub_pid=''
    printf '%s: opt-in agent composer modal capture, raw passthrough, preview/approve, SSE, selection attachment and Esc cancel verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_SSH_TEST:-0} == 1 ]]; then
    wait_ssh() {
        for ((i=0;i<60;i++)); do [[ -s $run/$1 ]] && return; sleep .08; done
        tail -20 "$run/sshd.log" >&2 || true; return 1
    }
    keys -k Return -s 150 ss -k Return
    wait_ssh ssh-ready
    ssh_pid=$(<"$run/ssh-ready")
    [[ $ssh_pid =~ ^[0-9]+$ ]]
    keys "stty size > '$run/ssh-before'" -k Return
    wait_ssh ssh-before
    hctl dispatch "hl.dsp.window.float({ action = 'set', window = 'address:$address' })"
    hctl dispatch "hl.dsp.window.resize({ x = 660, y = 444, window = 'address:$address' })"
    sleep .25
    keys "stty size > '$run/ssh-after'; echo áñ世界 > '$run/ssh-unicode'" -k Return
    wait_ssh ssh-after; wait_ssh ssh-unicode
    ! cmp -s "$run/ssh-before" "$run/ssh-after"
    grep -Fxq 'áñ世界' "$run/ssh-unicode"
    keys exit -k Return
    expect_line "ssh-exit=$shell_pid"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"; no_proc "$ssh_pid"
    printf '%s: local SSH over stdio transport, remote PTY resize, Unicode and teardown verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_OSC_TEST:-0} == 1 ]]; then
    title() { hctl -j activewindow | jq -r '.title'; }
    wait_osc_title() {
        for ((i=0;i<30;i++)); do [[ $(title) == *"OSC exit $1"* ]] && return; sleep .08; done
        title >&2; return 1
    }
    keys -k Return -s 150 'o 42' -k Return
    expect_line "osc-42=$shell_pid"
    if [[ ${FLUX_SHELL_INTEGRATION:-0} == 1 ]]; then
        wait_osc_title 42
        keys -M ctrl -M shift -k t -m shift -m ctrl -s 250
        [[ $(title) != *'OSC exit 42'* ]]
        keys 'o 73' -k Return
        wait_osc_title 73
        keys -M ctrl -k Prior -m ctrl -s 200
        wait_osc_title 42
    else
        sleep .25
        [[ $(title) != *'OSC exit'* ]]
    fi
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: shell metadata opt-in=%s, PTY routing and teardown verified\n' "$backend" "${FLUX_SHELL_INTEGRATION:-0}"
    exit 0
fi
if [[ ${FLUX_APP_CURSOR_TEST:-0} == 1 ]]; then
    keys -k Return -s 150 a -k Return
    expect_line "arrow-app-ready=$shell_pid"
    keys -k Up
    expect_line 'arrow-app= 1b 4f 41'
    expect_line "arrow-normal-ready=$shell_pid"
    keys -k Down
    expect_line 'arrow-normal= 1b 5b 42'
    # Bash Readline, with a known first row and no user configuration. A
    # click inside the value must insert in the middle, not merely highlight.
    printf '%s\n' 'bind "set enable-bracketed-paste on"' \
        'printf "\\033[2J\\033[H"' 'echo click-ready >> "$FLUX_PROBE"' \
        'read -er value' '[[ $value =~ ^a+Xa+$ && ${#value} == 17 ]] && echo click-inserted >> "$FLUX_PROBE"' > "$run/edit.sh"
    keys "INPUTRC=/dev/null bash --norc $run/edit.sh" -k Return
    expect_line click-ready
    keys aaaaaaaaaaaaaaaa -s 300
    read -r px py < <(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | .at | @tsv')
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    timeout 4 "$run/drag" "$((px + 70))" "$((py + 84))" "$((px + 70))" "$((py + 84))" "$ow" "$oh"
    keys X -k Return
    expect_line click-inserted
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: live APP_CURSOR and normal arrow bytes verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_BENCH:-0} == 1 ]]; then
    hctl -j activewindow | jq -e --arg a "$address" '.address == $a' >/dev/null
    # Benchmark input paths target only the nested compositor.
    DISPLAY="${DISPLAY-}" python3 "$base/bench.py" "$app" "$backend" "$start_epoch" "$map_epoch" "$wtype" "$run/xkeys"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    exit 0
fi
if [[ ${FLUX_APP_DRAWER_TEST:-0} == 1 ]]; then
    drawer_key() { keys -M ctrl -M shift -k f -m shift -m ctrl -s 150; }
    wait_prefix() {
        for ((i=0;i<50;i++)); do
            if observed=$(grep -Em1 "^$1=" "$FLUX_PROBE"); then printf '%s\n' "${observed#*=}"; return; fi
            sleep .08
        done
        printf 'not observed: %s\n' "$1" >&2; return 1
    }
    keys -k Return -s 150 'h baseline' -k Return
    read -r br bc <<<"$(wait_prefix baseline)"
    drawer_key
    sleep .65
    keys -k Down -k Return
    sleep .65
    if [[ ${FLUX_APP_DRAWER_CAPTURE:-0} == 1 ]]; then
        timeout 4 grim "$run/drawer-preview.png" || printf 'nested capture unavailable\n' >&2
    fi
    keys 'b drawer-must-not-send' -k Return -s 150
    ! grep -Fxq "drawer-must-not-send=$shell_pid" "$FLUX_PROBE"
    keys -k Escape -s 150 'h with-drawer' -k Return
    read -r wr wc <<<"$(wait_prefix with-drawer)"
    [[ $wr == "$br" && $wc -lt $bc ]]
    drawer_key
    drawer_key
    keys 'h after-drawer' -k Return
    read -r ar ac <<<"$(wait_prefix after-drawer)"
    [[ $ar == "$br" && $ac == "$bc" ]]
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    printf '%s: drawer toggle, resize, input focus and close verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_LAYOUT_TEST:-0} == 1 ]]; then
    close_window() {
        hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
        no_proc "$app"; wait "$app"; app=''
    }
    key_split() { keys -M ctrl -M shift -k "$1" -m shift -m ctrl -s 150; }
    keys -k Return -s 150 'b original' -k Return
    expect_line "original=$shell_pid"
    key_split e
    key_split t
    keys -M ctrl -k Prior -m ctrl -s 200
    keys 'b original-focused' -k Return
    old_pids=$(ps --ppid "$app" -o pid=)
    [[ $(wc -w <<<"$old_pids") -eq 3 ]]
    close_window
    for p in $old_pids; do no_proc "$p"; done
    jq -e '(.tabs|length)==2 and (.tabs[0].sessions|length)==2 and .tabs[0].id==.active and .tabs[0].focused==.tabs[0].sessions[1].id' "$run/layout.json"
    [[ $(stat -c '%a' "$run/layout.json") == 600 ]]
    mkdir -- "$run/a" "$run/b" "$run/c"
    jq --arg a "$run/a" --arg b "$run/b" --arg c "$run/c" '.tabs[0].sessions[0].cwd=$a | .tabs[0].sessions[1].cwd=$b | .tabs[1].sessions[0].cwd=$c' "$run/layout.json" >"$run/expected.json"
    cp "$run/expected.json" "$run/layout.json"
    start_app
    keys -k Return -s 150 p -k Return
    expect_line "$run/b"
    key_split Prior
    keys p -k Return
    expect_line "$run/a"
    key_split Next
    keys -M ctrl -k Next -m ctrl -s 200 p -k Return
    expect_line "$run/c"
    keys -M ctrl -k Prior -m ctrl -s 200
    close_window
    diff -u <(jq -S . "$run/expected.json") <(jq -S . "$run/layout.json")
    [[ $(grep -c '^original=' "$FLUX_PROBE") -eq 1 ]]
    printf 'invalid-layout-preserve\n' > "$run/layout.json"
    start_app
    keys -k Return -s 150 'b fresh' -k Return
    expect_line "fresh=$shell_pid"
    close_window
    grep -Fx 'invalid-layout-preserve' "$run/layout.json"
    printf '%s: saved and restored split topology, cwd and focus into new PTYs; invalid file preserved\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_TUI_TEST:-0} == 1 ]]; then
    wait_child() {
        for ((i=0;i<50;i++)); do
            if ps --ppid "$shell_pid" -o comm= | grep -Fxq "$1"; then return; fi
            sleep .08
        done
        printf 'not observed as shell child: %s\n' "$1" >&2; return 1
    }
    keys -k Return -s 150 vv -k Return
    wait_child vim
    sleep .25
    keys 'iFlux TUI áñ 世界' -k Escape -s 150 ':wq' -k Return
    expect_line "vim-exit=$shell_pid"
    grep -Fx 'Flux TUI áñ 世界' "$XDG_RUNTIME_DIR/vim-roundtrip"
    keys tm -k Return
    wait_child 'tmux: client'
    sleep .40
    keys 'b tmux-enter' -k Return
    for ((i=0;i<40;i++)); do grep -Eq '^tmux-enter=[0-9]+$' "$FLUX_PROBE" && break; sleep .1; done
    grep -Eq '^tmux-enter=[0-9]+$' "$FLUX_PROBE"
    ! grep -Fxq "tmux-enter=$shell_pid" "$FLUX_PROBE"
    keys exit -k Return
    expect_line "tmux-exit=$shell_pid"
    keys ht -k Return
    wait_child htop
    sleep .30
    keys q
    expect_line "htop-exit=$shell_pid"
    keys exit -k Return
    no_proc "$shell_pid"
    if kill -0 "$app" 2>/dev/null; then hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"; fi
    no_proc "$app"; wait "$app"; app=''
    printf '%s: Vim wrote Unicode, tmux ran an inner shell, htop opened and accepted q\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_SPLITS_TEST:-0} == 1 ]]; then
    declare -A panes=()
    chord() { keys -M ctrl -M shift -k "$1" -m shift -m ctrl -s 150; }
    tab_key() { keys -M ctrl -k "$1" -m ctrl -s 150; }
    wait_prefix() {
        for ((i=0;i<50;i++)); do
            if observed=$(grep -Em1 "^$1=" "$FLUX_PROBE"); then printf '%s\n' "${observed#*=}"; return; fi
            sleep .08
        done
        printf 'not observed: %s\n' "$1" >&2; return 1
    }
    mark_pane() {
        keys "b $1" -k Return
        panes[$1]=$(wait_prefix "$1")
        [[ ${panes[$1]} =~ ^[0-9]+$ ]]
    }
    new_pane() {
        : > "$FLUX_SHELL_PID"
        chord "$1"
        for ((i=0;i<50;i++)); do [[ -s $FLUX_SHELL_PID ]] && break; sleep .08; done
        [[ -s $FLUX_SHELL_PID ]]
        mark_pane "$2"
        [[ ${panes[$2]} == "$(<"$FLUX_SHELL_PID")" ]]
    }
    keys -k Return
    mark_pane A0
    mkdir "$run/split"
    keys "cd $run/split" -k Return -s 150
    new_pane e A1
    [[ /proc/${panes[A1]}/cwd -ef $run/split ]]
    keys 'cd ..' -k Return -s 150
    new_pane o A2
    [[ /proc/${panes[A2]}/cwd -ef $run ]]
    chord Prior
    expect_focus=A1
    keys 'b a1focused' -k Return
    expect_line "a1focused=${panes[$expect_focus]}"
    new_pane e A3
    [[ /proc/${panes[A3]}/cwd -ef $run ]]
    new_pane t B0
    new_pane o B1
    new_pane t C0
    keys 'h unsplit' -k Return
    read -r full_rows full_cols <<<"$(wait_prefix unsplit)"
    new_pane e C1
    keys 'h c1before' -k Return
    read -r r1 c1 <<<"$(wait_prefix c1before)"
    [[ $r1 -ge 1 && $c1 -ge 2 && $c1 -lt $full_cols && $r1 -le $full_rows ]]
    [[ $(printf '%s\n' "${panes[@]}" | sort -u | wc -l) == 8 ]]
    for pid in "${panes[@]}"; do kill -0 "$pid"; done
    # Output intenso en C1, mantener C0 utilizable, y verificar Ctrl+C de C1.
    keys f -k Return
    expect_line stress-start
    chord Prior
    keys 'b c0responsive' -k Return
    expect_line "c0responsive=${panes[C0]}"
    hctl dispatch "hl.dsp.window.float({ action = 'set', window = 'address:$address' })"
    for i in {1..20}; do
        hctl dispatch "hl.dsp.window.resize({ x = $((600 + (i % 5) * 24)), y = $((400 + (i % 4) * 28)), window = 'address:$address' })" >/dev/null
        sleep .02
    done
    hctl dispatch "hl.dsp.window.resize({ x = 660, y = 444, window = 'address:$address' })"
    sleep .30
    keys 'h c0resized' -k Return
    read -r rz cz <<<"$(wait_prefix c0resized)"
    [[ $cz -lt $c1 && $rz -lt $r1 ]]
    chord Next
    keys -M ctrl -k c -m ctrl -s 150 q -k Return
    expect_line responsive-after-stress
    keys 'h c1resized' -k Return
    read -r r1z c1z <<<"$(wait_prefix c1resized)"
    [[ $r1z == "$rz" && $c1z -ge $((cz - 1)) && $c1z -le $((cz + 1)) ]]
    chord q
    no_proc "${panes[C1]}"
    keys 'b c0after' -k Return
    expect_line "c0after=${panes[C0]}"
    keys 'h c0collapsed' -k Return
    read -r rzc czc <<<"$(wait_prefix c0collapsed)"
    [[ $rzc == "$rz" && $czc -gt $cz ]]
    tab_key Prior
    keys 'b b1after' -k Return
    expect_line "b1after=${panes[B1]}"
    tab_key Prior
    keys 'b a3after' -k Return
    expect_line "a3after=${panes[A3]}"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    for pid in "${panes[@]}"; do no_proc "$pid"; done
    printf '%s: 3 tabs/8 PTYs; splits, focus under load, stty resize, collapse and teardown verified\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_TABS_TEST:-0} == 1 ]]; then
    shell_a=$shell_pid
    keys -k Return -s 150 'b first' -k Return
    expect_line "first=$shell_a"
    keys 'g' -k Return
    expect_line "background-start=$shell_a"
    keys -M ctrl -M shift -k t -m shift -m ctrl
    shell_b=''
    for ((i=0;i<50;i++)); do
        shell_b=$(<"$FLUX_SHELL_PID")
        [[ $shell_b =~ ^[0-9]+$ && $shell_b != "$shell_a" ]] && break
        sleep .08
    done
    [[ $shell_b =~ ^[0-9]+$ && $shell_b != "$shell_a" ]]
    keys 'b second' -k Return
    expect_line "second=$shell_b"
    expect_line "background-end=$shell_a"
    keys -M ctrl -k Prior -m ctrl -s 250 'b first-return' -k Return
    expect_line "first-return=$shell_a"
    keys -M ctrl -k Next -m ctrl -s 250 'b second-return' -k Return
    expect_line "second-return=$shell_b"
    keys 'l' -k Return
    job_b=''
    for ((i=0;i<35;i++)); do
        job_b=$(ps --ppid "$shell_b" -o pid= -o comm= | awk '$2 == "sleep" {print $1; exit}' || true)
        [[ $job_b =~ ^[0-9]+$ ]] && break
        sleep .10
    done
    [[ $job_b =~ ^[0-9]+$ ]]
    keys -M ctrl -M shift -k w -m shift -m ctrl
    no_proc "$shell_b"
    no_proc "$job_b"
    keys 'b first-survives' -k Return
    expect_line "first-survives=$shell_a"
    keys -M ctrl -M shift -k w -m shift -m ctrl
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_a"
    printf '%s: two PTYs, background completion, switching preserves PIDs, pane close terminates foreground and last tab closes window\n' "$backend"
    exit 0
fi
if [[ ${FLUX_APP_CLIP_TEST:-0} == 1 || ${FLUX_POINTER_PROBE:-0} == 1 ]]; then
    keys -k Return -s 300 m -k Return
    expect_line 'selection-fixture-ready'
    # Hyprland may finalize tiling after first map; wait for stable window geometry so
    # absolute virtual-pointer coordinates do not use a stale position.
    px= py= aw= ah= prev_geom=
    for ((i=0;i<40;i++)); do
        cur_geom=$(hctl -j activewindow | jq -er --arg a "$address" 'select(.address == $a) | [.at[0], .at[1], .size[0], .size[1]] | @tsv' || true)
        if [[ -n $cur_geom && $cur_geom == "${prev_geom-}" ]]; then
            read -r px py aw ah <<<"$cur_geom"
            break
        fi
        prev_geom=$cur_geom
        sleep .12
    done
    [[ ${px-} =~ ^[0-9]+$ && ${py-} =~ ^[0-9]+$ && ${aw-} =~ ^[0-9]+$ && ${ah-} =~ ^[0-9]+$ ]]
    read -r ow oh < <(hctl -j monitors | jq -er '.[0] | select(.scale == 1 and .x == 0 and .y == 0) | [.width, .height] | @tsv')
    # Row 0 at scale 1: tabbar 42 + pane header 28 + padding 6 -> y=76
    # (row center y=84). Horizontally grid starts at x=12 (pane_gap 6 +
    # padding 6); span 139px covers 'flux-copy áñ 世界' (17 cells).
    timeout 4 "$run/drag" "$((px + 13))" "$((py + 84))" "$((px + 151))" "$((py + 84))" "$ow" "$oh"
    hctl cursorpos
    if [[ ${FLUX_APP_CLIP_TEST:-0} == 1 ]]; then
        keys -M ctrl -M shift -k c -m shift -m ctrl
        observed=''
        for ((i=0;i<8;i++)); do
            observed=$(timeout 1 wl-paste --no-newline 2>>"$run/clipboard-paste.log" || true)
            [[ $observed == 'flux-copy áñ 世界' ]] && break
            sleep .15
        done
        [[ $observed == 'flux-copy áñ 世界' ]] || { printf 'unexpected selection clipboard text: %q\n' "$observed" >&2; exit 1; }
        wl-copy --foreground 'u áñ 世界' >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
        sleep .25
        keys -M ctrl -M shift -k v -m shift -m ctrl -s 350 -k Return
        expect_line 'áñ 世界'
        kill "$clip_owner"; wait "$clip_owner" || true; clip_owner=''
        # Chrome clicks (scale 1, relative to active window width aw): drawer
        # toggle shrinks the grid (stty size), the palette opens a new tab,
        # and the tabbar selects/closes tabs.
        if [[ $aw -ge 700 && $ah -ge 400 ]]; then
            click() { timeout 4 "$run/drag" "$((px + $1))" "$((py + $2))" "$((px + $1))" "$((py + $2))" "$ow" "$oh"; }
            n0=$(grep -Ec '^[0-9]+ [0-9]+$' "$FLUX_PROBE" || true)
            keys -k Return -s 200 s -k Return
            for ((i=0;i<40;i++)); do [[ $(grep -Ec '^[0-9]+ [0-9]+$' "$FLUX_PROBE" || true) -gt $n0 ]] && break; sleep .1; done
            cols_before=$(grep -E '^[0-9]+ [0-9]+$' "$FLUX_PROBE" | tail -1 | cut -d' ' -f2)
            n1=$(grep -Ec '^[0-9]+ [0-9]+$' "$FLUX_PROBE" || true)
            click $((aw - 16)) $((ah - 12)) # bottom-right drawer icon
            sleep .35
            keys -k Escape # return keyboard focus to terminal while drawer stays open
            sleep .15
            keys -k Return -s 200 s -k Return
            for ((i=0;i<40;i++)); do [[ $(grep -Ec '^[0-9]+ [0-9]+$' "$FLUX_PROBE" || true) -gt $n1 ]] && break; sleep .1; done
            cols_after=$(grep -E '^[0-9]+ [0-9]+$' "$FLUX_PROBE" | tail -1 | cut -d' ' -f2)
            [[ $cols_after -lt $cols_before ]] || { printf 'drawer click did not shrink grid: %s -> %s\n' "$cols_before" "$cols_after"; exit 1; }
            click $((aw - 16)) $((ah - 12)) # close even after Esc returned focus to the PTY
            sleep .35
            keys 'h restored' -k Return
            expect_line "restored=$(grep -E '^[0-9]+ [0-9]+$' "$FLUX_PROBE" | head -1)"
            # Tool buttons are 28x28 centered in their 32 px slots (y=18 is
            # inside 7..35 of the 42 px tabbar).
            click $((aw - 16)) 18 # tab bar settings gear opens modal
            sleep .25
            keys -k Escape
            sleep .2
            shell_a=$shell_pid
            click $((aw - 48)) 18 # magnifier next to settings
            sleep .25
            keys 'new tab' -k Return
            shell_b=''
            for ((i=0;i<50;i++)); do
                shell_b=$(<"$FLUX_SHELL_PID")
                [[ $shell_b =~ ^[0-9]+$ && $shell_b != "$shell_a" ]] && break
                sleep .08
            done
            [[ $shell_b =~ ^[0-9]+$ && $shell_b != "$shell_a" ]]
            click 100 18 # tabbar: select tab 0 (full-height contiguous tab)
            sleep .25
            keys 'b back-on-a' -k Return
            expect_line "back-on-a=$shell_a"
            # With 2 tabs each slot is 200 px: tab 1 spans 200..400 and its
            # 22 px close zone starts at 378, so x=388 is its × center.
            click 388 18 # tabbar: close tab 1 via its × button
            sleep .35
            no_proc "$shell_b"
            # `+` is the 28 px full-height area right after the single 200 px
            # tab (x=200..228); clicking it opens a new active tab.
            click 214 21
            sleep .25
            shell_plus=''
            for ((i=0;i<50;i++)); do
                shell_plus=$(<"$FLUX_SHELL_PID")
                [[ $shell_plus =~ ^[0-9]+$ && $shell_plus != "$shell_a" ]] && break
                sleep .08
            done
            [[ $shell_plus =~ ^[0-9]+$ && $shell_plus != "$shell_a" ]]
            keys -M ctrl -M shift -k w -m shift -m ctrl -s 250
            no_proc "$shell_plus"
            kill -0 "$shell_a"
            # Both split buttons live in the pane header (y=42..70), not the tabs.
            for offset in 75 49; do
                : > "$FLUX_SHELL_PID"
                click $((aw - offset)) 56
                for ((i=0;i<50;i++)); do [[ -s $FLUX_SHELL_PID ]] && break; sleep .08; done
                split_pid=$(<"$FLUX_SHELL_PID")
                [[ $split_pid =~ ^[0-9]+$ && $split_pid != "$shell_a" ]]
                keys "b header-$offset" -k Return
                expect_line "header-$offset=$split_pid"
                keys -M ctrl -M shift -k q -m shift -m ctrl -s 200
                no_proc "$split_pid"
                kill -0 "$shell_a"
            done
        fi
        printf 'GTK-independent clipboard smoke: mouse selection copied, text pasted into PTY, chrome clicks verified (%s)\n' "$backend"
    fi
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    exit 0
fi
if [[ -n ${FLUX_CLIP_PROBE:-} ]]; then
    export FLUX_CLIP_PRIVATE=1
    clip_env=(env -u DISPLAY)
    if [[ $backend == xwayland ]]; then clip_env=(env -u WAYLAND_DISPLAY DISPLAY="$DISPLAY"); fi
    wl-copy --foreground 'Del otro lado: ñ漢' >"$run/clipboard-copy.log" 2>&1 & clip_owner=$!
    observed=''
    for ((i=0;i<8;i++)); do
        observed=$(timeout 1 "${clip_env[@]}" "$FLUX_CLIP_PROBE" read 2>>"$run/clipboard-read.log" || true)
        [[ $observed == 'Del otro lado: ñ漢' ]] && break
        sleep .15
    done
    [[ $observed == 'Del otro lado: ñ漢' ]] || { printf 'read did not reach isolated clipboard (see logs)\n' >&2; exit 1; }
    kill "$clip_owner"; wait "$clip_owner" || true; clip_owner=''
    "${clip_env[@]}" "$FLUX_CLIP_PROBE" write >"$run/clipboard-write.log" 2>&1 & clip_owner=$!
    observed=''
    for ((i=0;i<8;i++)); do
        observed=$(timeout 1 wl-paste --no-newline 2>>"$run/clipboard-paste.log" || true)
        [[ $observed == 'Flux: áñ 世界' ]] && break
        sleep .15
    done
    [[ $observed == 'Flux: áñ 世界' ]] || { printf 'write did not reach isolated Wayland clipboard (see logs)\n' >&2; exit 1; }
    kill "$clip_owner"; wait "$clip_owner" || true; clip_owner=''
    printf 'arboard read/write tested with Unicode (%s), using only the isolated clipboard\n' "$backend"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    exit 0
fi
if [[ ${FLUX_SAMPLE_MEMORY:-0} == 1 ]]; then
    sleep 2
    awk '$1 == "Rss:" || $1 == "Pss:" {print}' "/proc/$app/smaps_rollup"
    hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
    no_proc "$app"; wait "$app"; app=''
    no_proc "$shell_pid"
    exit 0
fi
unicode_cmd='u áñ 世界'
if [[ ${FLUX_DIAGNOSE_SPACE_BUG:-0} == 1 ]]; then
    printf 'diagnóstico: Unicode sin espacios literales; no valida barra espaciadora\n'
    unicode_cmd='u${fxsep}áñ${fxsep}世界'
fi
keys -k Return -s 300 p -k Return -s 150 "$unicode_cmd" -k Return -s 150 s -k Return
expect_line "$PWD"
expect_line 'áñ 世界'
for ((i=0;i<40;i++)); do grep -Eq '^[0-9]+ [0-9]+$' "$FLUX_PROBE" && break; sleep .1; done
before=$(grep -E '^[0-9]+ [0-9]+$' "$FLUX_PROBE" | tail -1)
hctl dispatch "hl.dsp.window.float({ action = 'set', window = 'address:$address' })"
hctl dispatch "hl.dsp.window.resize({ x = 650, y = 435, window = 'address:$address' })"
sleep .35
keys 's' -k Return
for ((i=0;i<40;i++)); do [[ $(grep -Ec '^[0-9]+ [0-9]+$' "$FLUX_PROBE") -ge 2 ]] && break; sleep .1; done
after=$(grep -E '^[0-9]+ [0-9]+$' "$FLUX_PROBE" | tail -1)
[[ $before != "$after" ]] || { printf 'stty no cambió: %s\n' "$before"; exit 1; }
printf 'stty pasó de %s a %s\n' "$before" "$after"
keys 'w' -k Return
expect_line 'sleep-start'
keys -M ctrl -k c -m ctrl -s 150 k -k Return
expect_line 'responsive'
! grep -Fxq 'sleep-finished' "$FLUX_PROBE" || exit 1
if [[ ${FLUX_STRESS_RENDER:-0} == 1 ]]; then
    keys f -k Return
    expect_line 'stress-start'
    sleep 1
    interrupted_at=$(date +%s%N)
    keys -M ctrl -k c -m ctrl -s 150 q -k Return
    expect_line 'responsive-after-stress'
    printf 'output stress: shell responsive in %s ms after dispatching Ctrl+C\n' "$(( ($(date +%s%N) - interrupted_at) / 1000000 ))"
fi
keys exit -k Return
no_proc "$shell_pid"
if kill -0 "$app" 2>/dev/null; then hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"; fi
no_proc "$app"; wait "$app"; app=''
start_app
keys -k Return -s 300 l -k Return
job=''
for ((i=0;i<35;i++)); do
    job=$(ps --ppid "$shell_pid" -o pid= -o comm= | awk '$2 == "sleep" {print $1; exit}' || true)
    [[ $job =~ ^[0-9]+$ ]] && break
    sleep .10
done
[[ $job =~ ^[0-9]+$ ]] || { printf 'no se confirmó que la shell tuviera un trabajo de primer plano\n' >&2; exit 1; }
hctl dispatch "hl.dsp.window.close({ window = 'address:$address' })"
no_proc "$app"; wait "$app"; app=''
no_proc "$shell_pid"
no_proc "$job"
printf '%s: tested pwd, Unicode, geometry, Ctrl+C, exit and close during a foreground job (no survivors)\n' "$backend"
