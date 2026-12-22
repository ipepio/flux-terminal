use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::support::*;
use crate::config::AppConfig;
use crate::settings::SettingsKeyOutcome;
use crate::settings::SettingsState;
use crate::settings::model::{Field, Section};

/// Modificadores de UI con Shift de la plataforma (Ctrl+Shift en Linux,
/// Cmd+Shift en macOS).
#[cfg(target_os = "macos")]
fn ui_combo() -> ModifiersState {
    ModifiersState::SUPER | ModifiersState::SHIFT
}

#[cfg(not(target_os = "macos"))]
fn ui_combo() -> ModifiersState {
    ModifiersState::CONTROL | ModifiersState::SHIFT
}

#[test]
fn edits_text_and_numeric_fields_with_validation() {
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    state.set_section(Section::Terminal);
    state.row = 1; // Font size
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Enter),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.editing(), Some(Field::FontSize));
    for _ in 0..4 {
        press(
            &mut state,
            Key::Named(NamedKey::Backspace),
            ModifiersState::empty(),
        );
    }
    assert_eq!(
        press(
            &mut state,
            Key::Character("18".into()),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Enter),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.draft().font_size, 18.0);
    // Valor inválido mantiene la edición con error.
    state.row = 2; // Line height
    press(
        &mut state,
        Key::Named(NamedKey::Enter),
        ModifiersState::empty(),
    );
    for _ in 0..5 {
        press(
            &mut state,
            Key::Named(NamedKey::Backspace),
            ModifiersState::empty(),
        );
    }
    press(
        &mut state,
        Key::Character("abc".into()),
        ModifiersState::empty(),
    );
    press(
        &mut state,
        Key::Named(NamedKey::Enter),
        ModifiersState::empty(),
    );
    assert!(state.error().is_some());
    assert_eq!(state.editing(), Some(Field::LineHeight));
    // Esc cancela la edición sin cambiar el valor.
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Escape),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.editing(), None);
    assert_eq!(state.draft().line_height, AppConfig::default().line_height);
}

#[test]
fn shortcut_capture_validates_conflicts_and_reserved() {
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    state.set_section(Section::Shortcuts);
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Enter),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.capturing(), Some("new_tab"));
    // Sin Ctrl/Alt: error y sigue capturando.
    press(
        &mut state,
        Key::Character("z".into()),
        ModifiersState::empty(),
    );
    assert!(state.error().is_some());
    assert_eq!(state.capturing(), Some("new_tab"));
    // Conflicto con otra acción (Ctrl+Shift+P = palette).
    press(&mut state, Key::Character("P".into()), ui_combo());
    assert!(
        state
            .error()
            .is_some_and(|error| error.contains("Command palette"))
    );
    // Reservado (Ctrl+Shift+C copiar).
    press(&mut state, Key::Character("C".into()), ui_combo());
    assert!(
        state
            .error()
            .is_some_and(|error| error.contains("reserved"))
    );
    // Válido.
    press(&mut state, Key::Character("Y".into()), ui_combo());
    assert_eq!(state.capturing(), None);
    assert_eq!(state.error(), None);
    #[cfg(target_os = "macos")]
    let expected = "Cmd+Shift+Y";
    #[cfg(not(target_os = "macos"))]
    let expected = "Ctrl+Shift+Y";
    assert_eq!(state.draft().keybindings.new_tab.to_string(), expected);
}

#[test]
fn save_and_close_outcomes() {
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    assert_eq!(
        press(
            &mut state,
            Key::Character("s".into()),
            ModifiersState::CONTROL
        ),
        SettingsKeyOutcome::Save
    );
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Escape),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Close
    );
}

#[test]
fn cambio_de_seccion_con_edicion_invalida_no_avanza() {
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    assert!(state.next_section(false));
    assert_eq!(state.section(), Section::Shortcuts);
    assert!(!state.set_section(Section::Shortcuts));
    assert!(state.set_section(Section::Terminal));
    state.row = 2; // LineHeight
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Enter),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.editing(), Some(Field::LineHeight));
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Delete),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    press(
        &mut state,
        Key::Named(NamedKey::Enter),
        ModifiersState::empty(),
    );
    assert!(state.error().is_some());
    assert_eq!(state.editing(), Some(Field::LineHeight));
    assert!(!state.next_section(true));
    assert_eq!(state.section(), Section::Terminal);
    assert_eq!(state.row, 2);

    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Escape),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.editing(), None);
    assert!(state.next_section(true));
    assert_eq!(state.section(), Section::Interface);
    assert!(!state.set_section(Section::Interface));
}

#[test]
fn captura_cancela_con_escape_y_restaura_default_con_delete() {
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    state.set_section(Section::Shortcuts);
    let default_binding = state.draft().keybindings.new_tab.to_string();
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Enter),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.capturing(), Some("new_tab"));
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Escape),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.capturing(), None);
    assert_eq!(state.error(), None);
    assert_eq!(
        state.draft().keybindings.new_tab.to_string(),
        default_binding
    );

    press(
        &mut state,
        Key::Named(NamedKey::Enter),
        ModifiersState::empty(),
    );
    press(&mut state, Key::Character("Y".into()), ui_combo());
    #[cfg(target_os = "macos")]
    let expected = "Cmd+Shift+Y";
    #[cfg(not(target_os = "macos"))]
    let expected = "Ctrl+Shift+Y";
    assert_eq!(state.draft().keybindings.new_tab.to_string(), expected);
    press(
        &mut state,
        Key::Named(NamedKey::Enter),
        ModifiersState::empty(),
    );
    assert_eq!(state.capturing(), Some("new_tab"));
    assert_eq!(
        press(
            &mut state,
            Key::Named(NamedKey::Delete),
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Changed
    );
    assert_eq!(state.capturing(), None);
    assert_eq!(
        state.draft().keybindings.new_tab.to_string(),
        default_binding
    );
}

#[test]
fn teclado_ignorado_si_cerrado_o_en_release() {
    let mut state = SettingsState::new();
    let esc = Key::Named(NamedKey::Escape);
    assert_eq!(
        state.handle_key(
            &esc,
            &esc,
            ElementState::Pressed,
            false,
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Unchanged
    );
    state.open(&AppConfig::default());
    assert_eq!(
        state.handle_key(
            &esc,
            &esc,
            ElementState::Released,
            false,
            ModifiersState::empty()
        ),
        SettingsKeyOutcome::Unchanged
    );
    assert!(state.is_open());
}
