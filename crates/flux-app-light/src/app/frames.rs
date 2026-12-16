//! Presentación de frames: preparación, capas y publicación.

use std::borrow::Cow;
use std::path::Path;

mod layers;
mod prepare;
mod present;
#[cfg(test)]
mod tests;

impl<D: winit::raw_window_handle::HasDisplayHandle> super::App<D> {
    /// Pinta el frame actual: planifica datos/geometría y publica las capas.
    pub(super) fn render_frame(&mut self) {
        let Some(plan) = self.prepare_frame() else {
            return;
        };
        self.present_frame(plan);
    }
}

fn short_cwd(cwd: &Path) -> Cow<'_, str> {
    cwd.file_name().unwrap_or(cwd.as_os_str()).to_string_lossy()
}
