# P6 — Validación local de Flux en Linux

## v0.0.1 — Linux x86_64

`flux-terminal-0.0.1-linux-x86_64.tar.gz` contiene solo `flux-app-light` como ejecutable de Flux, sin `agent-ui`. El SHA-256 del archivo es `c17c6a2c27bf8cf4e8df35db4bd064c810a1d83f0a2766eb49e5eabef74a67da`. El ELF se compiló con Rust 1.100.1 en Ubuntu 24.04.5 aislado (`x86_64-unknown-linux-gnu`); el símbolo de glibc más reciente exigido es `GLIBC_2.39`. No se ofrece un binario universal Linux. Ver [instalación y requisitos](../../README.md#instalar-v001-en-linux-x86_64).

- Arch y Ubuntu aislado: `cargo fetch --locked --offline --target x86_64-unknown-linux-gnu` con caché preparada, `FLUX_OFFLINE=1 bash scripts/check.sh`, 281 pruebas del workspace y 234 de `flux-app-light --features agent-ui` (se solapan; un benchmark ignorado por variante), CLI SSE con loopback y Xvfb. La [CI del commit base](https://github.com/ipepio/flux-terminal/actions/runs/49763997483) pasó en GitHub. RustSec local `9af89d8dc`: cinco advertencias de mantenimiento, ninguna vulnerabilidad reportada por esa instantánea.
- Arch, compositor anidado: 34 escenarios sobre el binario de distribución y cuatro sobre un binario separado con `agent-ui`. Pasaron 35/38 a la primera. En Wayland, `ROUTING` detectó un pegado inesperado en la prueba sobre la barra y `SCROLL` no observó la fila esperada al volver al final. En XWayland `PI_SELECTION` no observó el inicio de la sonda. Los tres pasaron en tres repeticiones por escenario sin cambios. No se aisló la causa; no se consideran pruebas deterministas. No se probó GNOME interactivo ni Xorg físico.
- Paquetes `--light` y de desarrollo generados dos veces en cada entorno, idénticos dentro del mismo entorno con los mismos binarios de entrada. El paquete Ubuntu incluye inventario de 134 paquetes (cuatro propios), avisos de 130 crates de terceros y los de la biblioteca estándar Rust. El empaquetador avisa si el toolchain no suministra `COPYRIGHT-library.html`, como en Arch. No equivale a una auditoría legal ni a demostrar builds independientes idénticos.
- Verificados el SHA-256, la extracción, el binario y la instalación en hogares temporales de ambos entornos, `desktop-file-validate`, el rechazo de colisiones y la conservación de la configuración en la actualización. Xvfb pasó también con el binario instalado desde el tarball Ubuntu.

Para preparar el paquete desde la raíz, tras llenar la caché y validar `scripts/check.sh`, compilar expresamente la variante ligera por separado. El inventario describe esa variante de Cargo, no inspecciona el ELF proporcionado.

```sh
cargo build --offline --locked --release -p flux-app-light
archivo=flux-terminal-0.0.1-linux-x86_64.tar.gz
SOURCE_DATE_EPOCH=0 bash scripts/package-linux.sh --light target/release "$archivo"
sha256sum "$archivo" > SHA256SUMS
sha256sum -c SHA256SUMS
```

## Resultados históricos de P6

**Resultado:** gate local de compilación, regresiones, benchmarks y empaquetado pasado en Arch Linux x86_64 y en entorno aislado Ubuntu 24.04.5 LTS (`GLIBC 2.39`) tras integrar V1+V2, S1–S5, el acabado visual U1–U5 (tema/config personalizable, chrome 1:1 con iconos y botones clicables, árbol multinivel, paleta unificada y tarjetas de agente/bloques), el modal de Ajustes con vista previa en vivo y persistencia TOML atómica, el scrollback reforzado (barra arrastrable, teclado y Shift+rueda) y el mouse reporting SGR/X10 para TUI con selección local Shift+arrastrar, sin dependencias Cargo nuevas. Esto no certifica escritorio Ubuntu/GNOME interactivo, Xorg en hardware ni CI remota en GitHub. GPUI sigue como baseline y `flux-app-light` (con `--features agent-ui` aparte) es opt-in.

## R7 — Validación del rework

Revisión de staging `6556d96` (Rust) + `3bdda66` (fixtures), frente a `88eb70f`. No cambia `Cargo.lock`. En Arch y en Ubuntu 24.04.5 aislado (`GLIBC 2.39`): caché offline del target Linux x86_64, `scripts/check.sh` con fmt, check, Clippy estricto y Release; **276** pruebas del workspace y **229** de la variante `agent-ui` (205 comunes, **300 distintas**, más un benchmark ignorado que se ejecutó aparte en Arch). CLI SSE contra loopback y Xvfb pasaron en ambos. El árbol Cargo del binario ligero por defecto no incorpora `flux-agent`, `reqwest`, `hyper`, `tokio` ni `rustls`.

- Arch: **38/38** escenarios Release, 19 por backend anidado (Wayland y XWayland): `ROUTING`, `MODAL_ROUTING`, `QUERY`, `PASTE`, `MOUSE`, `SETTINGS`, `SCROLL`, `SPLITS`, `DRAWER`, `CLIP`, `LAYOUT`, `TUI`, `SSH`, `CURSOR`, `TABCLOSE`, `TABS`, `OSC` activado, `COMPOSER` y `PI_SELECTION`. Xvfb es aparte. No implica que los fixtures no puedan ser intermitentes en otras ejecuciones.
- `ROUTING`: con el Release anterior se pegaba en la PTY al hacer clic derecho en la barra de pestañas. Ahora no se pega allí y sí en la celda enfocada. `MODAL_ROUTING` con `agent-ui`: antes llegaba movimiento al abrir el compositor; ahora no pasan movimiento ni rueda, y al cerrar vuelven a llegar. Ambos negativos se reprodujeron antes en los dos backends. `routing_probe.py` solo emite marcadores sintéticos. El modo modal no envía nada a un proveedor.
- Tarballs locales reproducidos dos veces por entorno y comparados byte a byte; SHA-256 Arch `639ef540b1374d6367c825db6e4bb616961fa4493655aaf9a81db8c55d3609b5`, Ubuntu `02c72437685cd6757939aec2618bfb83df735d6a1b931d0c23c7c228f71f3c66`. Sin publicación ni certificación legal. No se actualizó la base RustSec en este corte.

### Rendimiento R7

Rejilla 144×36, tres ejecuciones Release con cinco calentamientos y cien repintados por ejecución: mediana **1,148 → 1,126 ms**, mediana de p95 **1,235 → 1,178 ms**, checksum `c018439415c55f57` en las seis. Es un caso de render, no una comparación píxel a píxel de toda la aplicación.

En tandas separadas la CPU de la carga `j` pasó de 170/150 ms a 640/630 ms (Wayland/XWayland), pero el binario original volvió a dar valores altos al repetirlo. La causa del cambio de nivel no está aislada. Para comparar, se repitió en el mismo intervalo, mismo harness y sin compilaciones: tres arranques independientes por versión y backend en orden A-B-B-A-A-B (A = binario de R0, B = R7). Medianas:

| Backend y versión | CPU activa ms | RSS / PSS KiB | Arranque ms | Marcador shell ms | PTY MiB/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Wayland A | 630 | 20.928 / 13.115 | 116,12 | 31,77 | 70,23 |
| Wayland B | 630 | 21.180 / 13.346 | 117,01 | 31,75 | 62,73 |
| XWayland A | 620 | 20.424 / 14.054 | 117,07 | 32,01 | 60,79 |
| XWayland B | 630 | 20.888 / 14.501 | 115,97 | 32,20 | 58,05 |

CPU del proceso padre para 100 actualizaciones a 50 Hz y 150 ms de margen; no se detectaron ticks extra en reposo durante las ventanas de 2 s. Las medianas de memoria aumentaron ligeramente y las de caudal PTY bajaron. Pocas muestras y variación entre ejecuciones: no atribuir causalidad ni afirmar mejoras globales o de latencia visual. Evidencia local: `r7-arch-gate.log`, `r7-ubuntu-gate.log`, `r7-gui-summary.log`, `r7-before-*.log`, `r0-dense-*`, `r7-dense-*`, `r0-bench.log`, `r7-bench.log` y `r7-paired-*.log` en el directorio de revisión indicado al final.

### Ajuste de proporción del modal de Ajustes

Geometría compartida entre `overlay_rect`, `layout`, hit-test y vista: `MAX_MODAL_WIDTH=620` (antes 740), `header_h=cell_h+18`, `tabs_h=cell_h+10`, `body_row_h=cell_h+6`, `footer_h=cell_h+16`, separadores/bordes invariantes y `MAX_ROWS=14`. A 900×600 con `row_h=16` la tarjeta mide **620×404** (ratio 1,54; antes ~740×310) con las 14 filas de Shortcuts visibles; en 360×220 se recorta a 4 filas (360×184) y mantiene márgenes de 8 px. Vista centra verticalmente textos e iconos en bandas altas; `hit_test` mapea filas con `body_row_h`.

Arch: `cargo fmt --all -- --check`, Clippy estricto, 210 pruebas `flux-app-light` y 234 con `agent-ui`, y `SETTINGS` en Wayland/XWayland sobre el binario instalado (`5cfbaac0...`, config preservada). Durante las pasadas completas falló de forma intermitente `drawer::tests::worker::watcher_avisca_creacion_y_rename` (inotify, no relacionado con Ajustes); pasó al repetir y en dos ejecuciones completas posteriores con `agent-ui`. No se verificó visualmente en un escritorio real; captura/pie de teclado cubren el flujo.

### Instalador de usuario

`scripts/install-linux.sh` copia el binario Release existente a `${XDG_BIN_DIR:-$HOME/.local/bin}`, instala `packaging/com.flux.Flux.desktop` (ID `com.flux.Flux`, que coincide con el `app_id`/`WM_CLASS` de la ventana; se evita la subcadena «terminal» porque `archo-shell` agrupa bajo el pin `foot` cualquier `app_id` que la contenga) en `${XDG_DATA_HOME:-$HOME/.local/share}/applications` con `Name=Flux Terminal`, `StartupWMClass=com.flux.Flux` e `Icon=com.flux.Terminal`, retira con validación conservadora los antiguos `com.flux.Terminal.desktop` y `com.flux.Terminal.Light.desktop` reconocibles como launcher previo, e instala `packaging/com.flux.Terminal.png` (512×512 RGBA) en `${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps/com.flux.Terminal.png`, el SVG a color `packaging/com.flux.Terminal.svg` en `${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/com.flux.Terminal.svg` y el simbólico `packaging/com.flux.Terminal-symbolic.svg` (`currentColor`, para consumidores que recolorean iconos simbólicos) en `${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/com.flux.Terminal-symbolic.svg`, y solo crea `${XDG_CONFIG_HOME:-$HOME/.config}/flux/config.toml` (0600) si falta; nunca sobrescribe una configuración existente. No usa root, red ni compilación. Rechaza colisiones sin `--force`, enlaces simbólicos en destinos y argumentos inválidos; con `--force` sustituye atómicamente binario, lanzador y los tres iconos con rollback y backups temporales, conservando la configuración. La entrada `.desktop` se valida independientemente con `desktop-file-validate`.

Verificado en un `HOME` temporal: instalación nueva con modos `755/644/600`, colisión sin `--force`, actualización forzada conservando un `config.toml` centinela, `--help`, error de `--release-dir` sin valor, rutas XDG con espacios y rechazo de symlink. El paquete local contiene `com.flux.Flux.desktop`, `flux-app.desktop` (baseline GPUI) y los tres iconos. Verificado en `HOME` temporal: migración elimina los launchers antiguos reconocibles (`com.flux.Terminal.desktop` y `com.flux.Terminal.Light.desktop`), un `com.flux.Terminal.desktop` ajeno se conserva con aviso, y el `app_id` Wayland de la ventana se observó con `WAYLAND_DEBUG=client` como `com.flux.Flux`; GTK `IconTheme.has_icon` devolvió verdadero para `com.flux.Terminal` y `com.flux.Terminal-symbolic`. Tras reinstalar se reinició `archo-shell.service` (PID 1161671 → 1164332) porque el dock escanea el catálogo de aplicaciones solo al arrancar; la primera versión con `com.flux.Terminal` quedó agrupada bajo el pin `foot` del dock de Archo por su matcher amplio de terminales, de ahí el cambio a `com.flux.Flux`. Verificado en `HOME` temporal: colisión solo del icono o del simbólico sin tocar binario/lanzador, rechazo de symlink en SVG, actualización forzada que reemplaza los tres iconos y conserva config, rutas XDG con espacios y renderizado de ambos SVG con `rsvg-convert`. En la instalación real también coinciden byte a byte `com.flux.Terminal.svg` (`fc51fa9c...`) y `com.flux.Terminal-symbolic.svg` (`7181c6b6...`); `Icon=com.flux.Terminal` sigue apuntando al icono principal y la variante simbólica queda disponible por nombre estándar `com.flux.Terminal-symbolic`. En la instalación real de Arch se probó actualización con `--force` conservando la configuración, con lanzador **Flux Terminal** válido y los iconos instalados coincidentes byte a byte con los de `packaging/`; el binario instalado coincide byte a byte con `target/release/flux-app-light` (SHA-256 `fd82a1aa7953f0fac1fb83b6db645ed8c4bc31f64cb6358c54606533dcd37399`) y los smokes aislados arrancaron desde `~/.local/bin/flux-app-light`. No se registró una prueba de lanzamiento desde el menú gráfico real; no modifica la certificación de escritorio pendiente.

### Ajuste de pestañas, barra superior y paleta

Cierre de una pestaña inactiva desde ×: `close_tab_by_index` solicita repintado aunque la pestaña visible no cambie; se añade guard puro de 450 ms / tolerancia 4 px para ignorar un segundo Close repetido en la misma zona (Select, `+`, otras posiciones y teclado no se bloquean). `TABCLOSE` cubre ahora cerrar la pestaña 2 mientras la 3 está activa, conservar PIDs/PTY de 1 y 3, comprobar que el segundo clic inmediato no cierra la 3 y cerrar después otra pestaña en coordenada distinta, en Wayland y XWayland anidados. La barra superior pasa a 42 px lógicos con pestañas incrustadas y contiguas a toda altura (sin huecos, ancho máximo 200, acento superior de 2 px y separador derecho como el estilo anterior) y botones de herramientas de 28×28 (radio 7) compartiendo geometría con el hit-test; el botón `+` ocupa 28 px inmediatamente tras la última pestaña; revisión posterior `822e824` restauró las pestañas incrustadas tras comprobar que las tarjetas separadas no gustaban. la paleta fija una geometría única (`PaletteGeometry`) con búsqueda `cell_height+24`, filas `max(cell_height+14, 30)`, padding de lista 6, tarjeta radio 14 y selección redondeada radio 7.

Arch: `cargo fmt --all -- --check`, Clippy estricto, 278 pruebas workspace y 231 con `agent-ui` (278 + 231 menos 207 comunes = 302 distintas). Tras restaurar las pestañas incrustadas, 21 escenarios GUI sobre el binario instalado (10×2: `TABCLOSE`, `CLIP`, `SETTINGS`, `SCROLL`, `MOUSE`, `SPLITS`, `PI_SELECTION`, `ROUTING`, `TABS`, `LAYOUT`, más Xvfb) pasaron. Los 35 escenarios por defecto y 4 de `agent-ui` anteriores también habían pasado con la variante de tarjetas. `ROUTING` y `CLIP` XWayland tuvieron fallos transitorios de foco/observación en alguna pasada; las repeticiones y la matriz final pasaron. El binario instalado se actualizó con `--force` conservando la configuración. La nueva altura de chrome no se midió de nuevo para rendimiento; el cambio es de UI/geometría.

## Reproducir

Toolchain fijado en `rust-toolchain.toml` y dependencias en `Cargo.lock`:

```sh
cargo fetch --locked
FLUX_OFFLINE=1 bash scripts/check.sh
python3 tests/agent_cli.py target/release/flux-agent
bash scripts/package-linux.sh target/release /tmp/flux-local.tar.gz
bash scripts/install-linux.sh --release-dir target/release   # opcional: app de usuario
```

La CI Linux compila, prueba, crea un tarball local y ejecuta RustSec en `ubuntu-24.04`. En el corte inicial aún no había remoto; la CI ya se ejecuta en GitHub. El tarball de Arch se valida en Arch; no es una distribución portable entre versiones de glibc. No instala ni sobrescribe archivos y no se publica. Incluye la entrada `.desktop`, los binarios Release, `config/default.toml`, los hooks `contrib/flux.{bash,zsh,fish}` y un inventario de licencias declaradas por Cargo; ese inventario no sustituye la revisión de redistribución, fuentes, licencias y avisos transitivos.

### Compatibilidad probada

| Entorno | Qué pasó |
| --- | --- |
| Arch, Hyprland anidado (Wayland) | 3 tabs/8 PTYs; 20 cambios de tamaño bajo salida continua; foco, `stty`, colapso, cierre sin supervivientes; drawer, copia/pega Unicode y clics reales en pestañas y barra de estado, layout sin replay, Vim, tmux, htop, `APP_CURSOR`, OSC opt-in, rueda/teclado/barra de scroll, modal de Ajustes con guardado y cancelación y compositor `agent-ui` contra stub SSE loopback. |
| Arch, XWayland del Hyprland anidado | La misma matriz Release (incluyendo el smoke `COMPOSER` con `--features agent-ui`). |
| Arch, Xvfb 21.1.26 (X11 directo, sin Wayland) | Candidato Release: entrada Unicode, resize de la PTY y salida de la shell. No prueba Xorg en hardware. |
| Ubuntu 24.04.5 LTS (`GLIBC 2.39`, userns + `bwrap` sin red externa) | `FLUX_OFFLINE=1 bash scripts/check.sh` (276 pruebas workspace + 229 con `--features agent-ui` + build Release), `tests/agent_cli.py`, `tests/gui/xvfb-smoke.sh` (X11 virtual) y tarball local reproducido byte a byte (`02c72437...`; incluye `config/default.toml` y `contrib/flux.{bash,zsh,fish}`). No prueba escritorio GNOME/Wayland ni Xorg en hardware. |
| SSH local por stdio | OpenSSH cliente/servidor reales con claves efímeras y host key fijada; sin abrir un puerto. En los dos backends anidados: PTY remota, `stty` antes/después, entrada Unicode y cierre. |
| Stub SSE en loopback | Framing fragmentado, HTTP/EOF inválidos, cancelación, límites y tool calls rechazadas. La CLI requiere aprobación en su PTY; el compositor gráfico (`--features agent-ui`) requiere preview medido visible en el viewport antes de aprobar y cancela la conexión con `Esc`. Sin conexión antes de aprobar ni al denegar. |
| Ajustes y scrollback | `tests/gui/gui-smoke.sh` modos `SETTINGS` (edición, captura, guardado, vista previa en vivo y restauración con `Esc`) y `SCROLL` en ambos backends anidados; tests unitarios de `settings`, `scrollbar`, serialización/guardado de config y gestos de teclado. |
| Mouse reporting TUI | `MOUSE` con `mouse_probe.py`: rueda, clic, arrastre diagonal inverso y coordenadas de liberación SGR. `Shift+arrastrar` y `Ctrl+Shift+C` recuperan el texto original incluso tras sustituir pantalla y portapapeles. Tests SGR/X10 en `mouse.rs`. |
| Selección nativa de Pi | `FLUX_APP_PI_SELECTION_TEST=1` y `FLUX_PI_TUI_CHUNK` apuntando al `dist/bundle/chunks/chunk-*.js` de Pi que exporta `TuiAltScreen`, `ProcessTerminal` y `Text`. Requiere Node y bwrap. `pi_selection.mjs` monta solo la UI en un entorno sin red ni perfil de usuario. Verifica selección activa y texto exacto del callback de copia después de soltar sin Shift, no el backend de portapapeles de Pi. Con Pi 1.10.0 falló antes del cambio en Wayland y pasó después en Wayland y XWayland anidados. |

Requisitos de fixtures: Bash, C/cc, Python 3, Hyprland con `hyprctl`, `jq`, `wtype`, `wayland-scanner`, headers Wayland/X11/Xtst, `wl-clipboard`, Vim, tmux, htop y OpenSSH para las pruebas respectivas. El runner crea sockets y un directorio de runtime privados. **No** enviar eventos al display ni manipular el portapapeles de la sesión normal.

```sh
for b in wayland xwayland; do
  for t in ROUTING QUERY PASTE MOUSE SETTINGS SCROLL SPLITS DRAWER CLIP LAYOUT TUI SSH CURSOR TABCLOSE TABS; do
    env "FLUX_APP_${t}_TEST=1" bash tests/gui/gui-smoke.sh target/release/flux-app-light "$b"
  done
  # Requiere FLUX_PI_TUI_CHUNK, Node y bwrap (ver tabla).
  FLUX_APP_PI_SELECTION_TEST=1 bash tests/gui/gui-smoke.sh target/release/flux-app-light "$b"
  FLUX_SHELL_INTEGRATION=1 FLUX_APP_OSC_TEST=1 \
    bash tests/gui/gui-smoke.sh target/release/flux-app-light "$b"
done
# Compositor gráfico del agente (opt-in, stub SSE loopback):
cargo build --offline --locked --release -p flux-app-light --features agent-ui
for b in wayland xwayland; do
  FLUX_APP_COMPOSER_TEST=1 bash tests/gui/gui-smoke.sh target/release/flux-app-light "$b"
  FLUX_APP_MODAL_ROUTING_TEST=1 bash tests/gui/gui-smoke.sh target/release/flux-app-light "$b"
done
cargo build --offline --locked --release --workspace
# Requiere Xvfb, pero no un compositor ni root.
bash tests/gui/xvfb-smoke.sh target/release/flux-app-light
```

`FLUX_GUI_PARENT=/ruta/al/socket` es necesario si el proceso no hereda `XDG_RUNTIME_DIR`/`WAYLAND_DISPLAY`. Los logs de cada smoke quedan en el directorio temporal que imprime el runner. El fixture `CLIP` usa exclusivamente el portapapeles del compositor anidado.

### Rendimiento observado

Arch, kernel 7.3.7, Hyprland 0.57.2, i7-12700KF, Rust 1.100.1, x86_64. Medianas de **3** arranques Release por fila, una ventana/una PTY, metadata y agentes desactivados. RSS/PSS del proceso padre únicamente, tras 2 s; CPU del padre en ventana de 2 s; arranque medido hasta observar ventana mapeada y shell en sondeo de ~100 ms. La latencia es **inyector → marcador de shell** (10 muestras por arranque, incluye inyector y sondeo), no latencia visual. La tasa incluye el envío del comando y mide 4 MiB entregados a la PTY, no frames o render completo.

| Entorno / binario | Arranque ms | RSS / PSS MiB | CPU idle (% 1 núcleo) | Mediana de entrada ms | Tasa PTY MiB/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Wayland / `flux-app-light` (con Ajustes/scroll) | 115,90 | 20,34 / 12,50 | 0,0 | 31,73 | 51,89 |
| Wayland / GPUI `flux-app` (corte P6 previo) | 216,70 | 150,07 / 88,77 | 0,5 | 31,54 | 75,72 |
| XWayland / `flux-app-light` (con Ajustes/scroll) | 117,52 | 19,98 / 13,49 | 0,0 | 32,10 | 57,72 |

La muestra GPUI/XWayland no completó la inyección sintética: no se publica una comparación para ese backend. En Wayland la tasa del candidato osciló entre 49,26 y 65,09 MiB/s (57,23–61,08 MiB/s en XWayland); la mediana de entrada fue estable (~31,7–32,2 ms). No se afirma ventaja de tasa ni latencia. El 0,0 de CPU significa que no se observaron ticks adicionales en esa ventana, no consumo cero. No se midió input-to-photon, 8 PTYs en memoria, ni rendimiento fuera del fixture.

Presupuestos **iniciales de investigación** en este mismo fixture, no SLO ni cifras de marketing: candidato ≤40 MiB RSS, ≤32 MiB PSS, ≤400 ms de mapeo+shell, ≤2% de CPU idle y ≤100 ms de mediana del marcador. No fijar todavía un umbral de throughput por su variabilidad. Para repetir, ejecutar tres veces por backend/binario:

```sh
FLUX_APP_BENCH=1 bash tests/gui/gui-smoke.sh target/release/flux-app-light wayland
```

### Interfaz compacta y caché de glifos: comparación con `deb9fcb`

Misma máquina, binarios Release del workspace, mismo `bench.py` actualizado y tres arranques independientes por versión y backend. Medianas del proceso padre, no de la shell ni del compositor. La carga `j` escribe 100 actualizaciones sintéticas de 120×24 celdas ASCII a 50 Hz, sin depender de las filas extra del modo compacto. Se acumula CPU desde el envío hasta 150 ms después del marcador (≈2,17 s de pared); no se cuentan frames presentados. El valor de reposo fue 0,0 % en todas las ventanas de 2 s.

| Entorno | CPU activa ms | RSS / PSS MiB | Arranque ms | Marcador shell ms | PTY MiB/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Wayland antes | 800 | 20,53 / 12,83 | 115,50 | 31,61 | 73,05 |
| Wayland después | 170 | 20,25 / 12,59 | 110,67 | 31,57 | 73,99 |
| XWayland antes | 720 | 19,75 / 13,42 | 109,82 | 31,66 | 74,39 |
| XWayland después | 170 | 19,86 / 13,58 | 109,79 | 31,59 | 68,77 |

La mejora clara es la CPU de la carga de redibujado (−79 % y −76 %). No se demuestra una mejora general de memoria, tasa PTY ni latencia visual; la mediana de tasa bajó en XWayland. Logs locales: `opt-before.log` y `opt-after.log`.

Prueba aislada del renderer: `cargo test --locked --release -p flux-app-light bench_dense_grid -- --ignored --nocapture`. Cuadrícula sintética 144×36 con estilos ANSI, 5 repintados de calentamiento y 100 cronometrados por ejecución. Mediana de tres ejecuciones: **9,925 → 1,140 ms** (p95 **10,083 → 1,179 ms**). Misma suma de píxeles `c018439415c55f57` antes y después; la prueba unitaria contrasta además todos los píxeles con y sin reutilización para estilos, cursor y selección. No mide parser, compositor ni pantalla física. Logs `dense-before.log`, `dense-after.log`.

## Auditoría y límites de aceptación

- `cargo audit` 0.22.1, base RustSec `9af89d8dc`: 747 dependencias en `Cargo.lock`, sin vulnerabilidades reportadas por esa instantánea; **5 avisos de paquetes sin mantenimiento** (`paste`, `ttf-parser`, `zbus_names`, `zvariant`, `zvariant_derive`). No equivale a auditoría manual. Los forks locales fijados se compararon con el upstream, pero `cargo audit` no valida sus parches.
- Navegación con teclado y foco en tabs/paneles/drawer/paleta/bloques verificados; los botones clicables nuevos del compositor/bloques/drawer/chrome tienen hit-testing unitario y `CLIP` verifica que el botón inferior del drawer redimensiona la PTY y recupera su tamaño al cerrar incluso tras Esc, la lupa abre la paleta y «New tab» crea otra shell, los clics sobre pestañas seleccionan o cierran la esperada y cada botón de división de la cabecera crea una PTY independiente. `SETTINGS` comprueba el engranaje y `COMPOSER` el flujo de teclado; los clics concretos de `Approve`/`Cancel` del compositor y `Close` de bloques están cubiertos por tests puros de geometría, no por el smoke GUI. IME cableado por ruta única (`WindowEvent::Ime`), pendiente de prueba manual con motor CJK interactivo en escritorio real. **Lector de pantalla / AT-SPI del candidato no implementado.** DPI dinámico, mouse reporting completo, GNOME/Ubuntu de escritorio, Xorg en hardware y provider remoto siguen sin certificar.
- El lector de portapapeles subyacente puede acumular texto antes del tope de pegado; el buffer OSC crudo de upstream sigue sin cota. Se acota la metadata local, no todo OSC. No se habilita OSC 52.
- Corte mouse reporting: `tui-mouse-arch-gate.log` (Arch `scripts/check.sh` 235+185, Clippy estricto y Release), `tui-mouse-gui.log` (25 smokes Release incluyendo `MOUSE`, `SCROLL`, `SETTINGS` y regresiones), `p6-tui-mouse-ubuntu.log` (Ubuntu 24.04 aislado, 235+185 + Xvfb + tarball `88c65828...`), tarballs Arch `flux-linux-arch-tui-mouse.tar.gz` (`3b1823bf...`), `mouse.rs`/`tests/gui/mouse_probe.py`.
- Corte selección persistente + Settings en vivo + adjunto al agente: `selection-live-arch-gate.log` (Arch `scripts/check.sh` 236+186, Clippy estricto y Release), `selection-live-gui.log` + `selection-live-gui2.log` (25 smokes Release; un `LAYOUT` xwayland falló una vez por foco transitorio y se endureció `start_app` con espera extra en XWayland), `selection-live-tar.log` (Arch `e9000878...`), `p6-selection-live-ubuntu.log` (Ubuntu 24.04 aislado 236+186 + Xvfb + tarball `2e34248f...`).
- Corte selección congelada + consultas VT + portapapeles TUI: `pi-fixes-arch-gate.log` (Arch `scripts/check.sh` 237+186, Clippy estricto y Release), `pi-fixes-gui.log` + `pi-fixes-gui2.log` (31 smokes Release: 2×14 incluyendo `QUERY`, `PASTE`, `TABCLOSE`, `MOUSE`, `SETTINGS`, `SCROLL` + Xvfb + 2 `COMPOSER`; un `TABCLOSE` xwayland perdió el primer atajo al arrancar por foco transitorio XWayland y se añadió warm-up vacío en el harness), `pi-fixes-tar.log` (Arch `e3d35202...`), `p6-pi-fixes-ubuntu.log` (Ubuntu 24.04 aislado 237+186 + Xvfb + tarball `cea1ac5a...`).
- Evidencia cruda de la revisión: `~/.local/state/flux-orchestration/archo-term/review-run.DKoLm0/`, corte U1–U5 (`p6-u1-u5-arch-gate.log`, `p6-u1-u5-gui-all.log`, `p6-u1-u5-ubuntu.log`, tarballs `c946a8f2...`/`aad0d282...`) y ronda Ajustes/scroll (`settings-scroll-arch-gate.log`, `settings-scroll-gui.log` + `settings-scroll-gui2.log`, `settings-scroll-bench.log`, `p6-settings-ubuntu.log`, tarballs `flux-linux-arch-settings.tar.gz` `b9f12831...` y `flux-linux-ubuntu2404-settings-scroll.tar.gz` `3918a292...`), parches `u1-custom-reviewed.patch`..`u5-reviewed.patch`, `gui-stable-geometry.patch` y `gui/`.
