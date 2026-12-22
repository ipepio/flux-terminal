# Flux Terminal

Terminal nativo para Linux con pestañas, paneles divididos, búsqueda en el
historial, temas y explorador de archivos de solo lectura. El paquete Linux de
**v0.0.1** contiene `flux-app-light` sin el agente opcional. No requiere Rust,
una cuenta ni un servicio en la nube para usarlo.

## Instalar v0.0.1 en Linux x86_64

Descarga `flux-terminal-0.0.1-linux-x86_64.tar.gz` y `SHA256SUMS` de la
[publicación en GitHub](https://github.com/ipepio/flux-terminal/releases/tag/v0.0.1).
Necesitas **glibc 2.39 o posterior** (por ejemplo, Ubuntu 24.04), un entorno
Wayland o X11 con sus bibliotecas de escritorio, una fuente monoespaciada y Bash.
El explorador de archivos requiere `openat2` (Linux 5.6 o posterior).

En un directorio nuevo con ambos archivos, verifica la descarga e instala
para tu usuario, sin `sudo`:

```sh
sha256sum -c SHA256SUMS &&
  tar -xzf flux-terminal-0.0.1-linux-x86_64.tar.gz &&
  cd flux-linux &&
  bash scripts/install-linux.sh --release-dir ./bin
```

Abre **Flux Terminal** desde el menú si `~/.local/bin` está en el `PATH` de
la sesión, o ejecuta `~/.local/bin/flux-app-light`. Para probarlo sin instalar,
ejecuta `./bin/flux-app-light` desde `flux-linux/`. Si ya tienes Flux instalado,
añade `--force` al comando del instalador para actualizarlo sin sustituir tu
`config.toml`.

## macOS

Flux Terminal también corre en macOS (Apple Silicon e Intel) con el mismo
núcleo y la UI ligera. Requiere macOS 11+ y el toolchain fijado del repo.

```sh
cargo build --locked --release -p flux-app-light
bash scripts/install-macos.sh        # Flux Terminal.app en ~/Applications
```

Los atajos de UI usan **Cmd** en macOS (`Cmd+T`, `Cmd+W`, `Cmd+C/V`, `Cmd+,`,
`Cmd+=/-/0`, `Cmd+Q`) mientras `Ctrl+<letra>` sigue siendo entrada de la PTY.
La configuración vive en `~/Library/Application Support/flux/config.toml` y el
cajón de archivos usa `kqueue` en lugar de inotify. `flux-app` (GPUI) sigue
siendo exclusivo de Linux y queda fuera del gate de macOS.

Detalles, tabla de equivalencias de atajos y estado de la integración:
[docs/macos.md](docs/macos.md). Gate local: `bash scripts/check-macos.sh`.

## Compilar desde el código fuente

El núcleo usa `alacritty_terminal` =0.26.0. Se conserva GPUI (`gpui` +
`gpui_platform` =0.3.0) como referencia del workspace. La descarga anterior
corresponde a la variante ligera; GPUI y la CLI del agente se compilan aparte.

### Estructura

- `crates/flux-terminal`: núcleo PTY sin UI (una sola PTY vía Alacritty).
- `crates/flux-app`: ventana nativa GPUI (Wayland/X11) sobre el núcleo
  (baseline).
- `crates/flux-app-light`: candidato de UI ligero (winit + softbuffer +
  cosmic-text) sobre el mismo núcleo; opt-in, no promocionado.
- `crates/flux-workspace`: pestañas, árbol de splits y layouts JSON versionados.
- `crates/flux-files`: listado y preview de solo lectura bajo una raíz confinada
  (`openat2` en Linux, `openat+O_NOFOLLOW` en macOS).
- `crates/flux-agent`: cliente de texto SSE opt-in, separado de las PTYs.

### Uso desde el repositorio

```sh
cargo run --locked -p flux-app           # ventana GPUI (baseline)
cargo run --locked -p flux-app-light     # candidato ligero (opt-in)
# Opcionales: configuración TOML y guardar/restaurar layout. Usar rutas de confianza.
cargo run --locked -p flux-app-light -- --config ./config/default.toml --layout ./flux-layout.json
```

### Instalar desde el repositorio

Tras `cargo fetch --locked`, compila e instala sin `sudo` ni red:

```sh
cargo build --offline --locked --release -p flux-app-light
bash scripts/install-linux.sh
```

Instala `flux-app-light` en `~/.local/bin`, una entrada de menú **Flux Terminal**
(`~/.local/share/applications/com.flux.Flux.desktop`, `StartupWMClass=com.flux.Flux`) con sus iconos:
PNG `~/.local/share/icons/hicolor/512x512/apps/com.flux.Terminal.png`, SVG a color
`~/.local/share/icons/hicolor/scalable/apps/com.flux.Terminal.svg` y SVG simbólico
`~/.local/share/icons/hicolor/scalable/apps/com.flux.Terminal-symbolic.svg`
(`currentColor`, para paneles que recolorean según el tema). Incluye la plantilla
inicial de configuración en `~/.config/flux/config.toml` solo si aún no existe.
`--force` actualiza el binario y el lanzador conservando la configuración del
usuario; `--release-dir DIR` permite instalar desde otro directorio de binarios.
Para empaquetar este binario sin `agent-ui`, usa `bash scripts/package-linux.sh --light target/release flux-terminal-0.0.1-linux-x86_64.tar.gz`. El empaquetador utiliza el binario ya compilado. Sin `--light` genera el paquete de desarrollo del workspace, que requiere los tres ejecutables.

## Uso y personalización

En `flux-app-light` la primera fila (42 px lógicos) contiene pestañas
incrustadas y contiguas a toda altura (`+`, `×`, doble clic para renombrar) y,
a la derecha, la lupa de la paleta y el engranaje de Ajustes en botones
redondeados. La paleta usa filas amplias, tarjeta redondeada y selección con
esquinas suaves.
`show_topbar` en `[ui]` controla estos dos iconos sin añadir otra fila. Cada panel
conserva sus botones de división y cierre. El explorador se abre abajo a la derecha.

**Modo compacto:** la ruta y la rama Git, cuando está disponible, se integran en
la barra inferior. Para recuperar la fila separada, desactiva **Ajustes → Interface
→ Compact layout** o usa `compact = false` en `[ui]`. Si ocultas la barra de
estado, la ruta vuelve a su propia fila salvo que desactives `show_crumbbar`. La interfaz usa iconos vectoriales nativos (`icons.rs`) y temas personalizables
(`theme.rs`). `Ctrl+Shift+T/W` crea/cierra pestañas, `Ctrl+PageUp/PageDown` alterna
entre ellas, `Ctrl+Shift+N` renombra la pestaña activa, `Ctrl+Shift+ArrowLeft/Right`
la reordena, `Ctrl+Shift+E/O` divide a la derecha/abajo (los separadores se
pueden arrastrar con ratón), `Ctrl+Shift+PageUp/PageDown` alterna el foco entre
paneles, `Ctrl+Shift+Z` hace zoom temporal del panel enfocado y `Ctrl+Shift+Q`
cierra el panel enfocado. `Ctrl+Shift+C/V` copia/pega, `Ctrl+Shift+S` busca en
el scrollback, `Ctrl+Shift+P` abre la paleta de comandos y archivos del
workspace y `Ctrl+Shift+B` abre el visor de bloques OSC. `Ctrl+=/-/0` ajusta el
zoom de fuente y `Ctrl+Shift+,` recarga la configuración. El layout es opcional:
al restaurar arranca shells nuevas, sin reproducir comandos ni recuperar procesos
vivos.

Al dividir, la nueva shell arranca en el directorio físico actual de la shell
local del panel enfocado, incluso después de `cd` y sin instalar hooks. Si Linux
no permite consultarlo o el directorio ya no existe, se intenta la ruta de
arranque del panel. No se replica el directorio remoto de SSH ni el de una
aplicación que cambie de directorio internamente.

La configuración TOML (`--config PATH` o `$XDG_CONFIG_HOME/flux/config.toml`)
es estricta, no sigue symlinks y rechaza claves de secretos en texto claro.
Incluye `[terminal]` (familia/tamaño/line-height/padding/estilo de cursor,
scrollback y shell), `[theme]` (`flux-dark`, `tokyo-night`, `catppuccin-mocha`,
`gruvbox-dark`, `flux-light` y overrides `#RRGGBB` de tokens/ANSI), `[ui]`
(mostrar/ocultar bandas, gap y drawer) y `[keybindings]` (atajos configurables,
los gestos fijos de clipboard/aprobación/zoom mantienen prioridad).

- **Ajustes (`Ctrl+,`, engranaje junto a las pestañas o «Open settings» en la paleta):**
  modal con pestañas Theme, Terminal, Interface, Agent y Shortcuts. Permite
  cambiar el preset de tema, familia/tamaño/interlineado/padding/cursor/scrollback/
  shell, toggles de bandas y gap, endpoint y modelo del LLM (sin tokens en la
  interfaz gráfica; las variables `FLUX_AGENT_ENDPOINT/MODEL` tienen
  precedencia en runtime) y capturar atajos con Ctrl/Alt (rechaza duplicados y
  gestos fijos; `Supr` restaura el valor por defecto). Los cambios se **aplican en
  vivo** al editarlos (tema, fuente/line-height/padding, bandas, endpoint/modelo y
  atajos); `Ctrl+S`/Save valida, guarda de forma atómica (0600, sin seguir symlinks)
  en `--config` o la ruta XDG y los persiste; `Esc`/Cancel descartan y **restauran**
  la configuración anterior. La escritura normaliza el TOML: conserva los overrides
  de tema pero no los comentarios. Los cambios de `shell` aplican a las shells
  nuevas.
- **Scroll y ratón:** rueda sobre el terminal (eventos de líneas o píxeles), barra
  vertical visible y arrastrable en el borde derecho de cada panel con histórico,
  `Shift+rueda` para desplazar el histórico local aun con mouse reporting activo,
  `Shift+PageUp/PageDown`, `Shift+Home/End` y `Ctrl+Shift+Arriba/Abajo` en pantalla
  normal. En pantalla alternativa o con mouse tracking las teclas siguen yendo a la
  PTY.
- **Mover el cursor:** en el panel enfocado, haz clic izquierdo sin arrastrar
  en la línea que estás editando. Flux envía flechas izquierda/derecha al soltar,
  incluso entre filas unidas por ajuste automático. Funciona en pantalla normal
  con cursor visible y *bracketed paste* activo (p. ej., Bash con Readline).
  No salta a líneas del historial. Si una aplicación captura el ratón, como Pi
  a pantalla completa, esa aplicación decide qué hace el clic.
- **Selección persistente y agente:** al soltar el arrastre (o `Shift+arrastrar`
  si la app captura el ratón), el texto seleccionado se congela y el resaltado
  permanece aunque la TUI repinte o cambie la pantalla; solo se limpia con una
  acción explícita (nuevo arrastre, scroll, resize, cambio de pestaña/panel).
  `Ctrl+Shift+C` copia siempre ese texto congelado, tantas veces como haga falta. Si
  se abre el compositor de agente (`Ctrl+Shift+A`) con una selección activa, su
  texto queda disponible como adjunto consentido: `Ctrl+I` o el botón
  `+sel`/`sel ON` lo incluye en el preview literal que se envía al aprobar.
- **Mouse reporting y portapapeles TUI (Pi, Vim, tmux, htop…):** si la aplicación
  activa `?1000h/?1002h/?1003h`, los clics, arrastres, rueda y (en modo 1003) el
  hover se reenvían a la PTY en SGR `?1006h` (o fallback clásico X10), con
  modificadores y coordenadas de celda 1-based; `?1007h` traduce la rueda en
  pantalla alternativa a flechas. `Shift+clic derecho` reenvía el botón a
  la app que capture el ratón. En Pi a pantalla completa, **arrastra sin Shift**
  para seleccionar con Pi: al soltar, Pi copia por defecto (`fullscreenCopyOnSelect`).
  Para seleccionar con Flux en su lugar, usa `Shift+arrastrar` y `Ctrl+Shift+C`.
- **Pegar texto o imágenes:** `Ctrl+Shift+V` o clic derecho en el panel enfocado.
  Si el portapapeles ofrece una imagen PNG, JPEG, WebP o GIF, Flux envía `Ctrl+V`
  (`0x16`) a la aplicación en vez de pegar texto. `Ctrl+V` directo sigue funcionando
  sin consultar formatos. La aplicación debe admitir ese atajo y tener acceso al
  portapapeles local (en Pi, comprueba `wl-paste` en Wayland o `xclip` en X11).
  Copiar la ruta de un archivo no equivale a copiar la imagen. Flux no escribe
  archivos temporales ni envía píxeles por la PTY o a través de SSH.
- **Consultas de terminal (colores/DA):** la VT responde de forma acotada a OSC
  10/11/4 (colores foreground/background/paleta), DA1/DA2 y DSR/modos mediante una
  escritura no bloqueante única de ≤512 bytes por respuesta (sin cola; si la PTY no
  acepta la escritura se descarta). Pi recibe la paleta real de Flux y su tema de
  sistema distingue correctamente mensajes del usuario y del agente. OSC 52 sigue
  deshabilitado.

- **Archivos:** `Ctrl+Shift+F` abre/enfoca/cierra el cajón (su borde izquierdo
  se puede arrastrar con ratón). El árbol multinivel es perezoso y confinado
  (expandir/colapsar con flecha derecha/izquierda o clic), `Enter` abre preview o
  entra en carpeta, `/` filtra en memoria, Backspace sube, Escape devuelve el foco
  al terminal y `Ctrl+Shift+R` refresca; la cabecera del cajón y el preview tienen
  botones clicables (refrescar, cerrar, copiar contenido). No ejecuta contenido
  ni lanza Git. El indicador lee solo `.git/HEAD`, y el watcher observa cambios
  de nombres del directorio visible.
- **Shell (opt-in):** lanzar con `FLUX_SHELL_INTEGRATION=1` y cargar manualmente
  `contrib/flux.bash`, `contrib/flux.zsh` o `contrib/flux.fish` tras configurar
  el prompt. `Ctrl+Shift+B` abre el visor modal de bloques OSC en memoria.
  OSC 7/133 aporta avisos no confiables por PTY; no autoriza acciones ni cambia
  la raíz del cajón. El hook de Bash no debe usarse con prompts que dependen de
  que `$?` sobreviva a `PROMPT_COMMAND`. Sin hook la terminal sigue en modo raw.
- **Agente (CLI y compositor opt-in):**
  - CLI: `cargo run --locked -p flux-agent -- ENDPOINT MODELO < borrador.txt`.
    `ENDPOINT` termina en `/chat/completions`. Acepta HTTPS (credencial opcional
    `FLUX_AGENT_TOKEN`) o HTTP sin credenciales en IP de loopback. Muestra
    destino, modelo y texto exactos y pide confirmación en una TTY antes del envío.
  - Compositor gráfico opt-in: `FLUX_AGENT_ENDPOINT=... FLUX_AGENT_MODEL=... cargo run --locked -p flux-app-light --features agent-ui`.
    En macOS se instala con `bash scripts/install-macos.sh --force --agent-ui`.
    En la UI se admite `/v1` como base además de la URL completa de Chat Completions.
    `Ctrl+Shift+A` (`Cmd+Shift+A` en macOS) abre el compositor modal (insignia `AGENT`,
    borrador y preview literal medido; botones clicables `Preview`, `Approve &
    Send`, `Back`, `Cancel`, `Copy` y `New/Close` equivalentes a los atajos).
    `Ctrl+I` alterna el adjunto consentido de la selección activa, desactivado por
    defecto; `Ctrl+Enter` arma el preview y un segundo `Ctrl+Enter` aprueba solo si
    cabe completo en el viewport; `Esc` vuelve/cancela/cierra. La UI nunca lee
    tokens, el modo raw no intercepta `agent >`, y `flux-agent` no accede a PTYs
    ni ejecuta comandos/escrituras.

## Comprobaciones

```sh
cargo fmt --all -- --check
cargo check --offline --locked --workspace --all-targets
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo test --offline --locked --workspace
cargo build --offline --locked -p flux-app
cargo build --offline --locked -p flux-app-light
```

## Estado

P0 validado; P1–P5 tienen su alcance integrado completo (V1+V2, S1–S5, P5.2, acabado visual U1–U5 fiel a `design/terminal-concept.html` y modal de Ajustes + scrollback reforzado). Rework de mantenibilidad R-1 a R7 integrado: **276 pruebas** del workspace y **229** de `flux-app-light` con `--features agent-ui` (300 distintas), 38 escenarios GUI aislados en Arch y gate offline en Ubuntu 24.04.5 LTS aislado; no sustituye CI remota en GitHub, AT-SPI ni escritorio Ubuntu/Xorg físico. Ver [roadmap](docs/roadmap.md) y [validación Linux reproducible](docs/development/p6-validation.md). Decisiones: [`docs/adr/0001-linux-terminal-stack.md`](docs/adr/0001-linux-terminal-stack.md).
Orquestación: `docs/development/orchestration.md`. Para retomar el trabajo en
una sesión nueva: [`HANDOFF.md`](HANDOFF.md).

## Licencia

El código propio de Flux Terminal se publica bajo la [licencia MIT](LICENSE).
Los componentes de terceros conservan sus licencias. El paquete `--light`
incluye `cargo-license-inventory.tsv`, los avisos en `licenses/` y la
[procedencia de los parches locales](vendor/README.md). La licencia de
[HarfRust 0.5.2](https://github.com/harfbuzz/harfrust/blob/efdae3142ab76a2f1524d72cff9e3dfdc5afd7ca/LICENSE)
se conserva en `packaging/licenses/` porque el crate publicado no la incluye.
El inventario no sustituye una auditoría legal.