# R-1 a R7 · Reorganización de Flux

Objetivo: poder modificar una interacción sin recorrer toda la aplicación. Mantener el comportamiento de `flux-app-light`, la configuración y los límites de recursos. No es una migración de runtime, un rediseño visual ni una optimización incremental. [Contratos](../architecture.md) · [Proceso](orchestration.md) · [Validación](p6-validation.md).

## Secuencia y salida exigible

| Fase | Entrega revisable | Criterio de aceptación |
| --- | --- | --- |
| R-1 | Entrada `AGENTS.md`, arquitectura, proceso y esta guía | Desde la raíz se llega al dueño de cada cambio, prohibiciones, pruebas y relevo sin conocer una sesión previa. |
| R0 | Base inmutable, métricas y pruebas de caracterización | Identificar la copia inicial y el diff exacto. Proteger prioridades de entrada y comportamientos frágiles antes de extraerlos. No codificar un bug conocido como resultado deseado. |
| R1 | Enrutamiento de Winit | Despachador corto; decisiones de destino centralizadas; separar teclado, puntero, rueda e IME. Probar modales, captura, clic derecho y cambio de foco. |
| R2 | Estado y ciclo de vida | Arranque aislado, estado cohesivo con operaciones propias, invalidación explícita de selección, arrastres y pegados. Evitar un `App` global repartido entre archivos. |
| R3 | Pintura compartida | Primitivas de texto, color y relleno sin dependencia del drawer. Conservar truncado medido, clipping y aprobación solo de texto íntegro. |
| R4 | Drawer, Ajustes y compositor | Separar modelo, tareas, geometría, interacción y vista donde corresponda. Sin ampliar APIs públicas, romper cancelación ni el aislamiento de la feature. |
| R5 | Pipeline de render | Separar preparación, rejilla y composición/presentación. Misma geometría y salida en el oráculo de píxeles. Conservar caché acotada y refresco por sesión. |
| R6 | Limpieza | Revisar duplicados, código muerto, comentarios, dependencias directas y complejidad restantes. No ocultar avisos, borrar pruebas ni crear renombrados sin función. |
| R7 | Revisión integral y validación | Comparar con R0, ejecutar gates y fixtures aislados, informar de fallos y pendientes, verificar el contenido integrado y compilar Release sin agente. |

## Cómo decidir si mejora

- Objetivo de arranque: `main.rs` por debajo de 150 líneas. Orientación, no cuota: una función que supera 100 líneas o 25 de complejidad cognitiva merece revisión; listas declarativas y pruebas no equivalen a lógica de control. No fragmentar por número de líneas ni introducir `allow` para ganar la métrica.
- Revisar con `cargo clippy --locked --offline --workspace --features flux-app-light/agent-ui --no-deps -- -W clippy::cognitive_complexity -W clippy::too_many_lines`. Comparar la misma variante. Este diagnóstico adicional no sustituye al Clippy estricto de `scripts/check.sh`.
- Medir `bench_dense_grid` con `cargo test --locked --offline --release -p flux-app-light bench_dense_grid -- --ignored --nocapture`. Verificar checksum y tiempo por separado. Mismo host, fuente, perfil y carga, sin procesos de compilación concurrentes. Para la aplicación comparar tres arranques por backend con `FLUX_APP_BENCH=1` en P6. Informar CPU activa, reposo, RSS/PSS y caudal por separado. No confundirlos con latencia visual.
- Las pruebas de enrutamiento se hacen con estados sintéticos. Para datos reales de entrada/salida usar exclusivamente el entorno aislado de P6 y contenido ficticio. Una repetición exitosa no elimina un fallo previo.

## Registro

- Referencia de implementación anterior: `88eb70ff472edbf69d4229d0d704073412d27f8b` (staging). El repositorio de trabajo puede no tener historial. No crear un commit allí ni incluir archivos del usuario para replicar la referencia.
- R-1 `6b793f4`: guías de trabajo y criterios de aceptación. R0 `ddccec9`: referencia con historial completo en un bundle local verificado, binario anterior conservado, 24 pruebas nuevas de caracterización. Los identificadores de esta lista son de staging, no del repositorio principal.
- R1 `be6bf27`: propietario de entrada explícito y manejadores de Winit. Clic derecho solo en una celda válida del panel enfocado; modales sin movimiento, rueda o pegado subyacentes. R2 `8d0efd4`: ciclo de vida, vista, tipografía, caché de paneles y estado de interacción con invalidación propia. Se preservan selección congelada, nonce y captura de divisor.
- R3 `aefd91a`: `Painter` y límite compartido de texto, sin importar dibujo del drawer. R4 `ea2e1db` y `8195b93`: E/S del drawer separada, árbol, geometría, edición y vistas de los modales. La revisión detectó una aserción perdida sobre el ancho de la vista previa; el worker la restauró antes de aceptar el cambio.
- R5 `77e62d6`: plan del frame, capas, presentación y pases de rejilla. R6 `298daa3` y `6556d96`: chrome, vistas y teclado del compositor, parsing por sección, árbol y aceptación de resultados; se retiraron las siete exenciones de `dead_code` del frontend. Ningún cambio de dependencia o lockfile.
- R7 `3bdda66`: pruebas privadas de los dos fallos de entrada con controles positivos, antes y después. [Matriz completa, medidas, paquetes y límites](p6-validation.md#r7--validación-del-rework).

## Qué cambió y qué no

| Indicador | Base | R7 |
| --- | ---: | ---: |
| Líneas de `main.rs` | 3.723 | 55 |
| Campos directos de `App` con `agent-ui` | 59 | 29 |
| Archivos de `flux-app-light/src` con más de 1.000 líneas, incluidos tests | 8 | 0 |
| Avisos adicionales de complejidad cognitiva en producción | 7 | 0 |
| Avisos adicionales de longitud en producción | 17 | 1 |
| Archivos Rust de `flux-app-light/src` | 21 | 91 |
| Líneas Rust de ese frontend, incluidos tests | 23.443 | 27.028 |

Antes `window_event` ocupaba 749 líneas físicas y marcaba 125/25 en Clippy. Ahora delega en el despachador de `app/events.rs` (38 líneas) y las decisiones de foco se prueban sin Winit. El único aviso adicional de longitud en producción es `syntax::is_keyword`, una lista declarativa por lenguaje; no se ha ocultado con `allow`. El diagnóstico adicional excluye tests; el gate estricto normal sí usa `--all-targets`. Se ganó separación, no menos líneas totales: hay más módulos, tipos, imports y pruebas. Evitar crear módulos vacíos o envolver llamadas que ya expresen bien la operación.
