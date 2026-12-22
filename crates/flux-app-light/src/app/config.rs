//! Configuración en caliente y tema: recarga, vista previa de Ajustes,
//! escala DPI/fuente, paleta de la VT y zoom de fuente.

use flux_terminal::shell_from_env;
use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState};

use crate::{config, theme};

use super::App;

#[derive(Debug, PartialEq)]
pub(super) enum FontZoom {
    Delta(f32),
    Reset,
}

pub(super) fn font_zoom_key(
    key: &Key,
    base: &Key,
    state: ElementState,
    modifiers: ModifiersState,
) -> Option<FontZoom> {
    if !state.is_pressed() || !crate::input::ui_only(modifiers) {
        return None;
    }
    if matches!(key, Key::Character(ch) if ch == "+") {
        return Some(FontZoom::Delta(1.0));
    }
    #[cfg(not(target_os = "macos"))]
    if modifiers.shift_key() {
        return None;
    }
    match base {
        Key::Character(ch) if matches!(ch.as_str(), "=" | "+") => Some(FontZoom::Delta(1.0)),
        Key::Character(ch) if ch == "-" => Some(FontZoom::Delta(-1.0)),
        Key::Character(ch) if ch == "0" => Some(FontZoom::Reset),
        _ => None,
    }
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Recalcula métricas y buffer para el nuevo factor de escala DPI.
    pub(super) fn apply_scale(&mut self, scale_factor: f64) {
        self.reset_input_context();
        let scale_changed = self.typography.apply_scale(scale_factor, &self.config);
        if scale_changed {
            // Cambió el espacio físico de coordenadas; el puntero anterior
            // puede no ser válido hasta el próximo CursorMoved. Un simple
            // cambio de fuente/tema conserva el último puntero para que un
            // clic en la misma posición no se pierda.
            self.input.mouse.set_pointer(None);
        }
        #[cfg(feature = "agent-ui")]
        self.composer.invalidate_layout();
    }

    pub(super) fn set_font_size(&mut self, size: f32) {
        if self.typography.set_font_size(size) {
            self.apply_scale(self.typography.scale_factor());
            self.reflow_grid();
            self.request_redraw();
        }
    }

    pub(super) fn reload_config(&mut self) {
        let path = self
            .config_path
            .clone()
            .or_else(config::default_config_path);
        let Some(path) = path else {
            self.show_toast("Configuración: sin ruta de configuración");
            return;
        };
        let config = match config::load(&path) {
            Ok(config) => config,
            Err(err) => {
                eprintln!("config: reload ignored: {err}");
                self.show_toast(&format!("Configuración: {err}"));
                return;
            }
        };
        self.apply_config_values(config);
        self.show_toast("Configuración recargada");
    }

    /// Aplica una configuración completa en caliente (tema, métricas, UI,
    /// drawer y shell para sesiones nuevas) sin tocar el archivo en disco.
    pub(super) fn apply_config_values(&mut self, config: config::AppConfig) {
        let drawer_open_changed = config.ui.drawer_open != self.config.ui.drawer_open;
        // Conserva el estado runtime del cajón (abierto a mano, ancho
        // arrastrado) salvo que la configuración cambie explícitamente
        // `drawer_open` en una recarga.
        let runtime_open = self.drawer.open();
        let runtime_width = self.drawer.width_px();
        self.shell = config.shell.clone().unwrap_or_else(shell_from_env);
        self.typography.adopt_font_size(config.font_size);
        self.input.drag.set_dragging_drawer(false);
        if drawer_open_changed {
            self.drawer
                .configure(config.ui.drawer_open, config.ui.drawer_width);
        } else {
            self.drawer.configure(runtime_open, runtime_width);
        }
        self.drawer.pump(&mut self.drawer_tx);
        self.config = config;
        self.apply_terminal_palette();
        self.apply_scale(self.typography.scale_factor());
        self.reflow_grid();
        self.request_redraw();
    }

    /// Vista previa en vivo del borrador de Settings: si el valor validado
    /// cambió respecto a la configuración activa, la aplica ya.
    pub(super) fn apply_settings_preview(&mut self) {
        if !self.settings.is_open() {
            return;
        }
        let config = match self.settings.validated_config() {
            Ok(config) => config,
            Err(_) => self.settings.draft().clone(),
        };
        if config != self.config {
            self.apply_config_values(config);
        }
    }

    pub(super) fn cycle_theme(&mut self) {
        let names = theme::Theme::preset_names();
        let index = names
            .iter()
            .position(|name| *name == self.config.theme_preset)
            .unwrap_or(0);
        let next = names[(index + 1) % names.len()];
        if let Some(theme) = theme::Theme::from_preset(next) {
            self.config.theme_preset = next.into();
            self.config.theme = theme;
            self.apply_terminal_palette();
            self.request_redraw();
            self.show_toast(&format!("Tema: {next}"));
        }
    }

    pub(super) fn terminal_palette(&self) -> flux_terminal::TerminalPalette {
        let theme = &self.config.theme;
        let rgb = |color: cosmic_text::Color| [color.r(), color.g(), color.b()];
        flux_terminal::TerminalPalette {
            foreground: rgb(theme.text),
            background: rgb(theme.bg),
            cursor: rgb(theme.accent),
            colors: std::array::from_fn(|index| rgb(theme.ansi16[index])),
        }
    }

    pub(super) fn apply_terminal_palette(&self) {
        self.tabs.set_palette(self.terminal_palette());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_zoom_shortcuts_do_not_capture_raw_keys_or_modified_variants() {
        let key = |value: &str| Key::Character(value.into());
        let pressed = ElementState::Pressed;
        let ctrl = crate::input::ui_primary();
        let shift = ModifiersState::SHIFT;
        assert_eq!(
            font_zoom_key(&key("="), &key("="), pressed, ctrl),
            Some(FontZoom::Delta(1.0))
        );
        assert_eq!(
            font_zoom_key(&key("+"), &key("="), pressed, ctrl | shift),
            Some(FontZoom::Delta(1.0))
        );
        assert_eq!(
            font_zoom_key(&key("-"), &key("-"), pressed, ctrl),
            Some(FontZoom::Delta(-1.0))
        );
        assert_eq!(
            font_zoom_key(&key("0"), &key("0"), pressed, ctrl),
            Some(FontZoom::Reset)
        );
        assert_eq!(
            font_zoom_key(&key("="), &key("="), pressed, ModifiersState::empty()),
            None
        );
        assert_eq!(
            font_zoom_key(&key("0"), &key("0"), pressed, ctrl | ModifiersState::ALT),
            None
        );
        assert_eq!(
            font_zoom_key(&key("-"), &key("-"), ElementState::Released, ctrl),
            None
        );
    }

    #[test]
    fn font_zoom_ignora_release_y_modificadores_extra() {
        let key = |value: &str| Key::Character(value.into());
        let pressed = ElementState::Pressed;
        let ctrl = crate::input::ui_primary();
        assert_eq!(
            font_zoom_key(
                &key("="),
                &key("="),
                pressed,
                ctrl | if cfg!(target_os = "macos") {
                    ModifiersState::CONTROL
                } else {
                    ModifiersState::SUPER
                }
            ),
            None
        );
        // En Linux Ctrl+Shift+= no es zoom (Shift es de los gestos de UI);
        // en macOS Cmd+Shift+= sí lo es (Shift no distingue gestos).
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            font_zoom_key(&key("="), &key("="), pressed, ctrl | ModifiersState::SHIFT),
            None
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            font_zoom_key(&key("="), &key("="), pressed, ctrl | ModifiersState::SHIFT),
            Some(FontZoom::Delta(1.0))
        );
        assert_eq!(
            font_zoom_key(&key("+"), &key("="), pressed, ctrl | ModifiersState::ALT),
            None
        );
        assert_eq!(
            font_zoom_key(&key("="), &key("="), ElementState::Released, ctrl),
            None
        );
    }
}
