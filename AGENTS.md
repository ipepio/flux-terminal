# Trabajar en Flux

## Empieza aquí

1. Consulta [estado y pendientes](HANDOFF.md) y [roadmap](docs/roadmap.md). Las notas de cortes antiguos son históricas, no órdenes.
2. Identifica el dueño del cambio y sus [contratos de arquitectura](docs/architecture.md). Para el runtime manda el [ADR 0001](docs/adr/0001-linux-terminal-stack.md).
3. Sigue el [proceso de trabajo y revisión](docs/development/orchestration.md) y los [criterios de R-1 a R7](docs/development/rework.md). En este rework solo el perfil `worker` implementa código y pruebas, en staging y una tarea cada vez. El revisor principal se ocupa personalmente de documentación, revisión, comprobaciones e integración. Sin jueces ni otros agentes.
4. Antes de entregar, verifica también los archivos nuevos y la variante sin `agent-ui`. Consulta las [pruebas aisladas](docs/development/p6-validation.md) antes de lanzar cualquier GUI.

## Límites no negociables

- El runtime es Rust nativo para Linux. El HTML de `design/` es referencia visual; no se carga en producción. `flux-app` (GPUI) sigue como baseline; `flux-app-light` es opt-in.
- `flux-terminal` posee PTYs y VT; `flux-workspace` posee topología/foco; `flux-files` posee lectura confinada y límites; `flux-agent` no puede escribir en PTYs ni ejecutar herramientas. No usar salida OSC, texto del modelo ni rutas mostradas como autorización.
- No ejecutar contenido del drawer. Acceso a archivos solo con descriptores confinados y límites. No sustituir un chequeo por descriptor con `canonicalize` y una reapertura por nombre. No manejar logs con secretos, prompts, scrollback o contenido de archivos reales.
- El modo raw no interpreta `agent >`. Cualquier envío de datos a un proveedor es opt-in y requiere aprobación del destino, modelo y texto exactos. Probar funcionalidades de red con stub de loopback y fixtures sintéticos.
- Correr `FLUX_OFFLINE=1 bash scripts/check.sh` después de `cargo fetch --locked`. Si hay cambios de GUI, usar los fixtures aislados de [P6](docs/development/p6-validation.md); nunca enviar teclado ni clipboard al escritorio activo.
- En el repo inicial todos los archivos son untracked y no existe remoto. Nunca ejecutar `git clean`, restaurar destructivamente o sobrescribir cambios previos. Los agentes implementan en staging con alcance explícito; la revisión y comprobaciones se hacen antes de aplicar el parche al repo real.
- Mantener [roadmap](docs/roadmap.md) y [handoff](HANDOFF.md) al día. Reportar qué pruebas se ejecutaron y qué sigue sin verificar. No confundir XWayland con Xvfb/Xorg, un build con compatibilidad de escritorio, ni la latencia del fixture con latencia visual.
