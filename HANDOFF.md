# Flux / archo-term — relevo para la próxima sesión

**Ventana macOS:** el fondo de la barra integrada permite alternar zoom con doble clic y maximizar al soltar arriba. `app/macos_titlebar.rs` usa el intervalo de AppKit y comprueba el final del arrastre aun sin `mouseUp`. Gate macOS: 282 pruebas por defecto y 243 de UI con agente; Clippy cruzado del frontend Linux. Pendiente la comprobación manual de ambos gestos.

**Agente en macOS:** `bash scripts/install-macos.sh --force --agent-ui` compila en `target/macos-agent` y conserva el artefacto ligero. El compositor admite bases `/v1` y muestra la URL final en la vista previa. Gate macOS: 278 pruebas por defecto y 239 de UI con agente, sin probar proveedores externos. La UI no usa credenciales de la CLI.

**`feature/macos` sobre `main` (`23f5bee`).** [Adaptación macOS](docs/adr/0003-input-macos.md): cwd por `proc_pidinfo` y `fchdir`, formatos de imagen por AppKit, clic compartido. `FLUX_OFFLINE=1 bash scripts/check-macos.sh` pasó en arm64: 278 pruebas por defecto y 237 de la UI con `agent-ui` (conjuntos solapados). Se probó el split con PTYs y la detección en un portapapeles privado, no la interacción con una TUI real.

**Entrada y paneles, posterior a 0.0.1.** Integración de `feat/panel-cwd-image-paste-cursor` en `main`, sin reinstalar ni publicar. Ver [ADR 0002](docs/adr/0002-input-linux.md). `TabStore::split_focused` usa el directorio de la shell local capturado por `flux-terminal`; `clipboard/formats.rs` detecta imágenes para Ctrl+Shift+V y clic derecho sin leer píxeles. En pantalla normal, con bracketed paste y cursor visible, clic sin arrastre al soltar mueve el cursor sobre la línea lógica. Se respeta el seguimiento de ratón de la aplicación.

Arch: `cargo fetch --locked --offline --target x86_64-unknown-linux-gnu` y `FLUX_OFFLINE=1 bash scripts/check.sh` pasaron (285 + 238 con `agent-ui`, un benchmark ignorado por variante). En Wayland y XWayland anidados pasaron `SPLITS` tras `cd`, `CURSOR` con inserción en Readline y `PASTE` con tres gestos de imagen. `PI_SELECTION` comprueba la selección de Pi, no el pegado. No se verificaron Pi/Claude Code completos, Xorg físico ni Ubuntu en este corte.

**Corte de distribución: [v0.0.1 para Linux x86_64](https://github.com/ipepio/flux-terminal/releases/tag/v0.0.1).** El repositorio es ahora `ipepio/flux-terminal`, rama `main`. Las indicaciones antiguas «sin commits ni remoto» son históricas. Verificar siempre el estado local y remoto; no incluir archivos ajenos. Los seis crates tienen versión 0.0.1. El código propio lleva [licencia MIT](LICENSE).

El archivo instalable se genera con `scripts/package-linux.sh --light` a partir del Release de `flux-app-light` sin `agent-ui`, no del compilado de pruebas del agente. Incluye instalador de usuario, lanzador, iconos, configuración, hooks y avisos. Requiere glibc ≥ 2.39. [Comprobaciones y límites](docs/development/p6-validation.md#v001--linux-x86_64). No se modificó la instalación del escritorio para preparar el paquete. El siguiente objetivo es estudiar el port a macOS en un Mac real; este corte no lo implementa ni anuncia soporte.

**Último corte funcional:** modal de Ajustes con proporción más vertical: ancho máximo 620, cabecera/pestañas/filas/pie más altos y texto centrado; a 900×600 (row_h 16) mide 620×404 (ratio ≈1,54) y caben las 14 filas de Atajos. Pruebas del crate 210 y 234 con `agent-ui`; `SETTINGS` pasó en Wayland y XWayland sobre el binario instalado (`5cfbaac0...`), conservando `~/.config/flux/config.toml`. Nota: `drawer::tests::worker::watcher_avisca_creacion_y_rename` falló de forma intermitente en dos ejecuciones completas y pasó al repetir y en las siguientes; es una prueba de inotify no relacionada con este cambio. Evidencia: `settings-height-gui-*.log` y `settings-height-build.log`.

**Corte funcional anterior:** cierre de pestaña inactiva con la × ahora repinta siempre y conserva la pestaña activa; guard de 450 ms / 4 px evita que el doble clic accidental cierre la pestaña vecina desplazada. Barra superior a 42 px con pestañas incrustadas y contiguas a toda altura (estilo anterior, sin huecos) y botones de herramientas redondeados; paleta con filas más altas, tarjeta radio 14 y selección redondeada. `scripts/check.sh` offline 278 pruebas workspace y 231 con `agent-ui`; 21 escenarios GUI por defecto sobre el binario instalado (10×2 incluyendo TABCLOSE, CLIP, SETTINGS, SCROLL, MOUSE, SPLITS, PI_SELECTION, ROUTING, TABS, LAYOUT + Xvfb) pasaron. Evidencia: `embedded-*.log` en el directorio de revisión.

**Instalación local de la app:** `scripts/install-linux.sh --force` reinstaló `flux-app-light` en `~/.local/bin` (SHA-256 `5cfbaac0...`), el lanzador **Flux Terminal** en `~/.local/share/applications/com.flux.Flux.desktop` (migró/eliminó `com.flux.Terminal.desktop` y `com.flux.Terminal.Light.desktop` reconocibles como anteriores) y los iconos del usuario: PNG 512×512 en `~/.local/share/icons/hicolor/512x512/apps/com.flux.Terminal.png` (`4010b38c...`), SVG a color en `~/.local/share/icons/hicolor/scalable/apps/com.flux.Terminal.svg` (`fc51fa9c...`) y SVG simbólico en `~/.local/share/icons/hicolor/scalable/apps/com.flux.Terminal-symbolic.svg` (`7181c6b6...`, `currentColor` para paneles que recolorean por tema); `Icon=com.flux.Terminal`. La ventana fija `app_id`/`WM_CLASS` `com.flux.Flux` (verificado `xdg_toplevel.set_app_id("com.flux.Flux")` con `WAYLAND_DEBUG=client`) y el desktop usa `StartupWMClass=com.flux.Flux`; se evita `com.flux.Terminal` porque `archo-shell` agrupa bajo el pin `foot` cualquier `app_id` que contenga «terminal». Se reinició `archo-shell.service` (PID 1161671 → 1164332) para recargar el catálogo de aplicaciones. Conservó `~/.config/flux/config.toml` (0600). El instalador prueba colisiones/rollback de los tres iconos y el paquete reproducible los incluye.

**Corte actual: [R-1 a R7](docs/development/rework.md) completadas.** Leer primero [AGENTS.md](AGENTS.md) y el [mapa de responsabilidades](docs/architecture.md). Para el rework solo `worker` implementó código y pruebas en staging; las referencias a Pi/tmux son históricas. La revisión, validación e integración son del revisor principal, sin jueces.

- Base `88eb70f`, guías `6b793f4`, último código Rust `6556d96`, fixtures `3bdda66` (staging). En R7 el proyecto principal aún no tenía commits ni remoto. El árbol de revisión y las evidencias siguen en `~/.local/state/flux-orchestration/archo-term/review-run.DKoLm0/`: `workspace/`, `rework-base-88eb70f.bundle`, `rework-base-release`, `r7-*`. No limpiar ni importar archivos ajenos.
- `main.rs` solo arranca. Para entrada empezar por `app/events/owner.rs`; para estado, `app/state.rs`; para pintar, `app/frames/`, `painter.rs` y `renderer/`. `drawer/`, `settings/` y `composer/` separan modelo y vista. Sin nuevos permisos de red, dependencias o cambios de formato. El clic derecho local solo pega en una celda de la sesión enfocada y el modal del agente bloquea el ratón subyacente.
- [Evidencia R7](docs/development/p6-validation.md#r7--validación-del-rework): gate 276 + 229 con 205 comunes, 38 escenarios Wayland/XWayland, Xvfb y SSE local en Arch y en Ubuntu aislado; tarballs reproducidos. Comparación alternada con el binario previo: CPU similar, RSS/PSS algo mayores y menor mediana de caudal. Investigar con más muestras antes de atribuir una regresión. No se ha implementado render incremental. Los pendientes de escritorio y publicación de P6 siguen vigentes.

**Corte funcional anterior: acabado visual U1–U5 fiel a `design/terminal-concept.html`, modal de Ajustes con persistencia TOML y scrollback reforzado (rueda, teclado, barra arrastrable), además de V1+V2, S1–S5 y P5.2; revisado, integrado y revalidado en Arch y Ubuntu 24.04.5 LTS aislado.**

- Estado vigente: [roadmap](docs/roadmap.md) y [validación P6](docs/development/p6-validation.md). La UI ligera sigue opt-in (GPUI se conserva como baseline).
- Personalización y apariencia (U1–U4): presets de tema (`flux-dark`, `tokyo-night`, `catppuccin-mocha`, `gruvbox-dark`, `flux-light`) y overrides hex en `config.toml`, `[terminal]` ampliado (font_family, line-height, padding, cursor_style, scrollback_lines, shell), `[ui]` (toggles de bandas, gap, drawer) y `[keybindings]`, zoom de fuente `Ctrl+=/-/0` y recarga en caliente `Ctrl+Shift+,`; interfaz compacta sin fila de marca, pestañas con `+`/`×`/doble clic, lupa de paleta y Ajustes a la derecha (`show_topbar` controla estos dos iconos), crumbbar ruta+Git+paneles, divisiones solo en las cabeceras de panel, drawer en la esquina inferior derecha de la barra de estado y toast, iconos vectoriales geométricos nativos (`icons.rs`); drawer con árbol multinivel perezoso y confinado, cabecera con botones, preview con copiar/ruta/pie; paleta unificada de comandos+archivos con backdrop, iconos, hover, clic y rueda.
- Ajustes y scrollback: modal (`Ctrl+,`, engranaje junto a las pestañas, «Open settings» en paleta) con secciones Theme/Terminal/Interface/Agent/Shortcuts, captura validada de atajos (rechaza duplicados y gestos fijos; Supr restaura default), edición de endpoint/modelo sin tokens, guardado atómico 0600 en `--config`/XDG vía `config::save`/`to_toml` (conserva overrides de tema, normaliza y pierde comentarios) y aplicación en caliente; barra de scroll vertical visible/arrastrable por panel (`scrollbar.rs`, `scroll_info`), rueda de líneas/píxeles, `Shift+rueda` con mouse reporting, `Shift+PageUp/PageDown/Home/End` y `Ctrl+Shift+Arriba/Abajo` en pantalla normal. Smoke `SETTINGS` y `SCROLL` en ambos backends anidados; tests unitarios de `settings`, `scrollbar`, serialización/guardado y configuración. Mouse reporting TUI integrado: SGR `?1006h`/fallback X10 para clics/arrastre/rueda/hover según modos `?1000h/?1002h/?1003h`, `?1007h` rueda→flechas, y `Shift+arrastrar` para selección local mientras la app captura el ratón (smoke `MOUSE` con fixture TUI en ambos backends). Ahora Settings aplica el borrador en vivo y `Esc`/Cancel restaura la config previa; la selección local persiste aunque el texto cambie, se conserva al abrir el compositor de agente y `Ctrl+I` la adjunta al preview literal. Ahora la selección congela el texto al soltar y sobrevive a repintados de Pi; Ctrl+V y Ctrl+<letra> llegan a la PTY (Pi pega imágenes con wl-paste), clic derecho pega texto local, y la VT responde acotadamente a OSC 10/11/4 y DA/DSR para que Pi coloree usuario/agente distintos; `TABCLOSE` verifica que cerrar una pestaña no cierra las de su derecha.
- Agente y bloques (U5): compositor `agent-ui` como tarjeta `.agent-card` con fases `Draft`/`Preview`/`Streaming`/`Finished` y botones clicables (`Preview`, `Approve & Send`, `Back`, `Cancel`, `Copy`, `New`, `Close`) con los mismos guards de `preview_fit` que el teclado; visor de bloques OSC como modal de tarjetas con `Close` clicable y rueda. Se mantienen las garantías: binario por defecto sin dependencias de red, cero conexión antes de aprobar, adjunto consentido `Ctrl+I` apagado por defecto y cero acceso a PTY/herramientas.
- Tras `deb9fcb`: `[ui].compact = true` (Ajustes → Interface → Compact layout) integra la ruta en la barra inferior y recupera 28 px lógicos. Con un panel, la cabecera identifica la shell de arranque. Caché efímera de geometría ASCII por panel y repintado (máx. 376 claves). En Arch y Ubuntu aislado: `scripts/check.sh` offline 238+187 (incluyen 167 comunes) y Xvfb en Ubuntu. `bench_dense_grid` se ejecuta manualmente: 9,925 → 1,140 ms; [evidencia y límites](docs/development/p6-validation.md). Pasaron `SETTINGS`, `CLIP`, `MOUSE`, `SCROLL`, `PI_SELECTION`, `TABCLOSE`, `SPLITS`, `COMPOSER` en Wayland y XWayland anidados. `CLIP` Wayland falló una vez y `SCROLL` XWayland dos; ambos pasaron en dos repeticiones posteriores, sin causa confirmada. La prueba de scroll ahora reemplaza el portapapeles entre copias y compara las filas con el fondo observado. No se repitió empaquetado.
- Interfaz compacta posterior a `7664f57`: eliminada la cabecera de marca (38 px lógicos); sin splits duplicados. `scripts/check.sh` offline en Arch y Ubuntu aislado (237+186), Xvfb en Ubuntu. En Wayland y XWayland anidados pasaron `SETTINGS`, `TABCLOSE`, `MOUSE`, `SCROLL`, `PI_SELECTION`, `SPLITS`, `COMPOSER` y `CLIP`. Tras el ajuste final del botón inferior se repitió `CLIP` ampliado: verifica el ancho recuperado tras Esc y cerrar, nueva pestaña desde la lupa y ambos splits por clic en la cabecera de panel. Sin nuevo empaquetado.
- Corrección posterior a `c5f0a67`: al soltar el botón Flux informa la última celda válida, no la inicial. Pi 1.10.0 (`TuiAltScreen` aislado) mantiene la selección sin Shift y pasa el texto al callback de copia. En Arch: `scripts/check.sh` offline 237+186 y `PI_SELECTION`, `MOUSE`, `CLIP`, `PASTE` en Wayland y XWayland anidados. No se repitió Ubuntu ni el empaquetado para este cambio.
- Evidencia del corte anterior (`c5f0a67`): **237 pruebas del workspace** por defecto, **186 pruebas** de `flux-app-light --features agent-ui` (+20; 257 unitarias distintas), 61 pruebas del VTE vendorizado, **31 smokes GUI Release** en Arch (2×14 Wayland/XWayland incluyendo `SETTINGS`, `SCROLL`, `MOUSE`, `QUERY`, `PASTE` y `TABCLOSE` + Xvfb + 2 `COMPOSER`), benchmarks `n=3` (**20,34 MiB RSS / 12,50 MiB PSS** Wayland; **19,98 MiB RSS / 13,49 MiB PSS** XWayland, `0,0%` CPU idle), tarball Arch reproducible (`e3d35202...`), y gate offline completo en Ubuntu 24.04.5 LTS aislado (`GLIBC 2.39`, `scripts/check.sh` 237+186, `tests/agent_cli.py`, `xvfb-smoke.sh` y tarball reproducible `cea1ac5a...`), ambos con `config/default.toml` y `contrib/flux.{bash,zsh,fish}`. RustSec: 747 dependencias, 0 vulnerabilidades y 5 avisos de mantenimiento.
- Siguen fuera de certificación local: ejecución de la CI en GitHub (repo sin remoto), escritorio interactivo Ubuntu/GNOME, Xorg en hardware, AT-SPI en `flux-app-light`, `LICENSE` global / auditoría de redistribución, proveedor cloud real, y pruebas manuales de IME/DPI/mouse reporting; los clics concretos del compositor y `Close` de bloques están cubiertos por tests de geometría, no por smoke GUI.
- El repo real sigue sin commits ni remoto y todo aparece sin seguimiento. No hacer `git clean`, commits automáticos ni merges. Staging sincronizado (U1–U5 + docs) en `~/.local/state/flux-orchestration/archo-term/review-run.DKoLm0/workspace`.

### Cortes anteriores

- GPUI sigue principal. El candidato integrado se ejecuta con `cargo run --locked -p flux-app-light`; incluye teclado corregido, snapshots VT, ANSI por celdas, cursor, scroll por eventos y selección visual. Ver el [roadmap actualizado](docs/roadmap.md) y el [ADR 0001](docs/adr/0001-linux-terminal-stack.md).
- Validado en compositor aislado Wayland/XWayland en Arch: espacios y Unicode, `stty size`, Ctrl+C, salida/cierre sin procesos supervivientes, y Wayland a escala 2×. Ubuntu, Xorg independiente y compatibilidad interactiva completa no se han probado. El reenvío DSR/DA no se integró por falta de un límite de bytes pendientes de escritura en la PTY.
- Portapapeles de texto conectado y validado con ratón, Ctrl+Shift+C/V y Unicode en ambos backends anidados. Sigue sin sustituir GPUI.
- `flux-app-light` tiene tabs y splits con PTYs reales y `--layout PATH` opt-in para guardar/restaurar topología, foco y cwd. Pasaron 84 pruebas y smoke de 3 tabs/8 PTYs bajo carga, portapapeles y restart con cwd por hoja en Wayland/XWayland anidados. Aún faltan barra de tabs, separadores arrastrables, zoom y renombrado. P3.1 (lectura confinada) está encargado al Pi visible (`nan/qwen4-35b-a3b`) en `p3-workspace/`. Cola, staging aislado y resultados: `~/.local/state/flux-orchestration/archo-term/review-run.DKoLm0/` (`queue.md`, `workspace/` y `gui/`). No hacer `git clean`: el repo principal sigue sin commits y los archivos están sin seguimiento.

El resto del relevo documenta el corte anterior (01:38 CET). Para decidir qué hacer hoy, manda el roadmap actualizado.

## Qué quiere el usuario

Una terminal de escritorio ligera y muy personalizable. Compatibilidad y latencia al estilo Ghostty; tabs, splits, bloques, archivos e IA integrada al estilo Warp. Todo el código de aplicación en Rust nativo, sin WebView/Electron; Linux primero (Arch y Ubuntu, Wayland y X11). Tiene que funcionar bien sin IA, sin telemetría ni cloud obligatorio. No prometas macOS/Windows, compatibilidad o rendimiento que no se hayan probado.

- Diseño e interacción: [`design/terminal-concept.html`](design/terminal-concept.html), **referencia, nunca runtime**. Grafito `#111214`, lavanda `#a9a0f7`, bordes y controles compactos, monoespaciada, pestañas y paneles, drawer derecho y paleta. Llevar los elementos visuales junto a su funcionalidad, no montar un mock primero.
- Brief original: `~/Downloads/flux-codex-prompt.md`. Léelo si está disponible; el HTML original también se conserva en `~/Downloads/terminal-concept.html`.
- En el ciclo anterior (no aplicable a R0–R7) el usuario quería ver al worker en **su Pi de tmux**, no en una ejecución oculta. Mantener Pi y la sesión abiertos. El asistente principal acota tareas, revisa diffs, mide, prueba e integra; Qwen implementa. No pedir al usuario que vigile cada vuelta.
- `agent >` es un prefijo literal **solo dentro de un compositor explícito o en un prompt fiable**. No interceptar entrada raw de SSH, Vim o tmux. El agente opcional no inyecta herramientas en la shell activa; efectos secundarios con aprobación explícita.

## Qué está en el repositorio

`~/projects/archo-term` es un repo Git independiente. En este corte, `main` no tiene commits y los archivos del proyecto aparecen sin seguimiento: **no hagas `git clean` ni descartes esos archivos**. El directorio superior `~` también tiene un Git independiente y no corresponde al proyecto.

- `Cargo.toml` y `Cargo.lock`: workspace de `flux-terminal` y `flux-app`.
- `crates/flux-terminal/src/lib.rs`: PTY, proceso y grid VT con `alacritty_terminal =0.26.0`. No hay un segundo backend PTY. Entrada real, resize del grid y de PTY, scrollback acotado y cierre fuera del hilo UI. En P1 ya se integraron `spawn_with_events` y `TerminalEvent::{Wakeup, ChildExit}`. El callback debe ser no bloqueante y no reentrar en el núcleo.
- `crates/flux-app/src/main.rs`: ejecutable **actual**, prototipo GPUI `=0.3.0`. Ventana nativa y una shell real, resize aproximado y teclado básico. Sigue usando un temporizador para leer el grid; todavía **no** usa la UI ligera ni las notificaciones del núcleo.
- `README.md`, [`docs/roadmap.md`](docs/roadmap.md), [`docs/development/orchestration.md`](docs/development/orchestration.md) y el diseño HTML.
- Pendientes de documentación/infra: `AGENTS.md` y ADR inicial tienen borradores en staging, pero no se integraron (estaban desactualizados o daban GPUI por definitivo). El enlace al ADR del README se debe resolver. Faltan pin reproducible del toolchain, `.gitignore`, CI y auditoría de licencias. No hay `LICENSE` global acordada; los manifests actualmente declaran MIT.

## Evidencia, no promesas

- Entorno utilizado: Arch, Rust/Cargo 1.100.1, escritorio Wayland con XWayland. **Ubuntu y Xorg independiente no se han probado.**
- Actual workspace: `cargo fmt --all -- --check`, `cargo check --offline --locked --workspace --all-targets`, `cargo clippy --offline --locked --workspace --all-targets -- -D warnings`, `cargo test --offline --locked --workspace` y build Release de la app pasaron durante la sesión. Tras integrar el núcleo por eventos se repitieron formato, Clippy y test del workspace. No se repitió Release de la app principal después de ese cambio.
- Tres pruebas de núcleo PTY con `/bin/sh`: marcador de salida que no puede venir del eco, resize verificado mediante `stty size`, salida de shell con un status controlado. Una prueba verifica que `Wakeup` anuncia salida real.
- GPUI abrió ventana y shell hija en Wayland y XWayland. No confundir la apertura con un test completo de entrada, selección o ciclo de vida.
- Separamos coste del toolkit y del núcleo con ejecutables aislados. Medianas de tres arranques Release en Wayland a los 2 s, memoria del **proceso padre**, sin shell hija:

| Variante | RSS aprox. | PSS aprox. |
|---|---:|---:|
| GPUI vacío | 145 MiB | 89–93 MiB |
| GPUI con texto, sin PTY | 147–148 MiB | 91–95 MiB |
| PTY sin ventana | 4 MiB | 2 MiB |
| Flux con GPUI | 150 MiB | 92–97 MiB |
| Foot (referencia local; Ghostty no estaba en PATH) | 14–15 MiB | 5 MiB |
| `winit` + `softbuffer`, vacío | 8,7 MiB | 4,4 MiB |
| `winit` + `softbuffer` + `cosmic-text`, texto sin PTY | 13,2 MiB | 7,7 MiB |
| Candidato ligero con PTY real | 17 MiB | 11 MiB |

La variante final con features Wayland/X11 también compiló en Release y abrió con una shell hija en Wayland y XWayland: ~18 MiB RSS, **una observación por backend**. No son presupuestos ni mediciones de carga. El tiempo hasta la primera superficie (26 ms en una corrida del candidato) no es tiempo hasta prompt ni latencia de entrada.

## Qué queda fuera del repo y dónde encontrarlo

El staging temporal se perdió una vez al reiniciar; la ventana GPUI se recuperó del historial de ediciones de Pi. **Desde entonces todo el trabajo de pruebas vive en** `~/.local/state/flux-orchestration/archo-term/`, no en `/tmp`.

| Ruta relativa a ese estado | Contenido |
|---|---|
| `staging/` | Copia para el worker, ejemplos de benchmark y borradores de docs. No es el repo principal. |
| `winit-softbuffer-spike/` | Ventana vacía Wayland para aislar memoria de la UI. |
| `winit-text-spike/` | Texto/raster con `cosmic-text =0.19.0`; modo de scroll de diagnóstico, no la terminal. |
| `winit-pty-spike/` | Candidato Wayland: `winit =0.30.13` + `softbuffer =0.4.8` + `cosmic-text`, conectado a `staging/crates/flux-terminal`. Wakeups coalescidos, sin sondeo periódico. |
| `winit-pty-x11-spike/` | **Punto de partida más avanzado:** mismo candidato con features Wayland y X11 y lock propio. Aún aislado. |
| `target/release/flux-app` | Prototipo GPUI anterior. |
| `target/release/p1-softbuffer-pty-x11` | Binario candidato validado para apertura, todavía no integrado. |
| `p0-baseline-verified.log`, `p0-alternative-verified.log`, `p1-text-bench.log`, `p1-pty-runtime.log`, `p1-x11-runtime.log`, `p1-workspace-verify.log` | Resultados; los números de la tabla proceden de aquí. |
| `measure-p0.py`, `smoke-display.sh` | Herramientas de desarrollo para medir y hacer smoke; no forman parte del runtime. |
| `dispatch.sh`, `tasks.log`, `overnight.sh`, `overnight.log`, `overnight.status` | Envío visible de tareas acotadas, monitor y registro de la ronda nocturna. |

El candidato ligero pasó formato, `cargo check` y Clippy; se ejecutaron y pasaron **cuatro pruebas unitarias puras del teclado** (UTF-8 sin duplicar, Ctrl+C/D/Z, teclas nombradas y teclas no mapeadas). La variante X11 es el mismo `main.rs` salvo un comentario y cambios acotados de features en Cargo. Ninguna de esas pruebas demuestra que los eventos reales del compositor lleguen bien a la shell.

## Primera tarea de mañana

1. **Probar el candidato ligero interactivo, sin sustituir el binario principal.** En Wayland y luego forzando XWayland: escribir `pwd`, `printf 'áñ 世界\n'` y `stty size`; redimensionar y comprobar geometría; interrumpir `sleep 10` con Ctrl+C; comprobar salida de shell con `exit` y cierre normal de ventana. Verificar que no queda el hijo. Anotar los fallos, no dar por hecho que las pruebas unitarias cubren esto.
2. Si pasa, decidir con un ADR si se integra el backend ligero. Mantener aisladas la PTY y la UI. El gran ahorro de RAM está verificado en este equipo; falta comprobar throughput y latencia bajo carga. No borrar GPUI hasta que el candidato tenga un camino de regresión comprobable.
3. Completar P1: render de celdas que preserve colores ANSI/truecolor, estilo, cursor y caracteres anchos; métricas de fuente correctas (evitar que `cosmic-text` vuelva a envolver líneas ya separadas por la VT); scrollback, selección y copy/paste. El snapshot actual solo lleva texto plano; los estilos no están implementados. Revisar también respuestas PTY a consultas de terminal: el puente de eventos actual solo publica `Wakeup` y `ChildExit` y no reenvía `PtyWrite`.
4. Después cerrar P1 con uso real y continuar P2. No saltar a tabs, drawer o IA antes de tener una terminal interactiva fiable.

Comandos útiles desde el repo (sin `--offline` si aún faltan dependencias en caché):

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo run --locked -p flux-app  # app principal: todavía GPUI

state="$HOME/.local/state/flux-orchestration/archo-term"
CARGO_TARGET_DIR="$state/target" cargo test --locked --release \
  --manifest-path "$state/winit-pty-x11-spike/Cargo.toml"
# Ejecutar solo después de revisar. Dejar abierto para probar a mano:
env -u DISPLAY -u ENV -u BASH_ENV SHELL=/bin/sh "$state/target/release/p1-softbuffer-pty-x11"
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u ENV -u BASH_ENV SHELL=/bin/sh \
  "$state/target/release/p1-softbuffer-pty-x11"
```

## Roadmap completo

| Fase | Entrega y puerta de salida |
|---|---|
| **P0 — validado** | Inspección, ventana Linux nativa y PTY real; comparación de stack. Falta formalizar ADR; no es una terminal diaria. |
| **P1 — en curso** | Una sesión real, entrada/salida ANSI, resize, selección, clipboard y ciclo de vida. Primer marco visual fiel al HTML. Sin polling innecesario. |
| **P2 — base integrada** | Tabs, splits visibles, foco/resize y restore con PTYs nuevas. Faltan detalles de interfaz del prototipo y navegación avanzada. |
| **P3 — pendiente** | Drawer derecho con árbol perezoso, preview de solo lectura, Git, watcher y paleta. Sin ejecutar HTML ni seguir symlinks fuera. |
| **P4 — pendiente** | Integración de shell opcional (OSC 7/133 + hooks); bloques fiables; compositor, historial y modo raw que no interfiera con TUI/SSH. |
| **P5 — pendiente** | Agente opcional por sesión, provider SSE OpenAI-compatible configurable, contexto mínimo, tools con límites, diffs y aprobaciones, cancelación y concurrencia acotada. |
| **P6 — pendiente** | Benchmarks de RSS/CPU/latencia, 3 tabs y 8 sesiones bajo carga; pruebas con Vim, htop, SSH y tmux; Ubuntu, auditorías y empaquetado. |

## Retomar con un agente nuevo

- `tmux list-panes -a -F '#{session_name}:#{window_name}.#{pane_index} #{pane_id} #{pane_current_command} #{pane_current_path}'` para localizarlo. En este corte Pi estaba en `%0` de `asistente` y la ronda en otra ventana, `asistente:flux-ronda`; los IDs pueden cambiar.
- Lanzar el Pi **desde el repo**, o conservar el Pi existente e iniciar un chat nuevo. No es necesario cerrar la sesión de tmux. El worker comprobado fue `nan/qwen4-35b-a3b`. El modelo exacto del brief, Qwen3.5-35B-A3B, no estaba en el catálogo visible. No inventar endpoint local ni copiar credenciales a archivo alguno.
- Una tarea a la vez. Dar al worker ruta de staging, archivos autorizados, criterios y límites. No confundir instrucciones de alcance con un sandbox. Determinar el directorio real de sesiones de Pi del nuevo panel antes de usar `dispatch.sh`; al cambiar cwd cambia ese directorio.
- La ronda del 12/12 terminó sus dos encargos (PTY + tests de teclado). Solo queda el heartbeat hasta las 09:00 CET, no hay una cola infinita ni merges automáticos. Se arregló un fallo del verificador que enviaba diagnósticos vacíos; luego check/Clippy pasaron para ambos encargos. El monitor no cierra Pi.
- Revisar diffs y lockfile antes de ejecutar código nuevo o integrarlo. Mantener `docs/roadmap.md` al día con evidencia y pendientes, no solo el plan.
