# ADR 0001 — Stack de terminal Linux de Flux

- Estado: aceptado (baseline GPUI; candidato ligero opt-in, sin promover).
- Fecha: 2026-12-12.

## Decisión

1. **Núcleo**: una sola PTY con `alacritty_terminal` =0.26.0
   (`crates/flux-terminal`), sin backend alternativo. Grid VT, scrollback
   acotado, snapshots por celda y eventos (`Wakeup`, `ChildExit`) viven ahí.
2. **Frontend baseline**: GPUI =0.3.0 (`crates/flux-app`, Wayland/X11).
   Sigue siendo el ejecutable por defecto (`cargo run --locked -p flux-app`).
3. **Candidato ligero opt-in**: `crates/flux-app-light` (winit =0.30.13 +
   softbuffer =0.4.8 + cosmic-text =0.19.0) sobre el mismo núcleo. Se ejecuta
   solo de forma explícita: `cargo run --locked -p flux-app-light`. No se
   promociona a frontend por defecto ni sustituye a GPUI.

## Evidencia (y sus límites)

- Las mediciones previas de RSS/PSS (GPUI ~150 MiB, candidato ~17 MiB, etc.)
  se tomaron en condiciones distintas y **no son extrapolables** entre
  builds ni entre entornos; sirven como orden de magnitud, no como
  presupuesto.
- Ambas ventanas (GPUI y candidata) pasan pruebas básicas interactivas
  **anidadas en Wayland y XWayland** en Arch (entrada, espacios/Unicode,
  resize con `stty size`, Ctrl+C, cierre sin shell hija huérfana).
- **Ubuntu y Xorg independiente no se han probado.** No se afirma
  compatibilidad fuera de esas condiciones.

## Pendientes que no cierra este ADR

Render fiel (estilos ANSI, CJK, cursor), selección/clipboard y
compatibilidad VT completa (p. ej. DSR/DA con presupuesto de bytes
confirmado por escrituras reales). Ver `docs/roadmap.md`.