# Flux: mapa y contratos de arquitectura

Empieza por [AGENTS.md](../AGENTS.md). Este documento define responsabilidades, no el estado de una entrega. El [ADR 0001](adr/0001-linux-terminal-stack.md) fija la elección del runtime. El [registro del rework](development/rework.md) distingue lo propuesto de lo integrado.

## Dónde empieza cada cambio

| Necesidad | Dueño | No debe hacer |
| --- | --- | --- |
| Interpretar bytes, modos VT, consultas, historial, snapshots y fin de proceso | `flux-terminal` | Decidir el foco, leer archivos por una ruta OSC o autorizar acciones |
| Pestañas, árbol de divisiones, foco e IDs estables, persistencia de layout | `flux-workspace` | Conservar PTYs, prompts, argumentos de ejecución o scrollback |
| Abrir, vigilar y previsualizar archivos | `flux-files` | Seguir enlaces, reabrir por una ruta no confinada, ejecutar contenido |
| Transporte SSE, cancelación, límites y propuestas sin ejecución | `flux-agent` | Escribir en la terminal, consumir contexto implícito o invocar herramientas |
| Interfaz nativa ligera y coordinación | `flux-app-light` | Reinterpretar la VT, instalar otro runtime o hacer obligatoria la red |
| Comparador GPUI | `flux-app` | Heredar cambios del candidato por accidente |

## Flujos que deben sobrevivir a una extracción

- **Entrada:** Winit → propietario del evento → acción local o bytes hacia una sesión concreta. No deducir la aplicación por el título, prompt o nombre del proceso. Un modal bloquea la entrada subyacente, incluidos IME, rueda y movimiento. Un resultado asíncrono solo se aplica si sigue vigente después de un cambio de contexto.
- **Ratón:** usar la misma geometría para pintar y resolver el clic. Una captura pertenece a un botón y una sesión; al soltar importa la última celda válida del panel original. En una TUI con seguimiento, Shift permite seleccionar localmente. El texto capturado no cambia al repintar. No pegar por un clic fuera de la rejilla ni en otra PTY por error.
- **Pestañas:** el workspace indica la sesión; el registro de procesos conecta su ID con la PTY. Cerrar una pestaña afecta solo a sus hojas. Ignorar notificaciones tardías. Restaurar topología no reproduce comandos. La ventana se cierra sin esperar joins bloqueantes en el hilo de UI.
- **Salida:** la PTY notifica cambios; el frontend agrupa notificaciones y obtiene snapshots de paneles visibles cuando corresponde. No añadir polling continuo. Separar preparar geometría y datos de pintar; respetar recorte, ancho doble, combinantes, selección, cursor y orden de las capas. No cachear líneas o pantallas sin un límite y una política de invalidación.
- **Drawer:** el modelo gestiona foco, árbol, revisión y petición. El trabajador de E/S usa canales acotados, descriptores de `flux-files` y notifica después de publicar. Rechazar resultados de otra raíz/generación y descartar recursos al cerrar. Sin E/S de archivos en el pintado.
- **Ajustes:** el borrador puede cambiar la vista en vivo; cancelar restaura el valor previo, guardar valida y persiste. Mantener TOML y JSON compatibles. No inferir el cwd real de una shell a partir de una etiqueta.
- **Agente:** compilación opcional `agent-ui`. El texto raw siempre es raw. Adjuntar selección es explícito; la aprobación corresponde al destino, modelo y texto exactos legibles en la vista previa. Invalidarla al cambiar las condiciones. Nada de red en la variante ligera por defecto. El Pi de una PTY no es el compositor de Flux.

## Dónde trabajar en la interfaz ligera

Rutas relativas a `crates/flux-app-light/src/`. Los módulos de raíz son la entrada a cada área, no lugares para añadir toda la lógica.

| Cambio | Punto de entrada | Validar como mínimo |
| --- | --- | --- |
| Arranque, ventana y notificaciones asíncronas | `main.rs` → `app/lifecycle.rs`, `app.rs` | Inicio, resize y salida con sesiones vivas |
| Regla de foco o atajo | `app/events/owner.rs` y `app/events/keyboard.rs`; `input.rs` traduce gestos y bytes; `app/actions.rs` ejecuta acciones de UI | Modal, repetición, IME, shell raw y drawer |
| Ratón, rueda, selección o pegado | `app/events/{pointer,wheel}.rs`, `app/{mouse,scroll,clipboard_actions}.rs`, `app/state.rs` | `ROUTING`, `MODAL_ROUTING`, `MOUSE`, `PASTE`, `PI_SELECTION`, `SCROLL` |
| Geometría, paneles y sesiones | `app/{layout,panels}.rs`, `panes.rs`, `tabs.rs` | `SPLITS`, `TABS`, `TABCLOSE`, `LAYOUT` |
| Capas y texto de UI | `app/frames/{prepare,present}.rs` y `layers/`; `painter.rs`; `chrome/{geometry,view}.rs` | Hit-test y recorte, `CLIP`, `SETTINGS` |
| Texto VT | `renderer/{grid,glyph,colors,metrics,pixels,border}.rs` | Pruebas de píxeles y `bench_dense_grid` |
| Archivo, árbol y vigilancia | `drawer/{model,model/tree,geometry,worker,view}.rs` | Generaciones/IDs, confinamiento y `DRAWER` |
| Configuración y Ajustes | `config.rs`, `config/parse.rs`, `app/config.rs`, `settings/{model,keys,geometry,view}.rs` | Validación, compatibilidad del TOML, `SETTINGS` |
| Modal del agente | `composer/{draft,model,geometry,view}.rs` y `app/overlays.rs` | Compilar también sin la feature. `COMPOSER`, `MODAL_ROUTING` y pruebas de autorización |

## Dependencias de la interfaz

Dirección de trabajo: arranque → coordinación → decisiones de entrada y modelos → vistas → primitivas gráficas. Una vista no importa un explorador de archivos para dibujar texto. Un manejador de evento delega la decisión de foco; un pintor no escribe en PTYs. Usar tipos de dominio y visibilidad privada antes que estados globales, macros de enrutamiento o un bus genérico. Mantener el orden de destrucción de `Surface` antes de `Window`.

Si la decisión cambia dependencias entre crates, confinamiento, persistencia, permisos o ABI del runtime, explica la alternativa y el riesgo en un ADR antes de implementarla. No editar el historial de un ADR aceptado para presentar una propuesta como decisión.
