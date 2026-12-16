//! Modal de configuración: tema, terminal, interfaz, agente y atajos.
//! Edita un borrador clonado de `AppConfig`; nada se escribe ni aplica hasta
//! pulsar Guardar (Ctrl+S o botón), de forma atómica y sin secretos.
//!
//! Módulos: [`model`] (secciones, campos y borrador), [`keys`] (captura de
//! atajos, edición y navegación), [`geometry`] (overlay, bandas y hit-testing)
//! y [`view`] (pintado con las primitivas compartidas).

mod geometry;
mod keys;
mod model;
mod view;

#[cfg(test)]
mod tests;

pub use geometry::{SettingsHit, overlay_rect};
pub use keys::SettingsKeyOutcome;
pub use model::SettingsState;
pub use view::render;
