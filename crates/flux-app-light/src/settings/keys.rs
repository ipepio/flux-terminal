//! Teclado del modal de ajustes: captura de atajos, edición de campos de
//! texto/número, atajos globales (Ctrl+S guardar, Esc cerrar) y navegación
//! por secciones y filas.

use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::config::{self, Shortcut};

use super::model::{RESERVED_SHORTCUTS, SettingsState, binding_label};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsKeyOutcome {
    Unchanged,
    Changed,
    Save,
    Close,
}

fn changed_if(flag: bool) -> SettingsKeyOutcome {
    if flag {
        SettingsKeyOutcome::Changed
    } else {
        SettingsKeyOutcome::Unchanged
    }
}

impl SettingsState {
    fn shortcut_conflict(&self, key_name: &str, shortcut: Shortcut) -> Option<String> {
        let text = shortcut.to_string();
        if RESERVED_SHORTCUTS.iter().any(|reserved| *reserved == text) {
            return Some(format!("{text} is reserved by a fixed gesture"));
        }
        for (name, existing) in self.draft.keybindings.entries() {
            if name != key_name && existing == shortcut {
                return Some(format!("{text} is already used by {}", binding_label(name)));
            }
        }
        None
    }

    /// Captura de un atajo: Escape cancela, Delete restaura el valor por
    /// defecto y cualquier otra tecla debe ser un atajo válido sin conflicto.
    fn capture_key(
        &mut self,
        key: &Key,
        base_key: &Key,
        modifiers: ModifiersState,
    ) -> SettingsKeyOutcome {
        let Some(name) = self.capturing else {
            return SettingsKeyOutcome::Unchanged;
        };
        if matches!(
            key,
            Key::Named(
                NamedKey::Control
                    | NamedKey::Shift
                    | NamedKey::Alt
                    | NamedKey::Super
                    | NamedKey::Meta
                    | NamedKey::AltGraph
            )
        ) {
            return SettingsKeyOutcome::Unchanged;
        }
        let plain = !modifiers.control_key() && !modifiers.shift_key() && !modifiers.alt_key();
        if plain && matches!(key, Key::Named(NamedKey::Escape)) {
            self.capturing = None;
            self.error = None;
            return SettingsKeyOutcome::Changed;
        }
        if plain && matches!(key, Key::Named(NamedKey::Delete)) {
            if let Some(default) = config::Keybindings::default().get(name) {
                self.draft.keybindings.set(name, default);
            }
            self.capturing = None;
            self.error = None;
            return SettingsKeyOutcome::Changed;
        }
        let Some(shortcut) = Shortcut::from_event(key, base_key, modifiers) else {
            #[cfg(target_os = "macos")]
            self.set_error("Use Cmd or Alt plus a supported key");
            #[cfg(not(target_os = "macos"))]
            self.set_error("Use Ctrl or Alt plus a supported key");
            return SettingsKeyOutcome::Changed;
        };
        if let Some(conflict) = self.shortcut_conflict(name, shortcut) {
            self.error = Some(conflict);
            return SettingsKeyOutcome::Changed;
        }
        self.draft.keybindings.set(name, shortcut);
        self.capturing = None;
        self.error = None;
        SettingsKeyOutcome::Changed
    }

    /// Teclado mientras hay un campo en edición: confirmar, cancelar, borrar
    /// o insertar texto plano (nunca a la PTY).
    fn editing_key(
        &mut self,
        key: &Key,
        repeat: bool,
        modifiers: ModifiersState,
    ) -> SettingsKeyOutcome {
        if matches!(key, Key::Named(NamedKey::Escape))
            && !modifiers.control_key()
            && !modifiers.alt_key()
        {
            return changed_if(self.cancel_edit());
        }
        if matches!(key, Key::Named(NamedKey::Enter)) && !repeat {
            let _ = self.commit_edit();
            return SettingsKeyOutcome::Changed;
        }
        if matches!(key, Key::Named(NamedKey::Backspace)) {
            return changed_if(self.edit_buffer.pop().is_some());
        }
        if matches!(key, Key::Named(NamedKey::Delete)) {
            if self.edit_buffer.is_empty() {
                return SettingsKeyOutcome::Unchanged;
            }
            self.edit_buffer.clear();
            return SettingsKeyOutcome::Changed;
        }
        if modifiers
            .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER)
        {
            return SettingsKeyOutcome::Unchanged;
        }
        let inserted = match key {
            Key::Named(NamedKey::Space) if !repeat => self.push_edit_text(" "),
            Key::Character(text) if !repeat => self.push_edit_text(text),
            _ => false,
        };
        changed_if(inserted)
    }

    /// Atajos globales del modal: Ctrl+S guardar y Escape cerrar.
    fn global_key(&self, key: &Key, modifiers: ModifiersState) -> Option<SettingsKeyOutcome> {
        let ctrl_only = modifiers.control_key()
            && !modifiers.shift_key()
            && !modifiers.alt_key()
            && !modifiers.super_key();
        if ctrl_only && matches!(key, Key::Character(ch) if ch.eq_ignore_ascii_case("s")) {
            return Some(SettingsKeyOutcome::Save);
        }
        if matches!(key, Key::Named(NamedKey::Escape))
            && !modifiers.control_key()
            && !modifiers.alt_key()
        {
            return Some(SettingsKeyOutcome::Close);
        }
        None
    }

    /// Ajusta el campo de la fila activa con `←`/`→`.
    fn adjust_current(&mut self, direction: i32) -> SettingsKeyOutcome {
        let Some(field) = self.current_field() else {
            return SettingsKeyOutcome::Unchanged;
        };
        if self.adjust(field, direction) {
            self.error = None;
            SettingsKeyOutcome::Changed
        } else {
            SettingsKeyOutcome::Unchanged
        }
    }

    /// Activa el control de la fila activa con `Enter`/`Space`.
    fn activate_current(&mut self) -> SettingsKeyOutcome {
        let Some(field) = self.current_field() else {
            return SettingsKeyOutcome::Unchanged;
        };
        changed_if(self.activate(field))
    }

    /// Navegación y activación: Tab cambia de sección, flechas mueven la fila
    /// o ajustan el valor, Enter/Space activa el control.
    fn navigate_key(
        &mut self,
        key: &Key,
        repeat: bool,
        modifiers: ModifiersState,
    ) -> SettingsKeyOutcome {
        if repeat {
            return SettingsKeyOutcome::Unchanged;
        }
        match key {
            Key::Named(NamedKey::Tab) => changed_if(self.next_section(!modifiers.shift_key())),
            Key::Named(NamedKey::ArrowUp) => changed_if(self.move_row(-1)),
            Key::Named(NamedKey::ArrowDown) => changed_if(self.move_row(1)),
            Key::Named(NamedKey::ArrowLeft) => self.adjust_current(-1),
            Key::Named(NamedKey::ArrowRight) => self.adjust_current(1),
            Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => self.activate_current(),
            _ => SettingsKeyOutcome::Unchanged,
        }
    }

    pub fn handle_key(
        &mut self,
        key: &Key,
        base_key: &Key,
        state: ElementState,
        repeat: bool,
        modifiers: ModifiersState,
    ) -> SettingsKeyOutcome {
        if !self.open || state != ElementState::Pressed {
            return SettingsKeyOutcome::Unchanged;
        }
        if self.capturing.is_some() {
            return self.capture_key(key, base_key, modifiers);
        }
        if self.editing.is_some() {
            return self.editing_key(key, repeat, modifiers);
        }
        if let Some(outcome) = self.global_key(key, modifiers) {
            return outcome;
        }
        self.navigate_key(key, repeat, modifiers)
    }
}
