//! Modelo del modal de ajustes: secciones, campos y borrador clonado de
//! `AppConfig`. Edita el borrador (la vista lo aplica en vivo) sin escribir
//! nada hasta Guardar; cancelar restaura el original.

use crate::config::{self, AppConfig, CursorStyleConfig};
use crate::icons::IconKind;
use crate::painter;
use crate::theme::Theme;

pub const BINDINGS: [(&str, &str); 14] = [
    ("new_tab", "New tab"),
    ("close_tab", "Close tab"),
    ("split_right", "Split right"),
    ("split_down", "Split down"),
    ("close_pane", "Close pane"),
    ("toggle_drawer", "Toggle drawer"),
    ("refresh_drawer", "Refresh files"),
    ("command_palette", "Command palette"),
    ("search", "Search scrollback"),
    ("zoom_pane", "Toggle zoom"),
    ("rename_tab", "Rename tab"),
    ("blocks", "Command blocks"),
    ("agent", "Ask agent (agent-ui)"),
    ("reload_config", "Reload config"),
];

/// Gestos fijos que ningún atajo configurable puede ocupar. El prefijo es el
/// modificador principal de la plataforma: Cmd en macOS, Ctrl en el resto.
#[cfg(target_os = "macos")]
pub(super) const RESERVED_SHORTCUTS: &[&str] = &[
    "Cmd+Shift+C",
    "Cmd+Shift+V",
    "Cmd+=",
    "Cmd+-",
    "Cmd+0",
    "Cmd+,",
    "Cmd+PageUp",
    "Cmd+PageDown",
    "Cmd+Shift+PageUp",
    "Cmd+Shift+PageDown",
    "Cmd+Shift+ArrowLeft",
    "Cmd+Shift+ArrowRight",
];

#[cfg(not(target_os = "macos"))]
pub(super) const RESERVED_SHORTCUTS: &[&str] = &[
    "Ctrl+Shift+C",
    "Ctrl+Shift+V",
    "Ctrl+=",
    "Ctrl+-",
    "Ctrl+0",
    "Ctrl+,",
    "Ctrl+PageUp",
    "Ctrl+PageDown",
    "Ctrl+Shift+PageUp",
    "Ctrl+Shift+PageDown",
    "Ctrl+Shift+ArrowLeft",
    "Ctrl+Shift+ArrowRight",
];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Theme,
    Terminal,
    Interface,
    Agent,
    Shortcuts,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Section::Theme,
        Section::Terminal,
        Section::Interface,
        Section::Agent,
        Section::Shortcuts,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Theme => "Theme",
            Section::Terminal => "Terminal",
            Section::Interface => "Interface",
            Section::Agent => "Agent",
            Section::Shortcuts => "Shortcuts",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Section::Theme => IconKind::Sparkle,
            Section::Terminal => IconKind::Terminal,
            Section::Interface => IconKind::PanelRight,
            Section::Agent => IconKind::Sparkle,
            Section::Shortcuts => IconKind::Settings,
        }
    }

    pub fn fields(self) -> &'static [Field] {
        match self {
            Section::Theme => &[Field::ThemePreset],
            Section::Terminal => &[
                Field::FontFamily,
                Field::FontSize,
                Field::LineHeight,
                Field::Padding,
                Field::CursorStyle,
                Field::ScrollbackLines,
                Field::Shell,
            ],
            Section::Interface => &[
                Field::Compact,
                Field::ShowTopbar,
                Field::ShowTabbar,
                Field::ShowCrumbbar,
                Field::ShowPaneHeaders,
                Field::ShowStatusbar,
                Field::PaneGap,
            ],
            Section::Agent => &[Field::AgentEndpoint, Field::AgentModel],
            Section::Shortcuts => SHORTCUT_FIELDS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    ThemePreset,
    FontFamily,
    FontSize,
    LineHeight,
    Padding,
    CursorStyle,
    ScrollbackLines,
    Shell,
    Compact,
    ShowTopbar,
    ShowTabbar,
    ShowCrumbbar,
    ShowPaneHeaders,
    ShowStatusbar,
    PaneGap,
    AgentEndpoint,
    AgentModel,
    Binding(&'static str),
}

const SHORTCUT_FIELDS: &[Field] = &[
    Field::Binding("new_tab"),
    Field::Binding("close_tab"),
    Field::Binding("split_right"),
    Field::Binding("split_down"),
    Field::Binding("close_pane"),
    Field::Binding("toggle_drawer"),
    Field::Binding("refresh_drawer"),
    Field::Binding("command_palette"),
    Field::Binding("search"),
    Field::Binding("zoom_pane"),
    Field::Binding("rename_tab"),
    Field::Binding("blocks"),
    Field::Binding("agent"),
    Field::Binding("reload_config"),
];

pub(super) fn binding_label(key: &str) -> &'static str {
    BINDINGS
        .iter()
        .find(|(name, _)| *name == key)
        .map_or("Shortcut", |(_, label)| label)
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::ThemePreset => "Theme preset",
            Field::FontFamily => "Font family",
            Field::FontSize => "Font size",
            Field::LineHeight => "Line height",
            Field::Padding => "Padding",
            Field::CursorStyle => "Cursor style",
            Field::ScrollbackLines => "Scrollback lines",
            Field::Shell => "Shell command",
            Field::Compact => "Compact layout",
            Field::ShowTopbar => "Tab bar tools",
            Field::ShowTabbar => "Show tab bar",
            Field::ShowCrumbbar => "Show path and branch",
            Field::ShowPaneHeaders => "Show pane headers",
            Field::ShowStatusbar => "Show status bar",
            Field::PaneGap => "Pane gap",
            Field::AgentEndpoint => "LLM endpoint",
            Field::AgentModel => "LLM model",
            Field::Binding(key) => binding_label(key),
        }
    }

    fn is_text(self) -> bool {
        matches!(
            self,
            Field::FontFamily | Field::Shell | Field::AgentEndpoint | Field::AgentModel
        )
    }

    fn is_numeric(self) -> bool {
        matches!(
            self,
            Field::FontSize
                | Field::LineHeight
                | Field::Padding
                | Field::ScrollbackLines
                | Field::PaneGap
        )
    }

    fn is_bool(self) -> bool {
        matches!(
            self,
            Field::Compact
                | Field::ShowTopbar
                | Field::ShowTabbar
                | Field::ShowCrumbbar
                | Field::ShowPaneHeaders
                | Field::ShowStatusbar
        )
    }

    fn max_chars(self) -> usize {
        match self {
            Field::FontFamily => 64,
            Field::Shell => 1024,
            Field::AgentEndpoint => 2048,
            Field::AgentModel => 128,
            _ => 0,
        }
    }

    pub(super) fn binding_key(self) -> Option<&'static str> {
        match self {
            Field::Binding(key) => Some(key),
            _ => None,
        }
    }
}

pub struct SettingsState {
    pub(super) open: bool,
    section: Section,
    pub(super) row: usize,
    pub(super) editing: Option<Field>,
    pub(super) edit_buffer: String,
    pub(super) capturing: Option<&'static str>,
    original: AppConfig,
    pub(super) draft: AppConfig,
    pub(super) error: Option<String>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsState {
    pub fn new() -> Self {
        Self {
            open: false,
            section: Section::Theme,
            row: 0,
            editing: None,
            edit_buffer: String::new(),
            capturing: None,
            original: AppConfig::default(),
            draft: AppConfig::default(),
            error: None,
        }
    }

    pub fn open(&mut self, config: &AppConfig) {
        self.open = true;
        self.section = Section::Theme;
        self.row = 0;
        self.editing = None;
        self.edit_buffer.clear();
        self.capturing = None;
        self.original = config.clone();
        self.draft = config.clone();
        self.error = None;
    }

    pub fn close(&mut self) {
        *self = Self::new();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn editing(&self) -> Option<Field> {
        self.editing
    }

    pub fn capturing(&self) -> Option<&'static str> {
        self.capturing
    }

    pub fn draft(&self) -> &AppConfig {
        &self.draft
    }

    pub fn original(&self) -> &AppConfig {
        &self.original
    }

    pub fn fields(&self) -> &'static [Field] {
        self.section.fields()
    }

    pub fn set_error(&mut self, message: &str) {
        self.error = Some(
            message
                .chars()
                .filter(|ch| !ch.is_control())
                .take(painter::TEXT_MAX_CHARS)
                .collect(),
        );
    }

    pub(super) fn current_field(&self) -> Option<Field> {
        self.fields().get(self.row).copied()
    }

    pub fn move_row(&mut self, delta: isize) -> bool {
        if self.editing.is_some() || self.capturing.is_some() {
            return false;
        }
        let count = self.fields().len();
        if count == 0 {
            return false;
        }
        let next = (self.row as isize + delta).clamp(0, count as isize - 1) as usize;
        if next == self.row {
            false
        } else {
            self.row = next;
            true
        }
    }

    pub fn next_section(&mut self, forward: bool) -> bool {
        if self.editing.is_some() && !self.commit_edit() {
            return false;
        }
        self.capturing = None;
        let index = Section::ALL
            .iter()
            .position(|section| *section == self.section)
            .unwrap_or(0);
        let count = Section::ALL.len();
        let next = if forward {
            (index + 1) % count
        } else {
            (index + count - 1) % count
        };
        self.section = Section::ALL[next];
        self.row = 0;
        self.error = None;
        true
    }

    pub fn set_section(&mut self, section: Section) -> bool {
        if section == self.section {
            return false;
        }
        if self.editing.is_some() && !self.commit_edit() {
            return false;
        }
        self.section = section;
        self.row = 0;
        self.capturing = None;
        self.error = None;
        true
    }

    fn raw_text_value(&self, field: Field) -> String {
        match field {
            Field::FontFamily => self.draft.font_family.clone().unwrap_or_default(),
            Field::Shell => self.draft.shell.clone().unwrap_or_default(),
            Field::AgentEndpoint => self.draft.agent_endpoint.clone().unwrap_or_default(),
            Field::AgentModel => self.draft.agent_model.clone().unwrap_or_default(),
            Field::FontSize => format!("{}", self.draft.font_size),
            Field::LineHeight => format!("{}", self.draft.line_height),
            Field::Padding => self.draft.padding.to_string(),
            Field::ScrollbackLines => self.draft.scrollback_lines.to_string(),
            Field::PaneGap => self.draft.ui.pane_gap.to_string(),
            _ => String::new(),
        }
    }

    /// Texto visible del valor de un campo (placeholder para textos vacíos).
    pub fn display_value(&self, field: Field) -> String {
        if self.editing == Some(field) {
            return format!("{}▏", self.edit_buffer);
        }
        match field {
            Field::ThemePreset => self.draft.theme_preset.clone(),
            Field::CursorStyle => match self.draft.cursor_style {
                CursorStyleConfig::Block => "block".into(),
                CursorStyleConfig::Beam => "beam".into(),
                CursorStyleConfig::Underline => "underline".into(),
            },
            Field::FontFamily => self
                .draft
                .font_family
                .clone()
                .unwrap_or_else(|| "(system Monospace)".into()),
            Field::FontSize => format!("{:.1}", self.draft.font_size),
            Field::LineHeight => format!("{:.2}", self.draft.line_height),
            Field::Padding => self.draft.padding.to_string(),
            Field::ScrollbackLines => self.draft.scrollback_lines.to_string(),
            Field::Shell => self
                .draft
                .shell
                .clone()
                .unwrap_or_else(|| "(from $SHELL)".into()),
            Field::Compact => on_off(self.draft.ui.compact),
            Field::ShowTopbar => on_off(self.draft.ui.show_topbar),
            Field::ShowTabbar => on_off(self.draft.ui.show_tabbar),
            Field::ShowCrumbbar => on_off(self.draft.ui.show_crumbbar),
            Field::ShowPaneHeaders => on_off(self.draft.ui.show_pane_headers),
            Field::ShowStatusbar => on_off(self.draft.ui.show_statusbar),
            Field::PaneGap => self.draft.ui.pane_gap.to_string(),
            Field::AgentEndpoint => self
                .draft
                .agent_endpoint
                .clone()
                .unwrap_or_else(|| "(unset)".into()),
            Field::AgentModel => self
                .draft
                .agent_model
                .clone()
                .unwrap_or_else(|| "(unset)".into()),
            Field::Binding(key) => {
                if self.capturing == Some(key) {
                    "Press shortcut… (Esc cancel · Del reset)".into()
                } else {
                    self.draft
                        .keybindings
                        .get(key)
                        .map(|shortcut| shortcut.to_string())
                        .unwrap_or_else(|| "(unset)".into())
                }
            }
        }
    }

    fn begin_edit(&mut self, field: Field) -> bool {
        if !(field.is_text() || field.is_numeric()) {
            return false;
        }
        self.editing = Some(field);
        self.edit_buffer = self.raw_text_value(field);
        self.error = None;
        true
    }

    pub(super) fn cancel_edit(&mut self) -> bool {
        if self.editing.take().is_some() {
            self.edit_buffer.clear();
            self.error = None;
            true
        } else {
            false
        }
    }

    pub(super) fn push_edit_text(&mut self, text: &str) -> bool {
        let Some(field) = self.editing else {
            return false;
        };
        let limit = if field.is_numeric() {
            16
        } else {
            field.max_chars()
        };
        let mut appended = false;
        for ch in text.chars() {
            if ch.is_control() || self.edit_buffer.chars().count() >= limit {
                continue;
            }
            if field.is_numeric() && !(ch.is_ascii_digit() || matches!(ch, '.' | '-' | '+')) {
                continue;
            }
            self.edit_buffer.push(ch);
            appended = true;
        }
        appended
    }

    /// Entrada IME: añade el texto al campo en edición (nunca a la PTY).
    pub fn push_ime(&mut self, text: &str) -> bool {
        if self.editing.is_some() {
            self.push_edit_text(text)
        } else {
            false
        }
    }

    fn apply_edited_value(&mut self, field: Field, value: &str) -> Result<(), String> {
        let error = |message: &str| Err(message.to_string());
        if value.chars().any(char::is_control) {
            return error("control characters are not allowed");
        }
        let trimmed = value.trim();
        match field {
            Field::FontFamily => {
                if trimmed.chars().count() > 64 {
                    return error("font family exceeds 64 characters");
                }
                self.draft.font_family = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
            Field::Shell => {
                if trimmed.chars().count() > 1024 {
                    return error("shell command is too long");
                }
                self.draft.shell = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
            Field::AgentEndpoint => {
                if trimmed.chars().count() > 2048 {
                    return error("endpoint is too long");
                }
                self.draft.agent_endpoint = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
            Field::AgentModel => {
                if trimmed.chars().count() > 128 {
                    return error("model name is too long");
                }
                self.draft.agent_model = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
            Field::FontSize => {
                let value = trimmed
                    .parse::<f32>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| "invalid font size".to_string())?;
                self.draft.font_size = value.clamp(8.0, 32.0);
            }
            Field::LineHeight => {
                let value = trimmed
                    .parse::<f32>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| "invalid line height".to_string())?;
                self.draft.line_height = value.clamp(1.0, 2.0);
            }
            Field::Padding => {
                let value = trimmed
                    .parse::<i64>()
                    .ok()
                    .ok_or_else(|| "invalid padding".to_string())?;
                self.draft.padding = value.clamp(0, 32) as u16;
            }
            Field::ScrollbackLines => {
                let value = trimmed
                    .parse::<i64>()
                    .ok()
                    .ok_or_else(|| "invalid scrollback".to_string())?;
                self.draft.scrollback_lines = value.clamp(100, 50_000) as usize;
            }
            Field::PaneGap => {
                let value = trimmed
                    .parse::<i64>()
                    .ok()
                    .ok_or_else(|| "invalid pane gap".to_string())?;
                self.draft.ui.pane_gap = value.clamp(0, 16) as u16;
            }
            _ => return error("field is not editable as text"),
        }
        Ok(())
    }

    pub(super) fn commit_edit(&mut self) -> bool {
        let Some(field) = self.editing else {
            return false;
        };
        let value = self.edit_buffer.clone();
        match self.apply_edited_value(field, &value) {
            Ok(()) => {
                self.editing = None;
                self.edit_buffer.clear();
                self.error = None;
                true
            }
            Err(err) => {
                self.error = Some(err);
                false
            }
        }
    }

    fn set_theme_preset(&mut self, offset: isize) -> bool {
        let names = Theme::preset_names();
        let index = names
            .iter()
            .position(|name| *name == self.draft.theme_preset)
            .unwrap_or(0);
        let count = names.len() as isize;
        let next = names[((index as isize + offset).rem_euclid(count)) as usize];
        let Some(theme) = config::theme_with_overrides(next, &self.draft.theme_overrides) else {
            self.set_error("invalid theme preset or overrides");
            return false;
        };
        let changed = self.draft.theme_preset != next || self.draft.theme != theme;
        self.draft.theme_preset = next.to_string();
        self.draft.theme = theme;
        changed
    }

    pub(super) fn adjust(&mut self, field: Field, direction: i32) -> bool {
        match field {
            Field::ThemePreset => self.set_theme_preset(isize::from(direction >= 0) * 2 - 1),
            Field::CursorStyle => {
                self.draft.cursor_style = match direction {
                    d if d >= 0 => match self.draft.cursor_style {
                        CursorStyleConfig::Block => CursorStyleConfig::Beam,
                        CursorStyleConfig::Beam => CursorStyleConfig::Underline,
                        CursorStyleConfig::Underline => CursorStyleConfig::Block,
                    },
                    _ => match self.draft.cursor_style {
                        CursorStyleConfig::Block => CursorStyleConfig::Underline,
                        CursorStyleConfig::Beam => CursorStyleConfig::Block,
                        CursorStyleConfig::Underline => CursorStyleConfig::Beam,
                    },
                };
                true
            }
            Field::Compact => {
                self.draft.ui.compact = !self.draft.ui.compact;
                true
            }
            Field::ShowTopbar => {
                self.draft.ui.show_topbar = !self.draft.ui.show_topbar;
                true
            }
            Field::ShowTabbar => {
                self.draft.ui.show_tabbar = !self.draft.ui.show_tabbar;
                true
            }
            Field::ShowCrumbbar => {
                self.draft.ui.show_crumbbar = !self.draft.ui.show_crumbbar;
                true
            }
            Field::ShowPaneHeaders => {
                self.draft.ui.show_pane_headers = !self.draft.ui.show_pane_headers;
                true
            }
            Field::ShowStatusbar => {
                self.draft.ui.show_statusbar = !self.draft.ui.show_statusbar;
                true
            }
            Field::FontSize => {
                let value = (self.draft.font_size + 0.5 * direction as f32).clamp(8.0, 32.0);
                self.draft.font_size = (value * 10.0).round() / 10.0;
                true
            }
            Field::LineHeight => {
                let value = (self.draft.line_height + 0.05 * direction as f32).clamp(1.0, 2.0);
                self.draft.line_height = (value * 100.0).round() / 100.0;
                true
            }
            Field::Padding => {
                let value = (i32::from(self.draft.padding) + direction).clamp(0, 32);
                self.draft.padding = value as u16;
                true
            }
            Field::ScrollbackLines => {
                let value = (self.draft.scrollback_lines as i64 + i64::from(direction) * 100)
                    .clamp(100, 50_000);
                self.draft.scrollback_lines = value as usize;
                true
            }
            Field::PaneGap => {
                let value = (i32::from(self.draft.ui.pane_gap) + direction).clamp(0, 16);
                self.draft.ui.pane_gap = value as u16;
                true
            }
            _ => false,
        }
    }

    pub(super) fn activate(&mut self, field: Field) -> bool {
        match field {
            Field::Binding(key) => {
                self.capturing = Some(key);
                self.error = None;
                true
            }
            Field::ThemePreset | Field::CursorStyle => self.adjust(field, 1),
            field if field.is_bool() => self.adjust(field, 1),
            field if field.is_text() || field.is_numeric() => self.begin_edit(field),
            _ => false,
        }
    }

    /// Clic en una fila: selecciona y activa el control (texto entra en
    /// edición, booleanos/tema/cursor cambian, atajo inicia captura).
    pub fn click_row(&mut self, row: usize) -> bool {
        if self.editing.is_some() && !self.commit_edit() {
            return false;
        }
        if row >= self.fields().len() {
            return false;
        }
        self.row = row;
        self.capturing = None;
        self.error = None;
        let Some(field) = self.current_field() else {
            return false;
        };
        let _ = self.activate(field);
        true
    }

    /// Valida el borrador y reconstruye el tema para guardar.
    pub fn validated_config(&self) -> Result<AppConfig, String> {
        let mut config = self.draft.clone();
        if config
            .font_family
            .as_ref()
            .is_some_and(|family| family.chars().count() > 64)
        {
            return Err("font family exceeds 64 characters".into());
        }
        for (value, label) in [
            (config.shell.as_deref(), "shell"),
            (config.agent_endpoint.as_deref(), "endpoint"),
            (config.agent_model.as_deref(), "model"),
        ] {
            if value.is_some_and(|text| text.chars().any(char::is_control)) {
                return Err(format!("{label} contains control characters"));
            }
        }
        config.theme = config::theme_with_overrides(&config.theme_preset, &config.theme_overrides)
            .ok_or_else(|| "invalid theme preset or overrides".to_string())?;
        config.font_size = config.font_size.clamp(8.0, 32.0);
        config.line_height = config.line_height.clamp(1.0, 2.0);
        config.padding = config.padding.min(32);
        config.scrollback_lines = config.scrollback_lines.clamp(100, 50_000);
        config.ui.pane_gap = config.ui.pane_gap.min(16);
        Ok(config)
    }
}

fn on_off(value: bool) -> String {
    if value { "on".into() } else { "off".into() }
}
