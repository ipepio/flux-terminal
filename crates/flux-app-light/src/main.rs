//! Flux · P1.3 — candidato de UI ligero opt-in (winit + softbuffer +
//! cosmic-text) sobre el núcleo `flux-terminal` del workspace (Wayland y
//! X11). NO es el frontend principal: `flux-app` (GPUI) sigue intacto.
//!
//! Arranque mínimo: el estado y el ciclo de vida viven en [`app`], con
//! módulos privados por responsabilidad (configuración/acciones, geometría,
//! frames, paneles, overlays, ratón, scroll y enrutado de entrada).
//!
//! Renderer VT por celdas ([`renderer::render_snapshot_in_rect`]): cada celda
//! del `VisibleSnapshot` se pinta en su posición fija con su fg/bg (ANSI
//! 16/256 y RGB), inverse/hidden, bold/dim/italic/underline/strikeout y
//! cursor visible. Las líneas entregadas por la VT no se envuelven ni
//! realinean.
//!
//! Redraw solo por eventos: los Wakeups se coalescen con un
//! `Arc<AtomicBool>` + proxy; un snapshot por frame, no por Wakeup. Sin
//! polling.
//!
//! Selección visual y portapapeles de texto con `Ctrl+Shift+C/V`, sin
//! acceso implícito por OSC. Pestañas reales (`Ctrl+Shift+T` nueva,
//! `Ctrl+PageUp/PageDown` anterior/siguiente, `Ctrl+Shift+W` cierra la
//! activa; la última sale limpiamente) con una PTY por `SessionId` y el
//! `flux_workspace::Workspace` como fuente única de IDs/foco; el título de
//! la ventana informa índice/total. Convenciones ANSI aproximadas y no
//! implementadas: ver [`renderer`].

mod app;
mod blocks;
mod chrome;
mod clipboard;
#[cfg(feature = "agent-ui")]
mod composer;
mod config;
mod drawer;
mod icons;
mod input;
mod layout_file;
mod mouse;
mod painter;
mod palette;
mod panes;
mod renderer;
mod scrollbar;
mod search;
mod selection;
mod settings;
mod syntax;
mod tabs;
mod theme;

use std::process::ExitCode;

fn main() -> ExitCode {
    app::run()
}
