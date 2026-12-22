# Flux Terminal en macOS

Flux Terminal corre en macOS (Apple Silicon e Intel) con el mismo núcleo
`flux-terminal` (PTY + `alacritty_terminal`) y la UI ligera `flux-app-light`
(`winit` + `softbuffer` + `cosmic-text`). `flux-app` (GPUI) es el baseline de
Linux y **no** compila en macOS.

## Compilar

```sh
cargo build --locked --release -p flux-app-light
./target/release/flux-app-light            # prueba directa
```

Requisitos: macOS 11 o posterior y el toolchain fijado en `rust-toolchain.toml`
(Rust 1.100.1). No hace falta Xcode completo: bastan las Command Line Tools.

Gate completo de macOS (fmt, clippy, tests y build release del subconjunto que
aplica):

```sh
bash scripts/check-macos.sh          # FLUX_OFFLINE=1 para modo sin red
```

## Instalar como aplicación

```sh
bash scripts/install-macos.sh        # --force para actualizar, --app-dir DIR
```

Deja **Flux Terminal.app** en `~/Applications` (sin `sudo`), con icono propio
generado desde `packaging/com.flux.Terminal.svg`
(`scripts/make-macos-icon.py`), `Info.plist` con `CFBundleIdentifier`
`com.flux.Flux` y firma ad-hoc. La plantilla de configuración se instala solo si
no existe en `~/Library/Application Support/flux/config.toml`.

Empaquetar sin instalar:

```sh
bash scripts/package-macos.sh target/release "/tmp/Flux Terminal.app"
```

`open -a "Flux Terminal"` (o doble clic en `~/Applications`) abre la app.
La firma es ad-hoc: sirve para uso local, no para distribuir sin Developer ID
y notarización.

## Agente opcional

La instalación ligera no incluye el compositor. Para compilarlo e instalarlo
sin reemplazar el binario ligero de `target/release`:

```sh
bash scripts/install-macos.sh --force --agent-ui
```

Reabre Flux, configura **Ajustes → Agent** con el modelo y la URL de un
servidor compatible con Chat Completions y SSE. Se admite la URL completa o
la base `/v1`. Abre **Ask agent** desde la paleta (`Cmd+Shift+P`) o con el
atajo configurado (`Cmd+Shift+A` por defecto). `Ctrl+Enter` prepara la vista
previa; verifica destino, modelo y texto antes de volver a pulsarlo para enviar.
`Esc` cancela. Solo la CLI admite `FLUX_AGENT_TOKEN`, no el compositor.

## Diferencias respecto a Linux

| Aspecto | Linux | macOS |
| --- | --- | --- |
| Modificador de UI | `Ctrl` | `Cmd` (⌘) |
| Entrada a la PTY | `Ctrl+<letra>` | `Ctrl+<letra>` (igual) |
| Copiar / pegar | `Ctrl+Shift+C` / `Ctrl+Shift+V` | `Cmd+C` / `Cmd+V` (Shift opcional) |
| Pestañas | `Ctrl+Shift+T` / `Ctrl+Shift+W` | `Cmd+T` / `Cmd+W` |
| Ajustes | `Ctrl+,` | `Cmd+,` |
| Zoom de fuente | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | `Cmd+=` / `Cmd+-` / `Cmd+0` |
| Salir | cierre de ventana | `Cmd+Q` |
| Option (⌥) | — | Meta: envía `ESC` + tecla base |
| Shell | `$SHELL` o `/bin/sh` | `$SHELL` o `/bin/sh`, siempre **login** (`-l`) |
| Configuración | `$XDG_CONFIG_HOME/flux/config.toml` o `~/.config/flux/config.toml` | `~/Library/Application Support/flux/config.toml` (`XDG_CONFIG_HOME` manda si está definido) |
| Cajón de archivos | `openat2` + `/proc/self/fd` + inotify | `openat` + `O_NOFOLLOW` + `kqueue` (`EVFILT_VNODE`) |
| Barra de título | CSD del gestor de ventanas | Integrada: contenido bajo la barra (`fullsize content view`) y botones flotando sobre la tabbar |

Los atajos configurables (`[keybindings]`) usan el modificador principal de la
plataforma: `Cmd+Shift+T` se muestra y se captura como `Cmd+...` en macOS; en el
TOML se aceptan `Ctrl+...`, `Cmd+...` y `Command+...` como equivalentes.
`Alt+...` sigue siendo Alt en ambas plataformas.

Al lanzar la app desde Finder el proceso arranca con cwd `/`; en ese caso la
primera pestaña abre en `$HOME`.

La barra de título del sistema no se pinta: la ventana usa `fullsize content
view` + titlebar transparente + título oculto, así que los botones de ventana
flotan sobre la propia tabbar oscura (sin barra blanca ni `flux · 1/1`). El
layout reserva 78 px lógicos a la izquierda para ellos. Haz doble clic en el
espacio libre de la barra para maximizar o restaurar la ventana, sin entrar
en pantalla completa. También puedes arrastrar desde ahí y soltar el puntero
en el borde superior de la pantalla para maximizar. El doble clic sobre una
pestaña sigue sirviendo para renombrarla. Si ocultas las pestañas
(`show_tabbar = false`), la franja superior conserva estos gestos de ventana.

## Entrada y paneles (main `23f5bee`)

- `Cmd+E` o `Cmd+O` divide en el directorio físico de la shell local, incluso
  tras `cd`. Si no se puede verificar, se usa el directorio de arranque.
- `Cmd+V` o clic derecho consulta los tipos ofrecidos por AppKit. Si hay una
  imagen (PNG, JPEG, WebP, GIF o TIFF), envía `Ctrl+V` a la TUI. Es la TUI la
  que debe saber leer la imagen. Flux no crea archivos temporales.
- Un clic sin arrastre mueve el cursor en la línea activa cuando el editor usa
  *bracketed paste* y el cursor está visible. Se respeta la captura del ratón.

Detalles: [ADR 0003](adr/0003-input-macos.md).

## Qué cambia en el código

- `crates/flux-files`: `src/linux.rs` (openat2, `/proc/self/fd`, inotify) y
  `src/macos.rs` + `src/watch_macos.rs` (`openat` componente a componente con
  `O_NOFOLLOW` y verificación de `st_dev`, `fdopendir`/`readdir`, kqueue).
  La API pública (`Root`, `Scan`, `Preview`, `git_head`, `Watcher`,
  `wait_ready`) es idéntica en ambas plataformas.
- `crates/flux-app-light`: `config.rs` abre la configuración con
  `O_NOFOLLOW | O_NONBLOCK` de Darwin; `app/lifecycle.rs` crea la ventana sin
  `WindowAttributesExtWayland`; `input.rs`/`config.rs` usan `Cmd` como
  modificador de UI y traducen Option a Meta.
- `crates/flux-terminal`: la shell arranca con `-l` en macOS para que el `.app`
  herede el `PATH` de `~/.zprofile`.
- `contrib/flux.bash`: el hook se añade con `;` cuando `PROMPT_COMMAND` es
  escalar (bash < 5.1, incluido el 3.2 de macOS).

## Peso y consumo sin agente (medido en macOS 27.2.1, arm64)

| Métrica | Flux Terminal | Terminal.app |
| --- | --- | --- |
| Bundle `.app` | 5,0 MB | — |
| Binario suelto | 5,2 MB | — |
| Footprint físico en reposo | 25,7 MB | 39,6 MB |
| Footprint pico al arrancar | 33,3 MB | — |
| Arranque hasta detectar el proceso | 0,12 s | — |
| CPU en reposo | 0 % | — |
| Hilos | 16 | 21 |

El *footprint* (`vmmap -summary`) es la métrica comparable: el RSS de `ps`
(≈ 90 MB) cuenta páginas de frameworks compartidas que no son memoria propia
del proceso.

## Estado de la integración

- Probado en Apple Silicon: arranque del bundle con zsh, pruebas de PTY real,
  render, atajos, kqueue y formatos de imagen en un portapapeles privado.
- Pendiente de prueba interactiva: atajos de macOS, IME, clic sobre el editor
  y pegado de imágenes en una TUI real. No se ha comprobado en Intel.
- `flux-app` (GPUI) sigue en el workspace pero se excluye del gate macOS.
