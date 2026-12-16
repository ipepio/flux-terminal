#!/usr/bin/env bash
# Build a local tarball from Release artifacts; neither installs nor publishes.
set -euo pipefail
[[ $(uname -s) == Linux ]]
if [[ $# != 2 ]]; then printf 'Usage: %s RELEASE_DIR OUTPUT.tar.gz\n' "$0" >&2; exit 2; fi
release=$(realpath -e -- "$1")
out=$(realpath -m -s -- "$2")
[[ ! -e $out && ! -L $out ]] || { printf 'Refusing to overwrite %s\n' "$out" >&2; exit 2; }
root=$(cd -- "$(dirname -- "$0")/.." && pwd)
cd -- "$root"
stage=$(mktemp -d -- "$(dirname -- "$out")/.flux-pkg.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
pkg="$stage/flux-linux"
install -d -m 755 "$pkg/bin" "$pkg/share/applications" "$pkg/share/icons/hicolor/512x512/apps" "$pkg/share/icons/hicolor/scalable/apps" "$pkg/share/flux/config" "$pkg/share/flux/contrib"
install -m 755 "$release/flux-app" "$release/flux-app-light" "$pkg/bin/"
if [[ -f crates/flux-agent/Cargo.toml ]]; then
    install -m 755 "$release/flux-agent" "$pkg/bin/"
fi
install -m 644 README.md "$pkg/README.md"
install -m 644 packaging/com.flux.Terminal.desktop "$pkg/share/applications/"
install -m 644 packaging/com.flux.Terminal.Light.desktop "$pkg/share/applications/"
install -m 644 packaging/com.flux.Terminal.png "$pkg/share/icons/hicolor/512x512/apps/"
install -m 644 packaging/com.flux.Terminal.svg packaging/com.flux.Terminal-symbolic.svg "$pkg/share/icons/hicolor/scalable/apps/"
install -m 644 config/default.toml "$pkg/share/flux/config/default.toml"
install -m 644 contrib/flux.bash contrib/flux.zsh contrib/flux.fish "$pkg/share/flux/contrib/"
# SPDX expressions as declared by Cargo packages, not a license audit.
host=$(rustc -vV | awk '/^host: / {print $2}')
cargo metadata --locked --offline --format-version 1 --filter-platform "$host" | python3 -c '
import json, sys
packages = json.load(sys.stdin)["packages"]
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    print(p["name"], p["version"], p["license"] or "UNDECLARED", sep="\t")
' > "$pkg/cargo-license-inventory.tsv"
if [[ -d vendor ]]; then
    while IFS= read -r -d '' path; do
        install -D -m 644 "$path" "$pkg/share/flux/$path"
    done < <(find vendor -type f \( -name 'LICENSE*' -o -name 'COPYING*' -o -name 'NOTICE*' \) -print0)
fi
tar --format=gnu --sort=name --owner=0 --group=0 --numeric-owner \
    --mtime="@${SOURCE_DATE_EPOCH:-0}" -C "$stage" -cf - flux-linux | gzip -n > "$stage/archive.tar.gz"
# Link atomically without replacing an archive created by another process.
ln -T -- "$stage/archive.tar.gz" "$out"
sha256sum -- "$out"
