# Roadmap

## Ventana macOS

[Barra integrada](macos.md#diferencias-respecto-a-linux): doble clic para maximizar/restaurar y ajuste al soltar en el borde superior. Pruebas de gestos, coordenadas con varios monitores y separación entre controles y fondo. Falta validar en escritorio interactivo.

## Agente opcional en macOS

[Instalación con `--agent-ui`](macos.md#agente-opcional) separada de la variante ligera. Ajustes indica si el compositor está disponible. Probados la base `/v1`, la vista previa de la URL completa y el atajo personalizado. No se conectó a proveedores externos.

## Entrada y paneles — posterior a 0.0.1

En `feature/macos` se integra `23f5bee` con [adaptadores Darwin](adr/0003-input-macos.md). Validados los splits tras `cd` y renombrado, la detección de imágenes en un portapapeles privado y el cálculo de desplazamiento por clic. Pendiente probar clic y pegado en una sesión gráfica real.

`flux-app-light`: los splits heredan el directorio real de la shell local al dividir, también sin hooks; el pegado de imágenes delega `Ctrl+V` a la TUI y un clic en la línea activa mueve el cursor con flechas en editores compatibles. [Uso y límites](../README.md) · [Decisión técnica](adr/0002-input-linux.md). Sin cambios de formato del layout, de GPUI ni de permisos del agente.

Pruebas en Arch: gate offline (285 pruebas del workspace y 238 con `agent-ui`, conjuntos solapados), `SPLITS`, `CURSOR` con Readline y `PASTE` con sonda sintética en Wayland y XWayland anidados. Xvfb validó entrada, resize y salida. Falta validar la lectura de imágenes en sesiones reales de Pi y Claude Code, otros escritorios y Ubuntu para esta revisión.

## Distribución 0.0.1 — Linux x86_64

Primera [release de Flux Terminal](https://github.com/ipepio/flux-terminal/releases/tag/v0.0.1): variante ligera sin agente, compilada en Ubuntu 24.04 aislado, con instalador por usuario, iconos, configuración, licencias y `SHA256SUMS`. Se mantiene el baseline GPUI del [ADR 0001](adr/0001-linux-terminal-stack.md). [Requisitos, pruebas e incidencias](development/p6-validation.md#v001--linux-x86_64). El siguiente objetivo es evaluar macOS con hardware real. No hay un binario macOS en esta versión.

## Rework de mantenibilidad

**R-1 a R7 completadas** en `flux-app-light`: [contratos y mapa](architecture.md), [reglas de trabajo](development/orchestration.md), [entregas y métricas](development/rework.md). Entrada por propietario, estado y ciclo de vida separados, pintor común, drawer y modales por responsabilidades, pipeline de frame y rejilla modular. El frontend predeterminado sigue siendo GPUI. No se ampliaron los permisos del agente ni se añadieron dependencias.

[R7](development/p6-validation.md#r7--validación-del-rework): 300 pruebas unitarias distintas, 38 escenarios anidados en Arch, Xvfb y gate en Arch y Ubuntu aislado. Reproducidos y corregidos el pegado por clic en la barra superior y el paso de eventos de ratón bajo el compositor del agente. Seguimiento: variación entre tandas de CPU, aumento pequeño de memoria y menor mediana de caudal PTY; no se declara una mejora de rendimiento ni certificación de escritorio. Render incremental fuera de este alcance.

## Ajuste de pestañas, barra superior y paleta

Revisión posterior: cerrar una pestaña inactiva con la × repinta la barra y conserva la activa; guard de 450 ms / 4 px contra doble clic accidental en la misma ×. Barra superior de 42 px lógicos con pestañas incrustadas y contiguas a toda altura (estilo anterior) y botones de herramientas redondeados; paleta más alta con geometría compartida, tarjeta radio 14 y filas con selección redondeada. Validado en Arch con 35 escenarios GUI por defecto y 4 con `agent-ui` (variante inicial) y 21 escenarios tras restaurar pestañas incrustadas; [evidencia](development/p6-validation.md#ajuste-de-pestañas-barra-superior-y-paleta). El binario instalado se actualizó con `--force`. Lanzador renombrado visiblemente a **Flux Terminal** con icono PNG 512×512 en hicolor instalado por `scripts/install-linux.sh`.

## Producto antes del rework

P0 validado; P1–P5 con su alcance integrado completo (V1+V2, S1–S5 y acabado visual U1–U5 fiel a `design/terminal-concept.html`: tema/config personalizable, chrome con iconos y botones clicables, árbol multinivel del drawer, paleta unificada comandos+archivos y tarjetas de agente/bloques OSC), más modal de Ajustes y scrollback reforzado. P6 revalidado en Arch y en entorno aislado Ubuntu 24.04.5 LTS; los pendientes residuales de certificación externa/red están documentados abajo.

## P0 — Spike Linux/arquitectura (VALIDADO)

- Una sola PTY vía `alacritty_terminal` =0.26.0; ventana GPUI =0.3.0
  (Wayland/X11).
- Evidencia en Arch con Rust 1.100.1: `cargo fmt --all -- --check`,
  `cargo check --offline --locked --workspace --all-targets`,
  `cargo clippy ... -- -D warnings`, `cargo test --offline --locked
  --workspace` y `cargo build --offline --locked -p flux-app` pasaron.
- Smoke: Wayland confirmó surface attach; X11 vía XWayland confirmó
  ventana; ambos con shell hija. No prueba teclado, selección ni cierre
  normal.
- Comparación en Wayland, Release, mediana de 3 arranques independientes:
  ventana GPUI vacía **145 MiB RSS**, Flux **150 MiB**, núcleo PTY sin
  ventana **4 MiB**, Foot **14 MiB**, ventana `winit` + `softbuffer` vacía
  **8,7 MiB**. Se midió el proceso padre a los 2 s, no la shell hija.
- Se mantiene GPUI en el ejecutable actual. El backend alternativo no
  está elegido: faltan el coste de texto y scroll y la prueba con PTY.
- Pendientes explícitos: compatibilidad interactiva completa y Ubuntu.

## P1 — Vertical slice de terminal (EN CURSO)

- Núcleo PTY: eventos de salida y cierre de shell integrados; pruebas con
  `/bin/sh` para salida real, resize y código de salida.
- Núcleo P1.1: snapshot visible por celdas (`visible_snapshot`) con texto
  base + combinantes, ancho/espaciadores (CJK), colores ANSI
  indexados/default/RGB, flags de estilo y cursor/modo; `scrollback_snapshot`
  acotado (últimas N filas del histórico de la pantalla activa);
  `scroll_display`/`scroll_to_bottom` sobre la VT; `grid_snapshot` conservado
  por compatibilidad. Pruebas deterministas de grid y cursor/scrollback.
- Spike `winit` + `softbuffer` + `cosmic-text`: PTY real y redibujado
  por eventos, sin sondeo. Pasaron 4 pruebas unitarias del mapeo de
  teclado. En Wayland presentó una ventana y midió **17 MiB RSS** y
  **11 MiB PSS** en Release (mediana de 3; shell hija excluida).
- Variante con Wayland y X11: build Release correcto; prueba de apertura
  con shell hija en Wayland y XWayland.
- Candidato ligero integrado como crate opt-in `flux-app-light` (mismas
  dependencias que el spike, núcleo del workspace): entrada corregida
  (`Space` como tecla nombrada, Ctrl+C/D/Z y Ctrl+A/E/U/L/W, flechas),
  resize idempotente con refresco de contenido, Wakeup coalescido, ciclo de
  vida (`ChildExit` con status preservado, `CloseRequested`) distinto de
  errores. Smoke automatizado en Wayland y XWayland (compositor anidado
  en Arch): `pwd`, espacios/Unicode, `stty size` 39×147→25×77, Ctrl+C,
  `exit` y cierre con trabajo en primer plano sin procesos supervivientes.
  **No** es frontend por defecto; GPUI sigue siendo el baseline
  ([ADR 0001](adr/0001-linux-terminal-stack.md)).
- No se integró el reenvío automático de `PtyWrite` (DSR/DA): las
  respuestas podrían llenar una cola sin cota si el hijo deja de leer
  su entrada. Pendiente: presupuesto de bytes confirmado por escrituras
  reales.
- P1.3: el candidato pinta el grid por celdas con ANSI de 16/256 colores,
  truecolor, estilos, combinantes, ancho doble y cursor. Respeta las
  columnas de la VT; usa métricas de fuente medidas, redibujado sin polling
  y scroll por rueda. Pruebas de raster y regresión en Wayland/XWayland
  anidados: resize a escala 2× en Wayland, recuperación vía Ctrl+C tras
  salida continua y cierre sin procesos supervivientes. No es una prueba
  de latencia ni de cambios dinámicos de DPI.
- Medición en Release, Wayland anidado (mediana de 3 arranques
  independientes, a 2 s de mapear la ventana con shell, solo proceso padre):
  GPUI **149,5 MiB RSS / 88,2 MiB PSS**; candidato P1.2 sin el renderer por
  celdas **23,2 MiB RSS / 15,9 MiB PSS**; candidato P1.3 **21,6 MiB RSS /
  14,3 MiB PSS**. Son mediciones en reposo, no presupuestos ni mediciones de
  carga.
- P1.4: selección visual por arrastre, con pruebas de raster, caracteres
  anchos, wrap y cancelación ante cambios de contenido.
- P1.5: `Ctrl+Shift+C/V` copia la selección y pega texto en la PTY, con I/O
  fuera de la UI, rechazo de respuestas de pegado caducadas y límite de
  bytes hacia la PTY (no de la lectura interna de `arboard`). Copia con
  ratón y pegado Unicode comprobados de extremo a extremo en Wayland y
  XWayland anidados en Arch; no se validó GNOME/Ubuntu ni Xorg independiente.
- **S1 integrado (configuración TOML, IME y búsqueda en scrollback):**
  - `config/default.toml` y `crates/flux-app-light/src/config.rs` (lectura Linux `O_NOFOLLOW|O_NONBLOCK`, límite 64 KiB, subconjunto TOML estricto que rechaza claves de secretos como `token`/`api_key`/`password`, `--config PATH` y fallback XDG `$XDG_CONFIG_HOME/flux/config.toml`).
  - IME por ruta única (`window.set_ime_allowed(true)`, `WindowEvent::Ime::{Preedit, Commit, Disabled}`, guardia `ime_preedit` para evitar envíos duplicados al confirmar composición).
  - Búsqueda incremental en scrollback (`crates/flux-app-light/src/search.rs`, `Ctrl+Shift+S`, `Enter`/`Shift+Enter` siguiente/anterior, `Esc` cierra, acotada en memoria).
- **Pendiente residual de P1**:
  - compatibilidad VT avanzada: reenvío DSR/DA con presupuesto de bytes confirmado;
  - validación interactiva en escritorio GNOME/Ubuntu real y Xorg en hardware (Xvfb tiene smoke X11 directo).
- P1.6: `APP_CURSOR` consulta el modo vivo de la PTY enfocada; bytes SS3 y
  CSI verificados en ambos backends anidados.

## P2 — Multiplexer (SLICES BÁSICOS INTEGRADOS)

- **P2.1 integrado:** `flux-workspace` modela tabs, splits y foco con IDs
  estables; cerrar un panel colapsa su rama sin reemplazar las sesiones
  restantes. El modelo admite hasta 32 sesiones y profundidad de split 8.
- El layout se guarda como JSON v1 con cwd explícito y límite de 1 MiB;
  valida la topología antes de restaurar y reemplaza el archivo de forma
  atómica. No guarda procesos, historial ni secretos. Cwd no UTF-8 no se
  serializa en v1 y no se garantiza durabilidad frente a un corte eléctrico.
- Evidencia: 19 pruebas del modelo/persistencia, 61 pruebas del workspace
  en total, formato, Clippy estricto y builds Debug y Release offline con
  lockfile fijo. El candidato Release pasó el smoke de PTY y portapapeles
  en Wayland y XWayland anidados en Arch; todavía es de una sola PTY.
- **P2.2a integrado en `flux-app-light`:** pestañas con PTYs independientes.
  `Ctrl+Shift+T/W` crea/cierra y `Ctrl+PageUp/PageDown` alterna. Cada pestaña
  nueva arranca en el cwd explícito de inicio (todavía no se sigue `cd` de la
  shell). Dos PTYs verificadas en Wayland y XWayland anidados: se mantienen
  los PID al alternar; una tab en segundo plano continúa su trabajo y cerrar
  otra no afecta su proceso. Pasó también el smoke de portapapeles. 68 pruebas
  del workspace y Clippy estricto.
- **P2.2b integrado:** splits derecha/abajo (`Ctrl+Shift+E/O`), foco por
  clic o `Ctrl+Shift+PageUp/PageDown`, cierre/colapso (`Ctrl+Shift+Q`). El
  renderer compone celdas, selección y cursor desde el origen de cada panel
  sin contaminar a sus vecinos. Prueba real de 3 pestañas/8 PTYs bajo salida
  continua, resize comprobado con `stty` y cierre sin procesos supervivientes,
  con regresiones de tabs, portapapeles, Vim, tmux y htop en Wayland/XWayland
  anidados en Arch.
- **P2.3 integrado:** al usar `--layout PATH`, el candidato guarda JSON al
  cerrar y restaura la topología, el foco y el cwd de cada hoja con shells
  nuevas. Sin flag no toca disco. Si el layout o sus cwd son inválidos,
  arranca una sesión nueva sin sobrescribir el archivo. Prueba de reinicio con
  3 PTYs y un cwd distinto por hoja en ambos backends; 84 pruebas del workspace
  y Clippy estricto.
- **V1 integrado (paleta Flux y chrome nativo):** `theme.rs` y `chrome.rs`
  llevan a `flux-app-light` los tokens de `design/terminal-concept.html`
  (grafito `#111214`, texto `#d9dbe1`, acento lavanda `#a9a0f7`, paleta ANSI 16
  armonizada), barra superior de pestañas clickable con indicador superior de
  2 px, cabeceras compactas por panel con punto de foco y `cwd` (borde
  enfoque/inactivo), y statusbar inferior con punto verde, `cwd`, rama Git,
  sesiones, resumen OSC opt-in y badge `AGENT`. En ventanas muy pequeñas el
  chrome colapsa sin romper el grid.
- **S2 integrado (separadores arrastrables, zoom temporal, renombrado y reordenado de pestañas):**
  - `flux-workspace`: `Tab.title` opcional persistido en JSON v1 retrocompatible y `Tab::dividers()` para geometría determinista de divisores.
  - `flux-app-light`: divisores arrastrables por ratón con hit-testing (`panes::PixelDivider`, `divider_at`, `ratio_for_pointer`), zoom temporal del panel enfocado (`Ctrl+Shift+Z` + indicador `ZOOM` en la statusbar), renombrado inline de pestaña (`Ctrl+Shift+N`) y reordenado de pestañas (`Ctrl+Shift+ArrowLeft/Right`).
- **U1 integrado (personalización real y tema dinámico):** `config.rs`/`theme.rs`/`default.toml` admiten presets (`flux-dark`, `tokyo-night`, `catppuccin-mocha`, `gruvbox-dark`, `flux-light`) y overrides hex de tokens/ANSI, `[terminal]` (familia, tamaño, line-height, padding, cursor, scrollback, shell), `[ui]` (visibilidad de bandas, gap, drawer) y `[keybindings]` configurables con validación/colisiones; zoom de fuente (`Ctrl+=/-/0`) y recarga en caliente (`Ctrl+Shift+,`).
- **U2 actualizado (interfaz compacta):** pestañas desde el borde superior, sin la fila de marca (38 px lógicos menos). `+`, cierre `×`, doble clic para renombrar y, a la derecha, lupa de la paleta y engranaje de Ajustes (`show_topbar` controla estos dos iconos). El modo compacto por defecto (`[ui].compact`, Ajustes → Interface) integra ruta, rama y recuento de paneles en la barra de estado, ahorrando otros 28 px lógicos a escala 1. La fila separada vuelve al desactivarlo o al ocultar la barra inferior. Divisiones solo en la cabecera de cada panel; botón del drawer abajo a la derecha en la barra de estado; toast flotante; iconos vectoriales geométricos nativos (`icons.rs`) y hit-testing de cada banda.
- **Ajustes y scrollback integrados:** modal de configuración (`settings.rs`, `Ctrl+,`, engranaje junto a las pestañas o «Open settings» en la paleta) con pestañas Theme/Terminal/Interface/Agent/Shortcuts: tema, fuente, interlineado, padding, cursor, scrollback, shell, toggles de bandas, gap, endpoint/modelo del LLM sin tokens y captura validada de atajos (conflictos y gestos fijos rechazados; `Supr` restaura defaults). `Ctrl+S`/Save valida, escribe TOML normalizado de forma atómica (0600, sin seguir symlinks, conserva overrides de tema y descarta comentarios) y aplica en caliente. Barra vertical visible/arrastrable por panel (`scrollbar.rs`, `scroll_info` en `flux-terminal`), rueda de líneas y píxeles, `Shift+rueda` con mouse reporting, `Shift+PageUp/PageDown`, `Shift+Home/End` y `Ctrl+Shift+Arriba/Abajo` en pantalla normal; en alt-screen/TUI las teclas siguen yendo a la PTY.
- **Mouse reporting para TUI integrado:** clics, arrastres, rueda y hover (según `?1000h/?1002h/?1003h`) se reenvían a la PTY en SGR `?1006h` o fallback X10 con modificadores; `?1007h` traduce rueda a flechas; selección local con `Shift+arrastrar` aun con mouse tracking y `Ctrl+Shift+C/V` la copia/pega. Smoke `MOUSE` con fixture TUI (`?1049h/?1000h/?1002h/?1006h`) en ambos backends.
- **Optimización del renderizado de celdas:** caché efímera por panel y repintado para la geometría de ASCII simple (hasta 376 combinaciones de carácter, negrita y cursiva). Color, recorte y posición se recalculan por celda. Unicode y combinantes conservan el shaping completo. Comparación de píxeles y benchmark manual `bench_dense_grid` en Release; carga sintética de 100 actualizaciones en `tests/gui/bench.py`.
- **Selección de Pi sin Shift:** el evento de soltar usa la última celda válida del panel original y el mismo botón, no el ancla del arrastre. Regresión reproducida con `TuiAltScreen` de Pi 1.10.0 y corregida en Wayland y XWayland anidados (`PI_SELECTION`).
- **Selección persistente, adjunto al agente y Settings en vivo:** la selección local de Flux sobrevive a repintados; `Ctrl+Shift+A` con selección activa la conserva resaltada y la ofrece como adjunto consentido (`Ctrl+I`/`+sel`, preview literal). Settings aplica el borrador en vivo (`apply_settings_preview` → tema/métricas/UI/atajos) y `Esc`/Cancel restaura la configuración previa; `apply_scale` conserva el puntero cuando no cambia la escala física (evita perder clics en la misma posición).
- **Selección congelada y portapapeles/consultas TUI:** al soltar el arrastre se congela el texto seleccionado y el resaltado persiste ante repintados de Pi/TUI (copiar/adjuntar usa siempre ese texto); `Ctrl+V` y el resto de `Ctrl+<letra>` llegan a la PTY (Pi pega imágenes leyendo el portapapeles con `wl-paste`); clic derecho pega texto local y `Shift+clic derecho` reenvía el botón a la app que capture el ratón. La VT responde de forma acotada a OSC 10/11/4 y DA1/DA2/DSR (escritura no bloqueante única ≤512 B, sin cola), de modo que el tema de sistema de Pi distingue mensajes del usuario y del agente. Smoke `QUERY` (paleta/DA) y `PASTE` (clic derecho + Ctrl+V + imagen PNG en portapapeles aislado) en ambos backends; `TABCLOSE` verifica cierre de pestaña activa/inactiva/izquierda con pestañas a la derecha.
- GPUI sigue siendo el frontend principal (baseline); `flux-app-light` permanece opt-in.

## P3 — Drawer de archivos (BASE INTEGRADA)

- Lectura confinada por FD con `openat2`, sin seguir symlinks, sin fallback
  permisivo; preview literal de regulares hasta 64 KiB, sin ejecutar HTML.
- Cajón derecho lazy con navegación por teclado/ratón, preview y foco propio;
  `inotify` refresca nombres del directorio visible. `Ctrl+Shift+R` refresca y
  relee `.git/HEAD` sin lanzar Git. Pruebas sobre symlinks, FIFO, límites, cambios
  de workspace y respuestas tardías; smoke del foco y resize en ambos backends.
- **V2 integrado (`syntax.rs` + drawer en color):** entradas del árbol
  coloreadas por tipo/extensión (directorios, symlinks, `.rs`, `.md`,
  TOML/JSON/YAML, Shell/Python), barra de título del preview con subrayado
  lavanda y etiqueta de lenguaje, números de línea atenuados y resaltado
  léxico lineal `O(n)` sin dependencias nuevas ni regex (Rust, TOML, JSON,
  YAML, Markdown, Shell, Python, C/JS/TS), siempre sobre texto acotado y
  saneado con `escape_controls`.
- **S3 integrado (paleta de comandos, drawer redimensionable y filtro rápido):**
  - Paleta modal `Ctrl+Shift+P` (`crates/flux-app-light/src/palette.rs`) con búsqueda incremental por subsecuencia/subcadena sobre acciones seguras de la app (pestañas, splits, zoom, búsqueda, drawer, bloques OSC y compositor `agent-ui`).
  - Borde izquierdo del drawer arrastrable por ratón (`200 px` hasta `60%` del ancho de ventana, sin romper la geometría mínima del grid).
  - Filtro rápido en memoria dentro del directorio visible (`/` cuando el drawer tiene el foco, sin relanzar I/O de disco ni escapar de la raíz confinada).
- **U3 integrado (árbol expandible y preview completo):** árbol multinivel perezoso y confinado sobre `flux_files::Root` (expandir/colapsar con flechas o clic, sin seguir symlinks), cabecera del drawer con botones clicables (buscar, refrescar, cerrar), preview con ruta separada, botón de copiar contenido y pie `Read only · lenguaje · UTF-8`.
- **U4 integrado (paleta unificada comandos + archivos):** búsqueda conjunta de acciones y archivos del workspace con backdrop modal, iconos, hover, selección por teclado o clic, rueda de desplazamiento y apertura directa de archivos.
- Pendiente residual: persistir el conjunto expandido del árbol entre reinicios y vista diff Git sin invocar binarios Git en raíces no confiables.

## P4 — Integración shell (BASE INTEGRADA)

- Parser único con observador OSC 7/133 opt-in, BEL/ST adyacente y cancelación
  probada. Hook Bash manual; 32 bloques en memoria por sesión, duración, status
  y cwd no confiable. El título muestra un resumen numérico, sin capturar comandos.
- **S4 integrado (hooks Zsh/Fish opt-in y visor modal de bloques OSC):**
  - Hooks manuales y pasivos `contrib/flux.zsh` y `contrib/flux.fish` (junto a `contrib/flux.bash`) emitiendo OSC 7/133 sin captura de secretos ni ejecución implícita.
  - Overlay modal de bloques OSC (`crates/flux-app-light/src/blocks.rs`, `Ctrl+Shift+B` y entrada en la paleta de comandos) mostrando los últimos bloques en memoria (estado, duración y `cwd` marcado explícitamente como no confiable).
- **U5 integrado (visor de bloques como tarjetas):** modal con backdrop, tarjeta redondeada, cabecera y botón `Close` clicable, mini-tarjetas por bloque (`✓`/`×`, duración, exit status y `cwd` marcado como no confiable) y rueda de ratón.
- Sin autorización derivada del OSC ni mutación del cwd confiable. Raw por defecto.

## P5 — Agente (CLIENTE CLI Y COMPOSITOR OPT-IN INTEGRADOS)

- **P5.1 integrado:** `flux-agent` separado del terminal: SSE incremental, cotas y
  cancelación, aprobación explícita con desafío de terminal y sin reintentos,
  redirecciones, proxies heredados ni herramientas. Verificado contra stub local,
  no nube.
- **P5.2 integrado (`flux-app-light --features agent-ui`, opt-in):** compositor
  modal en la banda inferior (`Ctrl+Shift+A`) sin alterar el binario por defecto
  (sin `reqwest`/`tokio` cuando la feature está apagada). El literal `agent >`
  solo vive como etiqueta del compositor; el modo raw pasa `agent >` intacto a la
  PTY. Revisión corrigió `take_result` no bloqueante (`try_recv`), `request_id`
  monótono contra eventos tardíos, filtrado a `ElementState::Pressed` con soporte
  de `Space`, edición confinada a `Draft`, ajuste medido de preview en filas y
  columnas (cuenta conservadora de caracteres no ASCII, invalidado al redimensionar
  o perder foco), recorte estricto de `REPLY_CAP` en frontera UTF-8 y visibilidad
  de la respuesta en `Finished`. Verificado en Wayland y XWayland anidados contra
  stub SSE loopback (`FLUX_APP_COMPOSER_TEST=1`): raw passthrough, preview sin
  red, `Esc` vuelve a `Draft`, aprobación exacta y cancelación en vuelo.
- **S5 integrado (cola de inferencia, propuestas puras SHA-256 y adjunto consentido opt-in):**
  - `crates/flux-agent/src/queue.rs`: `InferenceQueue` pura y acotada (concurrencia por defecto 1, cola FIFO acotada, reserva de slot en `AwaitingApproval` y cancelación aislada por sesión).
  - `crates/flux-agent/src/proposal.rs`: modelos puros `PatchProposal` y `CommandProposal` sin I/O ni ejecución, con verificación anti-TOCTOU mediante SHA-256 (FIPS 180-4 propio, cero dependencias nuevas) y rechazo explícito de wrappers de shell (`sh -c`).
  - Compositor `agent-ui`: adjunto opt-in de la selección activa (`Ctrl+I`, desactivado por defecto), incluido literalmente en el preview medido antes de aprobar el envío; nunca envía texto de terminal sin acción explícita del usuario.
- **U5 integrado (compositor como tarjeta estilo `.inputbox.agent`/`.agent-card`):** fases `Draft`/`Preview`/`Streaming`/`Finished` con insignia `Sparkle`, borde acento y badge `AGENT`; botones clicables (`Preview`, `Approve & Send`, `Back`, `Cancel`, `Copy`, `New`, `Close`) con los mismos guards que los atajos (`preview_fit` medido e invalidado al redimensionar/perder foco), hit-testing puro `ComposerHit` y `reply_for_copy` acotado/saneado solo en `Finished`.
- `flux-agent` sigue sin acceso a PTYs ni ejecución de herramientas o escrituras en disco (un ejecutor externo queda fuera de este crate por contrato de seguridad).

## P6 — Hardening (GATE FINAL ARCH Y UBUNTU 24.04 AISLADO VALIDADOS)

- Toolchain pin, `scripts/check.sh` (por defecto y `--features agent-ui`), CI
  Linux configurada (con `libxcursor1`, `fonts-dejavu-core` y `ca-certificates`),
  tarballs locales reproducibles byte a byte en Arch y Ubuntu 24.04 (incluyendo
  `config/default.toml` y `contrib/flux.{bash,zsh,fish}`), inventario de
  licencias y RustSec (747 dependencias, 0 vulnerabilidades, 5 avisos de
  mantenimiento). Tras Ajustes/scrollback se verificaron **237 pruebas del
  workspace** por defecto, **186 pruebas** de `flux-app-light --features
  agent-ui` (+20 sobre las 166 por defecto; 257 pruebas unitarias distintas), 61 tests del parser
  vendorizado y builds Release.
- Matriz Arch final (con V1+V2, S1–S5, U1–U5, Ajustes y scrollback): **31 smokes
  GUI Release** en Wayland/XWayland anidados (2×14 incluyendo `QUERY`, `PASTE`,
  `SETTINGS`, `SCROLL`, `MOUSE` y `TABCLOSE`) + 2 `agent-ui` + Xvfb: SSH local, Vim/tmux/htop,
  Unicode/clipboard con clics en chrome, rueda/teclado/barra de scroll,
  modal de ajustes con guardado y cancelación, resize bajo carga/tabs/8 PTYs,
  OSC y agente SSE local. Benchmarks
  reproducibles (`n=3` por backend): **20,34 MiB RSS / 12,50 MiB PSS** en
  Wayland (`0,0%` CPU idle) y **19,98 MiB RSS / 13,49 MiB PSS** en XWayland
  (`0,0%` CPU idle); ver [método, resultados y límites](development/p6-validation.md).
- Entorno aislado Ubuntu 24.04.5 LTS (`GLIBC 2.39`, Rust 1.100.1, userns +
  `bwrap` sin red externa): la ronda de Ajustes/scroll pasó `scripts/check.sh`
  offline (233 workspace + 183 `agent-ui` + Release), `tests/agent_cli.py`,
  `tests/gui/xvfb-smoke.sh` y tarball reproducible `3918a292...`; la ronda de
  mouse reporting para TUI (SGR/X10 + Shift+drag) añadió 2 pruebas y el modo
  `MOUSE`, y pasó en Arch (`scripts/check.sh` 235+185, 25 smokes, tarball
  `3b1823bf...`) y en Ubuntu 24.04 aislado (`scripts/check.sh` 235+185, `xvfb`,
  tarball reproducible `88c65828...`). La ronda final de selección persistente,
  adjunto al agente y Settings en vivo pasó Arch (`scripts/check.sh` 236+186,
  25 smokes, tarball `e9000878...`) y Ubuntu 24.04 aislado (`scripts/check.sh`
  236+186, `xvfb`, tarball `2e34248f...`). La ronda final de selección congelada,
  consultas VT, clic derecho/Ctrl+V y cierre de pestañas pasó Arch
  (`scripts/check.sh` 237+186, 31 smokes, tarball `e3d35202...`) y Ubuntu 24.04
  aislado (`scripts/check.sh` 237+186, `xvfb`, tarball `cea1ac5a...`).
- Modo compacto y renderer tras `deb9fcb`: Arch y Ubuntu aislado, 238 pruebas del workspace y 187 de `flux-app-light --features agent-ui` (167 comunes), más benchmark manual en Arch. Tiempo de dibujo sintético 144×36: 9,925 → 1,140 ms. CPU del padre en 100 actualizaciones: 800 → 170 ms en Wayland y 720 → 170 ms en XWayland. [Metodología y límites](development/p6-validation.md#interfaz-compacta-y-caché-de-glifos-comparación-con-deb9fcb).
- Siguen pendientes la accesibilidad AT-SPI del candidato ligero, la sesión de escritorio Ubuntu/GNOME interactiva, Xorg en hardware, la auditoría legal de redistribución y las pruebas contra proveedor cloud real. La CI de Linux ya se ejecuta en GitHub y el código propio cuenta con `LICENSE` MIT.
