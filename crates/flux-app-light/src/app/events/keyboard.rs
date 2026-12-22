//! Teclado: el propietario decide el primer salto; dentro del terminal se
//! conserva el orden de gestos fijos, atajos configurados, scrollback,
//! repetición, cajón enfocado y teclas crudas.

use flux_workspace::Direction;
use winit::event::{ElementState, KeyEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::Key;
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use super::super::config::{FontZoom, font_zoom_key};
use super::InputOwner;
use crate::app::App;
use crate::palette::Command;
use crate::{config, input};

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn on_keyboard_input(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) {
        let key = &event.logical_key;
        let (state, repeat) = (event.state, event.repeat);
        let base_key = event.key_without_modifiers();
        let owner = self.input_state().owner();
        match owner {
            InputOwner::Settings => self.settings_key(key, &base_key, state, repeat),
            InputOwner::Composer => {
                #[cfg(feature = "agent-ui")]
                {
                    let toggle = self.shortcut_matches(
                        self.config.keybindings.agent,
                        key,
                        &base_key,
                        state,
                        repeat,
                    );
                    self.composer_key(key, state, repeat, toggle);
                }
            }
            InputOwner::Palette => {
                let toggle = self.shortcut_matches(
                    self.config.keybindings.command_palette,
                    key,
                    &base_key,
                    state,
                    repeat,
                );
                self.palette_key(event_loop, key, state, repeat, toggle);
            }
            InputOwner::Blocks => {
                let toggle = self.shortcut_matches(
                    self.config.keybindings.blocks,
                    key,
                    &base_key,
                    state,
                    repeat,
                );
                self.blocks_key(key, state, toggle);
            }
            InputOwner::Rename => self.rename_key(key, state),
            InputOwner::Search => {
                if self.shortcut_matches(
                    self.config.keybindings.search,
                    key,
                    &base_key,
                    state,
                    repeat,
                ) {
                    self.toggle_search();
                } else {
                    self.search_key(key, state);
                }
            }
            InputOwner::Drawer | InputOwner::Terminal => {
                self.shell_key(event_loop, event, &base_key, owner);
            }
        }
    }

    /// Compara un atajo configurado contra la tecla lógica y su variante sin
    /// modificadores (Wayland/X11 no siempre coinciden en mayúsculas/Shift).
    fn shortcut_matches(
        &self,
        shortcut: config::Shortcut,
        key: &Key,
        base_key: &Key,
        state: ElementState,
        repeat: bool,
    ) -> bool {
        let modifiers = self.modifiers;
        shortcut.matches(base_key, state, repeat, modifiers)
            || shortcut.matches(key, state, repeat, modifiers)
    }

    /// Teclado del terminal (y del cajón enfocado): los atajos globales se
    /// evalúan primero; con el cajón enfocado la entrada cruda no cae a la
    /// PTY.
    fn shell_key(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: &KeyEvent,
        base_key: &Key,
        owner: InputOwner,
    ) {
        if !owner.accepts_global_shortcuts() {
            return;
        }
        let key = &event.logical_key;
        let (state, repeat) = (event.state, event.repeat);
        // macOS: Cmd+Q sale de la aplicación (no hay NSMenu que lo capture).
        #[cfg(target_os = "macos")]
        if input::quit_shortcut(key, state, repeat, self.modifiers) {
            event_loop.exit();
            return;
        }
        if self.fixed_shortcuts(key, base_key, state, repeat)
            || self.configured_shortcuts(event_loop, key, base_key, state, repeat)
            || self.scrollback_shortcut(key, state, repeat)
        {
            return;
        }
        if repeat
            && state.is_pressed()
            && self
                .config
                .keybindings
                .captures_repeat(key, base_key, self.modifiers)
        {
            // No repetir acciones ni reenviar la tecla remapeada a la PTY.
            return;
        }
        if owner == InputOwner::Drawer {
            // Con el cajón enfocado ninguna tecla cruda cae a la PTY: la
            // navegación se consume y el resto se ignora (texto y pegado
            // incluidos).
            if self.drawer_nav_key(key, state, repeat) {
                self.request_redraw();
            }
            return;
        }
        if owner.accepts_terminal_input() {
            self.send_raw_key(event);
        }
    }

    /// Gestos fijos anteriores a los atajos configurables (copiar/pegar,
    /// ajustes, pestañas, foco de paneles y zoom de fuente).
    fn fixed_shortcuts(
        &mut self,
        key: &Key,
        base_key: &Key,
        state: ElementState,
        repeat: bool,
    ) -> bool {
        let modifiers = self.modifiers;
        if input::copy_shortcut(key, state, repeat, modifiers) {
            self.request_copy();
            return true;
        }
        if input::paste_shortcut(key, state, repeat, modifiers) {
            self.request_paste();
            return true;
        }
        if input::settings_shortcut(key, state, repeat, modifiers) {
            self.open_settings();
            return true;
        }
        if input::move_tab_left_shortcut(key, state, repeat, modifiers) {
            self.move_active_tab(false);
            return true;
        }
        if input::move_tab_right_shortcut(key, state, repeat, modifiers) {
            self.move_active_tab(true);
            return true;
        }
        if input::prev_tab_shortcut(key, state, repeat, modifiers) {
            self.cycle_tabs(false);
            return true;
        }
        if input::next_tab_shortcut(key, state, repeat, modifiers) {
            self.cycle_tabs(true);
            return true;
        }
        if input::focus_prev_panel_shortcut(key, state, repeat, modifiers) {
            self.cycle_panel(false);
            return true;
        }
        if input::focus_next_panel_shortcut(key, state, repeat, modifiers) {
            self.cycle_panel(true);
            return true;
        }
        if let Some(zoom) = (!self.input.ime_preedit())
            .then(|| font_zoom_key(key, base_key, state, modifiers))
            .flatten()
        {
            self.set_font_size(match zoom {
                FontZoom::Delta(step) => self.typography.font_size() + step,
                FontZoom::Reset => self.config.font_size,
            });
            return true;
        }
        false
    }

    /// Atajos configurables (`keybindings`), en el mismo orden que el menú de
    /// la paleta y respetando `agent-ui` solo cuando la feature existe.
    fn configured_shortcuts(
        &mut self,
        event_loop: &ActiveEventLoop,
        key: &Key,
        base_key: &Key,
        state: ElementState,
        repeat: bool,
    ) -> bool {
        let keys = &self.config.keybindings;
        if self.shortcut_matches(keys.blocks, key, base_key, state, repeat) {
            self.toggle_blocks();
            return true;
        }
        if self.shortcut_matches(keys.command_palette, key, base_key, state, repeat) {
            self.open_palette();
            return true;
        }
        if self.shortcut_matches(keys.search, key, base_key, state, repeat) {
            self.toggle_search();
            return true;
        }
        if self.shortcut_matches(keys.zoom_pane, key, base_key, state, repeat) {
            self.toggle_zoom();
            return true;
        }
        if self.shortcut_matches(keys.rename_tab, key, base_key, state, repeat) {
            self.begin_rename();
            return true;
        }
        if self.shortcut_matches(keys.split_right, key, base_key, state, repeat) {
            self.split(Direction::Horizontal);
            return true;
        }
        if self.shortcut_matches(keys.split_down, key, base_key, state, repeat) {
            self.split(Direction::Vertical);
            return true;
        }
        if self.shortcut_matches(keys.close_pane, key, base_key, state, repeat) {
            self.close_panel(event_loop);
            return true;
        }
        if self.shortcut_matches(keys.new_tab, key, base_key, state, repeat) {
            self.new_tab();
            return true;
        }
        if self.shortcut_matches(keys.close_tab, key, base_key, state, repeat) {
            self.close_active_tab(event_loop);
            return true;
        }
        if self.shortcut_matches(keys.refresh_drawer, key, base_key, state, repeat) {
            self.run_command(Command::RefreshDrawer, event_loop);
            return true;
        }
        #[cfg(feature = "agent-ui")]
        if self.shortcut_matches(keys.agent, key, base_key, state, repeat) {
            self.run_command(Command::OpenComposer, event_loop);
            return true;
        }
        if self.shortcut_matches(keys.reload_config, key, base_key, state, repeat) {
            self.reload_config();
            return true;
        }
        if self.shortcut_matches(keys.toggle_drawer, key, base_key, state, repeat) {
            self.run_command(Command::ToggleDrawer, event_loop);
            return true;
        }
        false
    }

    /// Scrollback por teclado solo en pantalla normal y sin mouse reporting;
    /// si el gesto no aplica, la tecla sigue su curso normal.
    fn scrollback_shortcut(&mut self, key: &Key, state: ElementState, repeat: bool) -> bool {
        let Some(gesture) = (!self.input.ime_preedit())
            .then(|| input::scrollback_gesture(key, state, repeat, self.modifiers))
            .flatten()
        else {
            return false;
        };
        let Some(sid) = self.focused_input() else {
            return false;
        };
        let Some(proc) = self.tabs.session(sid) else {
            return false;
        };
        let mode = proc.handle.mode();
        if mode.alt_screen || mode.mouse_tracking {
            return false;
        }
        self.scrollback_key(sid, gesture);
        true
    }

    /// Tecla cruda a la PTY visible: un error de escritura (loop muerto) no
    /// es ciclo de vida y se ignora.
    fn send_raw_key(&self, event: &KeyEvent) {
        if self.input.ime_preedit() && matches!(&event.logical_key, Key::Character(_)) {
            return;
        }
        let Some(sid) = self.focused_input() else {
            return;
        };
        let Some(proc) = self.tabs.session(sid) else {
            return;
        };
        if let Some(bytes) =
            input::keystroke_to_bytes(event, self.modifiers, || proc.handle.mode().app_cursor)
        {
            let _ = proc.handle.write_input(&bytes);
        }
    }
}
