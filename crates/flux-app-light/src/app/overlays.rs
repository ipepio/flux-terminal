//! Interacción con overlays y modales: bloques OSC, Ajustes con vista
//! previa/guardado, paleta unificada y compositor del agente (`agent-ui`).
//! Cada apertura invalida la entrada y los arrastres de puntero subyacentes
//! según su política explícita.

use winit::event::ElementState;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};

use crate::{blocks, config, palette, settings};

#[cfg(feature = "agent-ui")]
use crate::composer;

use super::App;

#[cfg(feature = "agent-ui")]
impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Teclas consumidas por el compositor abierto (captura explícita: nada
    /// crudo va a la PTY y el stream VT nunca se inspecciona). Sólo `Draft`
    /// edita el borrador; en otras fases el resto de teclas se consume sin
    /// efecto.
    pub(super) fn composer_key(
        &mut self,
        key: &Key,
        state: ElementState,
        repeat: bool,
        toggle: bool,
    ) {
        // Sólo eventos presionados: los releases no producen bytes ni
        // duplican caracteres (ni Home/End dos veces).
        if state != ElementState::Pressed {
            return;
        }
        if self.composer_key_consumed(key, state, repeat, toggle) {
            self.request_redraw();
        }
    }

    /// Aplica la tecla al compositor y devuelve si hay que repintar. El
    /// resto de teclas en otras fases se consume sin editar el borrador ni
    /// ir a la PTY.
    fn composer_key_consumed(
        &mut self,
        key: &Key,
        state: ElementState,
        repeat: bool,
        toggle: bool,
    ) -> bool {
        if !self.input.ime_preedit()
            && crate::input::composer_send_shortcut(key, state, repeat, self.modifiers)
        {
            self.composer_approve();
            return true;
        }
        if matches!(key, Key::Named(NamedKey::Escape)) && !repeat {
            self.composer.escape();
            return true;
        }
        if toggle {
            self.composer.close();
            return true;
        }
        self.composer.phase() == composer::Phase::Draft
            && !self.input.ime_preedit()
            && self.composer_draft_key(key, repeat)
    }

    /// Edición del borrador en fase `Draft`: Ctrl+I adjunta y el resto de
    /// teclas edita el texto sin enviarlo a la PTY.
    fn composer_draft_key(&mut self, key: &Key, repeat: bool) -> bool {
        // Enter y Space sin Ctrl/Alt: salto de línea y espacio literal.
        let plain = !self.modifiers.control_key() && !self.modifiers.alt_key();
        if !repeat
            && self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && !self.modifiers.shift_key()
            && !self.modifiers.super_key()
            && matches!(key, Key::Character(ch) if ch.eq_ignore_ascii_case("i"))
        {
            return self.composer.toggle_attachment();
        }
        match key {
            Key::Named(NamedKey::Enter) if plain => {
                self.composer.draft_mut().insert_newline();
            }
            Key::Named(NamedKey::Space) if plain => {
                self.composer.draft_mut().insert_str(" ");
            }
            Key::Named(NamedKey::Backspace) => {
                self.composer.draft_mut().backspace();
            }
            Key::Named(NamedKey::Delete) => {
                self.composer.draft_mut().delete();
            }
            Key::Named(NamedKey::Home) => {
                self.composer.draft_mut().home();
            }
            Key::Named(NamedKey::End) => {
                self.composer.draft_mut().end();
            }
            Key::Named(NamedKey::ArrowLeft) => {
                self.composer.draft_mut().left();
            }
            Key::Named(NamedKey::ArrowRight) => {
                self.composer.draft_mut().right();
            }
            Key::Character(ch)
                if !self.modifiers.control_key()
                    && !self.modifiers.alt_key()
                    && !self.modifiers.super_key() =>
            {
                self.composer.draft_mut().insert_str(ch);
            }
            _ => return false,
        }
        true
    }

    /// Aprueba sólo desde Preview con el preview medido que cabe: el envío
    /// consume el draft exacto y entrega `Running` a la UI (única dueña).
    fn composer_approve(&mut self) {
        // Desde Draft: arma el pending con el draft exacto y el config
        // explícito (el provider valida el endpoint; la UI no lee tokens).
        if self.composer.phase() == composer::Phase::Draft {
            let Some(config) = self.composer.config().cloned() else {
                return;
            };
            if !config.is_configured() {
                *self.composer.config_error_mut() = Some(String::from(
                    "FLUX_AGENT_ENDPOINT y FLUX_AGENT_MODEL son requeridos",
                ));
            } else {
                let text = self.composer.effective_message();
                match flux_agent::Provider::new(&config.endpoint, &config.model, None)
                    .and_then(|provider| provider.prepare(text))
                {
                    Ok(pending) => {
                        self.composer.arm(pending);
                    }
                    Err(err) => {
                        *self.composer.config_error_mut() = Some(err.to_string());
                    }
                }
            }
            self.request_redraw();
            return;
        }
        // El id monótono de la cola identifica los eventos de este pedido.
        let Some((req_id, pending)) = self.composer.begin_approval() else {
            return;
        };
        let proxy = self.agent_proxy.clone();
        match pending.approve_with_notifier(move |event| {
            let _ = proxy.send_event(super::UiEvent::AgentNotify(req_id, event));
        }) {
            Ok(running) => {
                self.composer.start_streaming(running);
            }
            Err(err) => {
                // No quedarse en Preview sin pending: volver a Draft.
                self.composer.fail_approval(err.to_string());
            }
        }
        self.request_redraw();
    }

    /// Clics de ratón en la banda del compositor: cada hit mapea a la misma
    /// acción que su atajo de teclado equivalente (sin capacidad nueva ni de
    /// red ni de PTY). `ArmPreview` (Draft) arma el preview; `Approve`
    /// (Preview) aprueba; `composer_approve` ramifica por fase.
    pub(super) fn composer_click(&mut self, hit: composer::ComposerHit) {
        match hit {
            composer::ComposerHit::ToggleAttach => {
                self.composer.toggle_attachment();
            }
            composer::ComposerHit::ArmPreview | composer::ComposerHit::Approve => {
                self.composer_approve();
            }
            composer::ComposerHit::BackOrCancel => {
                self.composer.escape();
            }
            composer::ComposerHit::CopyReply => {
                if let Some(text) = self.composer.reply_for_copy() {
                    self.send_clip(crate::clipboard::ClipCmd::Copy(text));
                    self.show_toast("Copiado al portapapeles");
                }
            }
            composer::ComposerHit::ResetDraft => {
                self.composer.reset_draft();
            }
            composer::ComposerHit::Close => {
                self.composer.close();
            }
        }
        self.request_redraw();
    }
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn toggle_blocks(&mut self) {
        if !self.blocks.is_open() {
            if self.blocks_rect().is_none() {
                return;
            }
            if self.renaming_tab.is_some() {
                self.finish_rename(false);
            }
            if self.search.is_open() {
                self.toggle_search();
            }
        }
        self.reset_input_context();
        self.input.drag.clear();
        self.drawer.unfocus();
        self.blocks.toggle();
        self.request_redraw();
    }

    pub(super) fn blocks_key(&mut self, key: &Key, state: ElementState, toggle: bool) {
        if !state.is_pressed() {
            return;
        }
        if toggle || matches!(key, Key::Named(NamedKey::Escape)) {
            self.toggle_blocks();
            return;
        }
        match key {
            Key::Named(NamedKey::ArrowUp) => self.blocks.scroll_up(),
            Key::Named(NamedKey::ArrowDown) if self.shell_metadata => {
                let total = self
                    .tabs
                    .visible()
                    .and_then(|sid| self.tabs.session(sid))
                    .and_then(|proc| proc.handle.shell_snapshot())
                    .map_or(0, |snap| snap.recent.len());
                let visible = self.blocks_rect().map_or(0, |rect| {
                    blocks::visible_rows(rect, self.typography.metrics.cell_height.max(1.0) as i32)
                });
                self.blocks.scroll_down(total, visible);
            }
            _ => return,
        }
        self.request_redraw();
    }

    pub(super) fn open_settings(&mut self) {
        if self.settings_rect().is_none() {
            return;
        }
        #[cfg(feature = "agent-ui")]
        if self.composer.phase() != composer::Phase::Closed {
            return;
        }
        if self.renaming_tab.is_some() {
            self.finish_rename(false);
        }
        if self.search.is_open() {
            self.toggle_search();
        }
        self.palette.close();
        if self.blocks.is_open() {
            self.toggle_blocks();
        }
        self.reset_input_context();
        self.input.drag.clear();
        self.drawer.unfocus();
        self.settings.open(&self.config);
        self.request_redraw();
    }

    pub(super) fn close_settings(&mut self) {
        if self.settings.is_open() {
            let original = self.settings.original().clone();
            self.settings.close();
            if self.config != original {
                self.apply_config_values(original);
            }
            self.reset_input_context();
            self.request_redraw();
        }
    }

    pub(super) fn settings_key(
        &mut self,
        key: &Key,
        base_key: &Key,
        state: ElementState,
        repeat: bool,
    ) {
        match self
            .settings
            .handle_key(key, base_key, state, repeat, self.modifiers)
        {
            settings::SettingsKeyOutcome::Save => self.settings_save(),
            settings::SettingsKeyOutcome::Close => self.close_settings(),
            settings::SettingsKeyOutcome::Changed => {
                self.apply_settings_preview();
                self.request_redraw();
            }
            settings::SettingsKeyOutcome::Unchanged => {}
        }
    }

    pub(super) fn settings_save(&mut self) {
        let path = self
            .config_path
            .clone()
            .or_else(config::default_config_path);
        let Some(path) = path else {
            self.settings
                .set_error("No configuration path available (set XDG_CONFIG_HOME or HOME)");
            self.request_redraw();
            return;
        };
        let config = match self.settings.validated_config() {
            Ok(config) => config,
            Err(err) => {
                self.settings.set_error(&err);
                self.request_redraw();
                return;
            }
        };
        if let Err(err) = config::save(&path, &config) {
            self.settings.set_error(&format!("Save failed: {err}"));
            self.request_redraw();
            return;
        }
        self.settings.close();
        self.config_path = Some(path);
        self.apply_config_values(config);
        self.reset_input_context();
        self.show_toast("Settings saved");
        self.request_redraw();
    }

    pub(super) fn open_palette(&mut self) {
        if self.palette_rect().is_none() {
            return;
        }
        if self.renaming_tab.is_some() {
            self.finish_rename(false);
        }
        if self.search.is_open() {
            self.toggle_search();
        }
        // Con agent-ui, la paleta conserva el rango visual hasta elegir el
        // compositor. Sigue sujeto a la invalidación normal del snapshot.
        self.input.reset_input_keeping_selection();
        self.input.drag.clear();
        self.drawer.unfocus();
        // Búsqueda unificada: archivos regulares conocidos en la caché del
        // árbol (rutas relativas confinadas), sin depender del filtro del cajón.
        let files = self.drawer.loaded_files();
        let items = palette::default_items(&files, &self.config.keybindings);
        self.palette_listing_revision = self.drawer.listing_revision();
        self.palette.open(items);
        // Apertura lazy de la raíz del panel activo para la paleta, sin abrir
        // visualmente el panel del cajón.
        self.drawer.ensure_root_lazy();
        self.request_redraw();
    }

    pub(super) fn close_palette(&mut self) {
        self.palette.close();
        self.reset_input_context();
        self.request_redraw();
    }

    pub(super) fn palette_key(
        &mut self,
        event_loop: &ActiveEventLoop,
        key: &Key,
        state: ElementState,
        repeat: bool,
        toggle: bool,
    ) {
        if !state.is_pressed() {
            return;
        }
        if toggle || matches!(key, Key::Named(NamedKey::Escape)) {
            self.close_palette();
            return;
        }
        if self.input.ime_preedit() {
            return;
        }
        let changed = match key {
            Key::Named(NamedKey::ArrowUp) => {
                self.palette.move_up();
                true
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.palette.move_down();
                true
            }
            Key::Named(NamedKey::Enter) if !repeat => {
                self.palette_activate(event_loop);
                return;
            }
            Key::Named(NamedKey::Backspace) => self.palette.backspace(),
            _ => self
                .plain_text(key)
                .is_some_and(|text| self.palette.push_str(text)),
        };
        if changed {
            self.request_redraw();
        }
    }
}
