//! Geometría, hit-test y pintado del chrome nativo en píxeles físicos (U2):
//! tabbar con cerrar/`+`/paleta/ajustes, crumbbar, tarjetas de panel con
//! botones y statusbar, más el toast flotante. Las bandas son independientes
//! y las controla [`crate::config::UiConfig`]; el hit-test comparte la
//! geometría exacta del pintado.
//!
//! `geometry` concentra layout, rectángulos y aciertos; `view` pinta las
//! bandas sobre el pintor compartido.

use std::time::Duration;

mod geometry;
#[cfg(test)]
mod tests;
mod view;

pub const TABBAR_HEIGHT_LOGICAL: f64 = 42.0;
pub const CRUMBBAR_HEIGHT_LOGICAL: f64 = 28.0;
pub const STATUSBAR_HEIGHT_LOGICAL: f64 = 24.0;
pub const PANE_HEADER_HEIGHT_LOGICAL: f64 = 28.0;

/// Botón icono de la cabecera de panel (split der / split abajo / cerrar).
pub const PANE_HEADER_BTN: i32 = 26;

/// Duración del toast y límites de su texto (saneado y acotado).
pub const TOAST_DURATION: Duration = Duration::from_millis(2200);
pub const TOAST_MAX_CHARS: usize = 96;

pub use geometry::{
    ChromeLayout, PaneHeaderHit, TabHit, Toast, compute_layout_with, drawer_button,
    pane_header_hit, tab_rect, toast_rect,
};
#[cfg(test)]
pub use geometry::{compute_layout, tabbar_hit};
pub use view::{
    StatusInfo, TabItem, render_crumbbar, render_inline_prompt, render_pane_header,
    render_statusbar, render_tabbar, render_toast,
};
