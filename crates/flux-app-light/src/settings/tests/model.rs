use crate::config::AppConfig;
use crate::settings::SettingsState;
use crate::settings::model::{Field, Section};

#[test]
fn opens_with_draft_and_navigates_sections() {
    let config = AppConfig::default();
    let mut state = SettingsState::new();
    assert!(!state.is_open());
    state.open(&config);
    assert!(state.is_open());
    assert_eq!(state.section(), Section::Theme);
    assert!(state.next_section(true));
    assert_eq!(state.section(), Section::Terminal);
    assert!(state.next_section(false));
    assert_eq!(state.section(), Section::Theme);
    // Cambios en el borrador no tocan la config original.
    state.adjust(Field::ThemePreset, 1);
    assert_eq!(config.theme_preset, "flux-dark");
}

#[test]
fn theme_and_ui_changes_apply_to_validated_config() {
    let mut config = AppConfig::default();
    config
        .theme_overrides
        .push(("accent".into(), "#010203".into()));
    let mut state = SettingsState::new();
    state.open(&config);
    state.adjust(Field::ThemePreset, 1);
    assert_eq!(state.draft().theme_preset, "tokyo-night");
    assert_eq!(
        Some(state.draft().theme.accent),
        crate::theme::parse_hex_color("#010203")
    );
    state.set_section(Section::Interface);
    state.adjust(Field::Compact, 1);
    assert!(!state.draft().ui.compact);
    state.adjust(Field::ShowStatusbar, 1);
    assert!(!state.draft().ui.show_statusbar);
    state.adjust(Field::PaneGap, 1);
    let saved = state.validated_config().unwrap();
    assert_eq!(saved.theme_preset, "tokyo-night");
    assert_eq!(
        saved.theme_overrides,
        vec![("accent".into(), "#010203".into())]
    );
    assert!(!saved.ui.show_statusbar);
    assert_eq!(saved.ui.pane_gap, 7);
}

#[test]
fn open_captures_original_for_cancel() {
    let config = AppConfig::default();
    let mut state = SettingsState::new();
    state.open(&config);
    state.adjust(Field::FontSize, 1);
    assert!(state.draft().font_size > config.font_size);
    assert_eq!(state.original().font_size, config.font_size);
    assert_eq!(
        state.validated_config().unwrap().font_size,
        state.draft().font_size
    );
    state.close();
    assert_eq!(state.original().font_size, config.font_size);
}
