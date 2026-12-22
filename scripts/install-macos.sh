#!/usr/bin/env bash
# Instala Flux Terminal para el usuario actual en macOS, sin sudo.
#
# Uso: bash scripts/install-macos.sh [--force] [--app-dir DIR] [--agent-ui | --release-dir DIR]
#   --agent-ui        compila e instala la variante con agente en lugar de la ligera
#   --app-dir DIR     destino del .app (por defecto ~/Applications)
#   --release-dir DIR binarios ya compilados (por defecto target/release)
#   --force           sustituye una instalación previa conservando la config
#
# Deja "Flux Terminal.app" en ~/Applications y, solo si no existe, una
# plantilla de configuración en ~/Library/Application Support/flux/config.toml.
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

force=0
app_dir="$HOME/Applications"
release_dir=""
agent_ui=0
while (($#)); do
    case $1 in
        --force) force=1 ;;
        --agent-ui) agent_ui=1 ;;
        --app-dir) app_dir=${2:?--app-dir necesita un valor}; shift ;;
        --release-dir) release_dir=${2:?--release-dir necesita un valor}; shift ;;
        -h | --help)
            sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            printf 'opción desconocida: %s\n' "$1" >&2
            exit 2
            ;;
    esac
    shift
done

app="$app_dir/Flux Terminal.app"
config_dir="$HOME/Library/Application Support/flux"
config="$config_dir/config.toml"

if [[ -d $app && $force -eq 0 ]]; then
    printf 'ya existe %s; usa --force para actualizarlo\n' "$app" >&2
    exit 1
fi

if ((agent_ui)); then
    if [[ -n $release_dir ]]; then
        printf '%s\n' '--agent-ui y --release-dir son incompatibles' >&2
        exit 2
    fi
    # No sustituir el artefacto ligero que usa el empaquetado sin agente.
    cargo build --locked --release -p flux-app-light --features agent-ui \
        --target-dir target/macos-agent
    release_dir=target/macos-agent/release
fi
mkdir -p -- "$app_dir"
bash scripts/package-macos.sh "${release_dir:-target/release}" "$app"

# La configuración del usuario nunca se sustituye.
if [[ ! -f $config ]]; then
    mkdir -p -- "$config_dir"
    cp -- config/default.toml "$config"
    chmod 600 "$config"
    printf 'config: %s (nueva)\n' "$config"
else
    printf 'config: %s (conservada)\n' "$config"
fi

printf '\nInstalado. Abre "Flux Terminal" desde ~/Applications o con:\n  open -a "Flux Terminal"\n'
