#!/usr/bin/env bash
# Install flux-app-light for the current user; no root, builds or downloads.
set -euo pipefail

die() { printf 'error: %s\n' "$*" >&2; exit 1; }

usage() {
    cat <<'EOF'
Usage: scripts/install-linux.sh [--release-dir DIR] [--force]

Install the existing release for the current user (never uses sudo):
  binary   ${XDG_BIN_DIR:-$HOME/.local/bin}/flux-app-light
  desktop  ${XDG_DATA_HOME:-$HOME/.local/share}/applications/com.flux.Flux.desktop
  icon     ${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps/com.flux.Terminal.png
  icon-svg ${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/com.flux.Terminal.svg
  symbolic ${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/com.flux.Terminal-symbolic.svg
  config   ${XDG_CONFIG_HOME:-$HOME/.config}/flux/config.toml (template only if absent)

Options:
  --release-dir DIR  Directory containing the release flux-app-light
                     (default: <repo>/target/release)
  --force            Atomically replace existing regular binary/desktop/icon
                     files owned by this app; never touches an existing config
  --help             Show this help

Removes the old com.flux.Terminal.desktop and com.flux.Terminal.Light.desktop
launchers only if they are regular files recognized as previous Flux
Terminal launchers.
EOF
}

force=0
release_arg=
while (($#)); do
    case $1 in
        --help)
            usage
            exit 0
            ;;
        --force)
            force=1
            shift
            ;;
        --release-dir)
            if (($# < 2)) || [[ -z $2 || $2 == -* ]]; then
                printf 'error: --release-dir requires a directory argument\n' >&2
                exit 2
            fi
            if [[ -n $release_arg ]]; then
                printf 'error: --release-dir specified more than once\n' >&2
                exit 2
            fi
            release_arg=$2
            shift 2
            ;;
        --release-dir=*)
            value=${1#*=}
            if [[ -z $value || $value == -* ]]; then
                printf 'error: --release-dir requires a directory argument\n' >&2
                exit 2
            fi
            if [[ -n $release_arg ]]; then
                printf 'error: --release-dir specified more than once\n' >&2
                exit 2
            fi
            release_arg=$value
            shift
            ;;
        *)
            printf 'error: unknown argument: %s\n' "$1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ $(uname -s) != Linux ]]; then
    die 'this installer supports Linux only'
fi

root=$(cd -- "$(dirname -- "$0")/.." && pwd -P)

if [[ -n $release_arg ]]; then
    release_dir=$(realpath -e -- "$release_arg") || die "release directory does not exist: $release_arg"
else
    release_dir=$(realpath -e -- "$root/target/release") || die "default release directory does not exist: $root/target/release"
fi
[[ -d $release_dir ]] || die "release path is not a directory: $release_dir"

src_bin=$release_dir/flux-app-light
if [[ -L $src_bin || ! -f $src_bin || ! -x $src_bin ]]; then
    die "release must contain a regular executable flux-app-light: $src_bin"
fi

src_config=$root/config/default.toml
src_desktop=$root/packaging/com.flux.Flux.desktop
src_icon=$root/packaging/com.flux.Terminal.png
src_svg=$root/packaging/com.flux.Terminal.svg
src_symbolic=$root/packaging/com.flux.Terminal-symbolic.svg
for src in "$src_config" "$src_desktop" "$src_icon" "$src_svg" "$src_symbolic"; do
    if [[ -L $src || ! -f $src || ! -r $src ]]; then
        die "missing or invalid source file: $src"
    fi
done

if [[ -z ${HOME:-} || $HOME != /* || ! -d $HOME ]]; then
    die 'HOME must be an absolute existing directory'
fi
home=$(realpath -e -- "$HOME") || die 'cannot resolve HOME'
[[ $home != / ]] || die 'HOME must not be /'

resolve_dir() {
    local label=$1 value=$2 varname=$3 out
    [[ -n $value ]] || die "$label is empty"
    [[ $value == /* ]] || die "$label must be an absolute path: $value"
    out=$(realpath -m -s -- "$value") || die "invalid $label: $value"
    [[ $out != / ]] || die "$label must not be /"
    printf -v "$varname" '%s' "$out"
}

resolve_dir 'bin directory' "${XDG_BIN_DIR:-$home/.local/bin}" bin_dir
resolve_dir 'data directory' "${XDG_DATA_HOME:-$home/.local/share}" data_home
resolve_dir 'config directory' "${XDG_CONFIG_HOME:-$home/.config}" config_home

appl_dir=$data_home/applications
icon_dir=$data_home/icons/hicolor/512x512/apps
scalable_dir=$data_home/icons/hicolor/scalable/apps
cfg_dir=$config_home/flux
bin_target=$bin_dir/flux-app-light
desktop_target=$appl_dir/com.flux.Flux.desktop
legacy_desktops=(
    "$appl_dir/com.flux.Terminal.desktop"
    "$appl_dir/com.flux.Terminal.Light.desktop"
)
icon_target=$icon_dir/com.flux.Terminal.png
icon_svg_target=$scalable_dir/com.flux.Terminal.svg
icon_symbolic_target=$scalable_dir/com.flux.Terminal-symbolic.svg
cfg_target=$cfg_dir/config.toml

if [[ -e $cfg_target || -L $cfg_target ]]; then
    cfg_exists=1
else
    cfg_exists=0
fi

# Walk a normalized absolute path without following symlinks. With create=1,
# missing directory components are created with mode 0755.
walk_dir() {
    local dir=$1 create=$2 cur="" rest=$1 comp
    [[ $dir == /* ]] || die "destination path is not absolute: $dir"
    while [[ -n $rest ]]; do
        rest=${rest#/}
        comp=${rest%%/*}
        if [[ $rest == */* ]]; then rest=${rest#*/}; else rest=""; fi
        [[ -n $comp ]] || continue
        cur+="/$comp"
        if [[ -L $cur ]]; then
            die "refusing symlink in destination path: $cur"
        fi
        if [[ -e $cur ]]; then
            [[ -d $cur ]] || die "destination path component is not a directory: $cur"
        elif [[ $create == 1 ]]; then
            mkdir -m 755 -- "$cur" 2>/dev/null || {
                if [[ ! -d $cur || -L $cur ]]; then
                    die "cannot create destination directory: $cur"
                fi
            }
        fi
    done
}

is_legacy_flux_desktop() {
    local file=$1
    [[ -f $file && ! -L $file ]] || return 1
    grep -Fxq -- 'Exec=flux-app-light' "$file" || return 1
    grep -Fxq -e 'Name=Flux Terminal' -e 'Name=Flux Terminal (Light)' -- "$file" || return 1
    grep -Fxq \
        -e 'Icon=com.flux.Terminal' \
        -e 'Icon=utilities-terminal' \
        -e 'StartupWMClass=com.flux.Terminal' \
        -- "$file"
}

validate_target() {
    local target=$1
    if [[ -L $target ]]; then
        die "refusing to manage symlink target: $target"
    fi
    if [[ -e $target ]]; then
        if ((force == 0)); then
            die "target already exists: $target (use --force to replace app artifacts)"
        fi
        [[ -f $target ]] || die "refusing to replace non-regular target: $target"
    fi
}

# Each artifact is validated, backed up and committed in this order; rollback
# runs in reverse. The config template joins the list only when absent.
names=(bin desktop icon icon_svg icon_symbolic)
targets=("$bin_target" "$desktop_target" "$icon_target" "$icon_svg_target" "$icon_symbolic_target")
sources=("$src_bin" "$src_desktop" "$src_icon" "$src_svg" "$src_symbolic")
modes=(0755 0644 0644 0644 0644)
display_modes=(0755 0644 0644 0644 0644)
labels=(binary desktop icon icon-svg symbolic)

for target in "${targets[@]}"; do
    validate_target "$target"
done

existed=()
for target in "${targets[@]}"; do
    if [[ -f $target && ! -L $target ]]; then
        existed+=(1)
    else
        existed+=(0)
    fi
done

if ((cfg_exists == 0)); then
    names+=(config)
    targets+=("$cfg_target")
    sources+=("$src_config")
    modes+=(0600)
    display_modes+=('0600 template')
    labels+=(config)
    existed+=(0)
fi

# Prevalidate every destination directory before creating anything.
dirs=("$bin_dir" "$appl_dir" "$icon_dir" "$scalable_dir")
if ((cfg_exists == 0)); then
    dirs+=("$cfg_dir")
fi
for dir in "${dirs[@]}"; do
    walk_dir "$dir" 0
done
for dir in "${dirs[@]}"; do
    walk_dir "$dir" 1
done

tmp=()
bak=()
committed=()
for ((i = 0; i < ${#names[@]}; i++)); do
    tmp[i]=
    bak[i]=
    committed[i]=0
done

cleanup() {
    local i f
    for ((i = 0; i < ${#names[@]}; i++)); do
        for f in "${tmp[i]}" "${bak[i]}"; do
            if [[ -n $f && ( -e $f || -L $f ) ]]; then
                rm -f -- "$f" 2>/dev/null || true
            fi
        done
    done
}

rollback() {
    local failed=0 i target keep
    for ((i = ${#names[@]} - 1; i >= 0; i--)); do
        ((committed[i])) || continue
        target=${targets[i]}
        if ((existed[i])); then
            if [[ -n ${bak[i]} ]] && mv -T -f -- "${bak[i]}" "$target"; then
                bak[i]=
            else
                keep=${bak[i]}
                bak[i]=
                printf 'error: could not restore %s; original kept at %s\n' "$target" "$keep" >&2
                failed=1
            fi
        elif ! rm -f -- "$target"; then
            printf 'error: could not remove partial %s %s\n' "${names[i]}" "$target" >&2
            failed=1
        fi
        committed[i]=0
    done
    return "$failed"
}

on_signal() {
    rollback || true
    exit "$1"
}

trap cleanup EXIT
trap 'on_signal 130' INT
trap 'on_signal 143' TERM

for ((i = 0; i < ${#names[@]}; i++)); do
    dir=${targets[i]%/*}
    tmp[i]=$(mktemp -- "$dir/.flux-install.XXXXXX") || die "cannot create temporary file in $dir"
    cp -- "${sources[i]}" "${tmp[i]}" || die "cannot copy ${sources[i]}"
    chmod "${modes[i]}" -- "${tmp[i]}" || die "cannot set mode on ${tmp[i]}"
done

for ((i = 0; i < ${#names[@]}; i++)); do
    ((existed[i])) || continue
    dir=${targets[i]%/*}
    bak[i]=$(mktemp -- "$dir/.flux-backup.XXXXXX") || die "cannot create backup file in $dir"
    cp -p -- "${targets[i]}" "${bak[i]}" || die "cannot back up ${targets[i]}"
done

# Without an existing target, link the prepared inode into place atomically so a
# concurrently created file is never overwritten. With --force on a regular
# file, rename replaces the old inode atomically.
commit_artifact() {
    local tmp=$1 target=$2 existed=$3
    if ((existed)); then
        mv -T -f -- "$tmp" "$target"
    else
        ln -T -- "$tmp" "$target" || return 1
        rm -f -- "$tmp" || true
    fi
}

for ((i = 0; i < ${#names[@]}; i++)); do
    if ! commit_artifact "${tmp[i]}" "${targets[i]}" "${existed[i]}"; then
        printf 'error: failed to install %s\n' "${targets[i]}" >&2
        rollback || true
        exit 1
    fi
    tmp[i]=
    committed[i]=1
done

legacy_removed=()
for legacy_desktop in "${legacy_desktops[@]}"; do
    if [[ -L $legacy_desktop ]]; then
        printf 'warning: legacy launcher is a symlink; left untouched: %s\n' "$legacy_desktop" >&2
    elif [[ -e $legacy_desktop ]]; then
        if [[ -f $legacy_desktop ]] && is_legacy_flux_desktop "$legacy_desktop"; then
            if rm -f -- "$legacy_desktop"; then
                legacy_removed+=("$legacy_desktop")
            else
                printf 'warning: could not remove legacy launcher; left untouched: %s\n' "$legacy_desktop" >&2
            fi
        else
            printf 'warning: legacy launcher not recognized; left untouched: %s\n' "$legacy_desktop" >&2
        fi
    fi
done

if command -v update-desktop-database >/dev/null 2>&1; then
    if ! update-desktop-database "$appl_dir" >/dev/null 2>&1; then
        printf 'warning: update-desktop-database failed (non-fatal)\n' >&2
    fi
fi

on_path=0
rest=${PATH:-}
while [[ -n $rest ]]; do
    entry=${rest%%:*}
    if [[ $rest == *:* ]]; then rest=${rest#*:}; else rest=""; fi
    if [[ $entry == "$bin_dir" ]]; then
        on_path=1
        break
    fi
done

printf 'Installed Flux Terminal:\n'
for ((i = 0; i < ${#names[@]}; i++)); do
    printf '  %-9s %s (%s)\n' "${labels[i]}:" "${targets[i]}" "${display_modes[i]}"
done
if ((cfg_exists)); then
    printf '  %-9s %s (preserved existing)\n' 'config:' "$cfg_target"
fi
if ((${#legacy_removed[@]})); then
    for legacy_desktop in "${legacy_removed[@]}"; do
        printf '  %-9s %s (legacy removed)\n' 'legacy:' "$legacy_desktop"
    done
fi
if ((on_path)); then
    printf 'Launch: flux-app-light\n'
else
    printf 'Note: %s is not in PATH.\n' "$bin_dir"
    printf 'Launch: %s\n' "$bin_target"
fi
