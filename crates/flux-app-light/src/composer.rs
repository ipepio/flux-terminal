//! Flux P5.2: compositor de texto **solo de agente**, opt-in (`agent-ui`).
//!
//! - La captura es explícita: `Ctrl+Shift+A` abre el compositor; el literal
//!   `agent >` sólo vive como etiqueta de este compositor. El stream de la
//!   terminal (raw/TUI/SSH) nunca se inspecciona para reconocer prefijos.
//! - Borrador y preview acotados y pequeños (4 líneas × 64 columnas): si el
//!   preview medido (filas y columnas) no cabe en el viewport, aprobar queda
//!   deshabilitado.
//! - Armado/preview y envío son actos separados: `Ctrl+Enter` sólo aprueba
//!   desde `Preview` tras ver el preview literal (destino canónico, modelo y
//!   texto exacto). No hay atajo global que ejecute nada.
//! - `Esc` cancela/cierra; perder foco invalida la aprobación en curso.
//! - La UI es la única dueña de `flux_agent::Running`: drena texto con
//!   `try_recv_text` ante cada despertar y toma el resultado definitivo una
//!   sola vez; `cancel` o `Drop` piden cancelación. No hay hilos relay,
//!   timers ni polling en este módulo.
//! - Cada pedido aprobado lleva un `request_id` monótono: los eventos
//!   tardíos de una sesión cerrada no afectan a una sesión nueva.
//! - Nada se envía a la PTY desde el compositor: no escribe comandos normales.
//!
//! Módulos: [`draft`] (borrador acotado), [`model`] (fases, adjunto,
//! aprobación medida y respuesta), [`geometry`] (layout y hit-testing) y
//! [`view`] (pintado con las primitivas compartidas).

mod draft;
mod geometry;
mod model;
mod view;

#[cfg(test)]
mod tests;

pub use geometry::{ComposerHit, composer_rect_in};
pub use model::{AgentConfig, Composer, Phase};
pub use view::render;
