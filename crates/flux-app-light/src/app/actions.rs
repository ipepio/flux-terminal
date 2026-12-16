//! Acciones de la paleta y teclado del cajón: despacho de comandos,
//! activación de la paleta y navegación/filtro del cajón enfocado.

use flux_workspace::Direction;
use winit::event::ElementState;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState};

use crate::input;
use crate::palette::{Command, PaletteAction};

#[cfg(feature = "agent-ui")]
use crate::composer;

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Ejecuta la acción de la paleta seleccionada (Enter o clic): comandos,
    /// utilidades o apertura confinada de un archivo por ruta relativa.
    pub(super) fn palette_activate(&mut self, event_loop: &ActiveEventLoop) {
        let Some(action) = self.palette.selected_action() else {
            return;
        };
        #[cfg(feature = "agent-ui")]
        if matches!(action, PaletteAction::Command(Command::OpenComposer)) {
            self.palette.close();
            // OpenComposer extrae el texto antes de resetear la selección.
            self.run_command(Command::OpenComposer, event_loop);
            return;
        }
        self.close_palette();
        match action {
            PaletteAction::Command(command) => self.run_command(command, event_loop),
            PaletteAction::CycleTheme => self.cycle_theme(),
            PaletteAction::OpenSettings => self.open_settings(),
            PaletteAction::ReloadConfig => self.reload_config(),
            PaletteAction::ZoomIn => self.set_font_size(self.typography.font_size() + 1.0),
            PaletteAction::ZoomOut => self.set_font_size(self.typography.font_size() - 1.0),
            PaletteAction::ZoomReset => self.set_font_size(self.config.font_size),
            PaletteAction::OpenFile(rel_path) => {
                // Apertura segura por ruta relativa confinada: funciona
                // siempre aunque los índices del árbol hayan cambiado.
                if self.drawer.open_file_by_path(&rel_path) {
                    self.drawer.pump(&mut self.drawer_tx);
                }
            }
        }
    }

    pub(super) fn plain_text<'a>(&self, key: &'a Key) -> Option<&'a str> {
        if self.input.ime_preedit()
            || self
                .modifiers
                .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER)
        {
            return None;
        }
        match key {
            Key::Named(winit::keyboard::NamedKey::Space) => Some(" "),
            Key::Character(text) => Some(text.as_str()),
            _ => None,
        }
    }

    pub(super) fn run_command(&mut self, command: Command, event_loop: &ActiveEventLoop) {
        match command {
            Command::NewTab => self.new_tab(),
            Command::SplitRight => self.split(Direction::Horizontal),
            Command::SplitDown => self.split(Direction::Vertical),
            Command::ToggleZoom => self.toggle_zoom(),
            Command::RenameTab => self.begin_rename(),
            Command::ClosePane => self.close_panel(event_loop),
            Command::CloseTab => self.close_active_tab(event_loop),
            Command::SearchScrollback => self.toggle_search(),
            Command::ToggleBlocks => self.toggle_blocks(),
            Command::RefreshDrawer => {
                if self.drawer.open() {
                    self.drawer.refresh();
                    self.drawer.pump(&mut self.drawer_tx);
                    self.request_redraw();
                }
            }
            Command::ToggleDrawer => {
                let was_open = self.drawer.open();
                if self.drawer.toggle() {
                    self.reset_input_context();
                    if was_open != self.drawer.open() {
                        self.input.drag.set_dragging_drawer(false);
                        self.reflow_grid();
                    }
                    self.request_redraw();
                }
            }
            #[cfg(feature = "agent-ui")]
            Command::OpenComposer => {
                let selected_text = self
                    .input
                    .selection
                    .frozen_text()
                    .map(str::to_owned)
                    .or_else(|| {
                        let (sid, range) = self.input.selection.captured_range()?;
                        self.panels.extract_selection(sid, &range)
                    });
                let had_selection = selected_text
                    .as_ref()
                    .is_some_and(|text| !text.trim().is_empty());
                self.input.reset_input_keeping_selection();
                self.drawer.unfocus();
                let config = composer::AgentConfig::from_env_with_defaults(
                    self.config.agent_endpoint.as_deref(),
                    self.config.agent_model.as_deref(),
                );
                self.composer.open_with_selection(&config, selected_text);
                if had_selection {
                    self.show_toast("Selection captured · Ctrl+I attaches it");
                }
                self.request_redraw();
            }
        }
    }

    /// Teclas de navegación del cajón: solo se consumen con el cajón
    /// explícitamente enfocado; Escape devuelve el foco al terminal.
    pub(super) fn drawer_nav_key(&mut self, key: &Key, state: ElementState, repeat: bool) -> bool {
        if input::drawer_escape(key, state, repeat) {
            if !self.drawer.clear_filter() && self.drawer.escape() {
                self.reset_input_context();
            }
            return true;
        }
        if self.drawer.filter_active() && state.is_pressed() {
            if self.input.ime_preedit() {
                return false;
            }
            if matches!(key, Key::Named(winit::keyboard::NamedKey::Backspace)) {
                return self.drawer.filter_backspace();
            }
            if let Some(text) = self.plain_text(key) {
                return self.drawer.filter_push(text);
            }
        } else if state.is_pressed() && self.plain_text(key) == Some("/") {
            self.drawer.start_filter();
            return true;
        }
        if input::drawer_up(key, state, repeat) {
            self.drawer.nav_up();
            return true;
        }
        if input::drawer_down(key, state, repeat) {
            self.drawer.nav_down();
            return true;
        }
        if input::drawer_right(key, state, repeat) {
            self.drawer.nav_right();
            self.drawer.pump(&mut self.drawer_tx);
            return true;
        }
        if input::drawer_left(key, state, repeat) {
            self.drawer.nav_parent();
            self.drawer.pump(&mut self.drawer_tx);
            return true;
        }
        if input::drawer_enter(key, state, repeat) {
            self.drawer.activate_cursor();
            self.drawer.pump(&mut self.drawer_tx);
            return true;
        }
        if input::drawer_parent(key, state, repeat) {
            self.drawer.nav_parent();
            self.drawer.pump(&mut self.drawer_tx);
            return true;
        }
        false
    }
}
