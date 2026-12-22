#!/usr/bin/env bash
# Construye "Flux Terminal.app" para macOS a partir del binario ya compilado.
#
# Uso: bash scripts/package-macos.sh [BIN_DIR] [APP_DIR]
#   BIN_DIR  directorio con flux-app-light (por defecto target/release)
#   APP_DIR  ruta del .app a crear (por defecto BIN_DIR/Flux Terminal.app)
#
# No descarga nada ni compila: usa el binario existente, genera el icono si
# falta y firma ad-hoc (sin certificado de desarrollador).
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

bin_dir=${1:-target/release}
app=${2:-$bin_dir/Flux Terminal.app}
binary="$bin_dir/flux-app-light"
icon="target/AppIcon.icns"

if [[ ! -x $binary ]]; then
    printf 'falta el binario %s: compila antes con\n  cargo build --release -p flux-app-light\n' "$binary" >&2
    exit 2
fi

if [[ ! -f $icon ]]; then
    python3 scripts/make-macos-icon.py "$icon"
fi

rm -rf -- "$app"
mkdir -p -- "$app/Contents/MacOS" "$app/Contents/Resources"

cp -- "$binary" "$app/Contents/MacOS/flux-app-light"
cp -- packaging/macos/Info.plist "$app/Contents/Info.plist"
cp -- "$icon" "$app/Contents/Resources/AppIcon.icns"

# Firma ad-hoc: suficiente para ejecutar en local sin Gatekeeper bloqueando.
# No sirve para distribuir: eso requiere Developer ID y notarización.
codesign --force --sign - --timestamp=none "$app" >/dev/null 2>&1 ||
    printf 'aviso: no se pudo firmar ad-hoc; macOS puede pedir confirmación\n' >&2

printf 'app: %s\n' "$app"
