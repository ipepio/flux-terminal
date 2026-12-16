#!/usr/bin/env bash
# Local and CI build gate. Does not launch GUI tests or contact an AI provider.
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

cargo_flags=(--locked)
case ${FLUX_OFFLINE:-0} in
    0) ;;
    1) cargo_flags+=(--offline) ;;
    *) printf 'FLUX_OFFLINE must be 0 or 1\n' >&2; exit 2 ;;
esac

rustc --version
cargo --version
cargo fmt --all -- --check
cargo check "${cargo_flags[@]}" --workspace --all-targets
cargo clippy "${cargo_flags[@]}" --workspace --all-targets -- -D warnings
cargo clippy "${cargo_flags[@]}" -p flux-app-light --features agent-ui --all-targets -- -D warnings
cargo test "${cargo_flags[@]}" --workspace
cargo test "${cargo_flags[@]}" -p flux-app-light --features agent-ui
if [[ -n ${FLUX_RELEASE_TARGET_DIR:-} ]]; then
    export CARGO_TARGET_DIR="$FLUX_RELEASE_TARGET_DIR"
fi
cargo build "${cargo_flags[@]}" --release --workspace
