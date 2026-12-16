# Trabajar por cambios revisables

[Inicio](../../AGENTS.md) · [Mapa de responsabilidades](../architecture.md) · [Fases y métricas](rework.md) · [Fixtures P6](p6-validation.md)

## Roles y autorización

Durante el rework R0–R7, el único implementador es el perfil **`worker`** de Nabla. Una unidad de trabajo a la vez. El revisor principal define el alcance, mantiene los documentos, inspecciona el código, ejecuta sus propias pruebas y aplica el cambio aceptado. No escribe código, tests, scripts ni arreglos: devuelve las objeciones al mismo perfil. No hay jueces, investigadores, exploradores, Pi externo ni delegación en cadena. Las referencias a tmux o Qwen en relevos antiguos no son instrucciones vigentes para este rework.

## Antes de tocar archivos

1. Leer las reglas de la raíz, el contrato de la zona y el estado reciente. Identificar con `pwd`, `git status --short` y `git rev-parse --verify HEAD` la copia que se tiene delante. Si no existe HEAD, no deducir que los archivos son prescindibles.
2. El revisor fija una referencia en staging y comprueba su igualdad con los archivos del proyecto. Excluir `.git`, artefactos, configuraciones privadas y archivos ajenos. Nunca importar automáticamente todo el directorio. Un permiso de escritura por instrucción no es una sandbox.
3. Cada encargo indica: fase y resultado observable, ruta absoluta de staging, archivos o subárbol autorizados, exclusiones, comportamiento a conservar, pruebas relevantes, artefactos permitidos y criterio de parada. Si falta alcance, el worker informa del bloqueo sin ampliarlo.

## Al implementar

- El worker trabaja solo en el staging autorizado. No crea commits ni branches, no integra, no publica, no ejecuta la GUI y no toca el escritorio, la terminal del usuario, secretos o archivos externos. Sin nuevas dependencias, cambios de lockfile, `vendor/`, `unsafe` propio o excepciones de lint sin revisión expresa.
- Preferir decisiones puras y pequeñas con tests de comportamiento. Extraer estado y operaciones juntos. Una rama específica de la UI no debe reaparecer en cinco rutas de entrada. Mantener el coste por frame acotado y no copiar datos de sesión para resolver préstamos.
- Separar arreglos de comportamiento de las extracciones e identificar el caso que los exige. Conservar combinaciones de features, rutas de error, formato de configuración y atajos. No relajar aserciones o aumentar esperas para conseguir verde.
- Devolver archivos nuevos/modificados/eliminados, motivos, comandos y resultado, riesgos y trabajo no hecho. No pegar prompts, texto de sesiones ni archivos de personas en informes.

## Revisión y entrega

1. Revisar `git status --short`, archivos nuevos, diff y `git diff --check`. Comparar origen/destino de movimientos; revisar a mano cambios semánticos, rutas negativas y límites. No fiarse de un diff que omite un archivo sin seguimiento. Rechazar cualquier cambio fuera de alcance.
2. Por unidad, comprobar formato y pruebas pertinentes con y sin `agent-ui`. En el corte final: `cargo fetch --locked` (sin red: `--offline --target x86_64-unknown-linux-gnu` con caché preparada), después `FLUX_OFFLINE=1 bash scripts/check.sh`. Si falta una dependencia, señalarla, no cambiar versiones. Ejecutar [P6](p6-validation.md) para GUI, agente y rendimiento. Separar binarios Release por variante. No medir durante una compilación.
3. Si algo falla, detener la integración, registrar escenario y enviar al worker la corrección específica. No revertir ni sobrescribir trabajo ajeno. Para una fase aprobada el revisor puede crear un punto de control **solo en staging**.
4. Comparar de nuevo los destinos con la referencia, también permisos, colisiones y eliminaciones. Aplicar solo el diff revisado y comprobado si las precondiciones siguen siendo válidas. Si hubo cambios concurrentes, parar en esos archivos y comunicarlo. Nunca `git clean`, restauración destructiva, merge automático ni commit en el proyecto principal sin permiso.
5. Registrar qué quedó integrado, cómo se verificó y qué falta en [roadmap](../roadmap.md) y [relevo](../../HANDOFF.md). Los resultados históricos no validan por sí mismos la nueva revisión.
