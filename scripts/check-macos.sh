#!/usr/bin/env bash
# Gate de macOS: mismo contrato que scripts/check.sh, sin `flux-app`.
#
# `flux-app` es el baseline GPUI de Linux y no compila en macOS (sus shaders
# Metal fallan en build-time), así que el gate cubre el núcleo PTY, el
# workspace, el cajón de archivos, la UI ligera y el cliente del agente.
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

cargo_flags=(--locked)
case ${FLUX_OFFLINE:-0} in
    0) ;;
    1) cargo_flags+=(--offline) ;;
    *) printf 'FLUX_OFFLINE must be 0 or 1\n' >&2; exit 2 ;;
esac

packages=(-p flux-terminal -p flux-workspace -p flux-files -p flux-app-light -p flux-agent)

rustc --version
cargo --version
cargo fmt --all -- --check
cargo clippy "${cargo_flags[@]}" "${packages[@]}" --all-targets -- -D warnings
cargo clippy "${cargo_flags[@]}" -p flux-app-light --features agent-ui --all-targets -- -D warnings
cargo test "${cargo_flags[@]}" "${packages[@]}"
cargo test "${cargo_flags[@]}" -p flux-app-light --features agent-ui
cargo build "${cargo_flags[@]}" --release -p flux-app-light
