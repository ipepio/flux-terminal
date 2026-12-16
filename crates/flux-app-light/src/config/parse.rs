//! Parser y validación estricta del subconjunto TOML soportado.

use std::collections::HashSet;

use cosmic_text::Color;

use super::{AppConfig, CursorStyleConfig, MAX_CONFIG_BYTES, SECRET_ERROR, Shortcut};
use crate::theme::{Theme, parse_hex_color};

fn line_error(line: usize, message: &str) -> String {
    format!("line {line}: {message}")
}

fn uncomment(line: &str) -> &str {
    let (mut quoted, mut escaped) = (false, false);
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
        } else {
            match ch {
                '\\' if quoted => escaped = true,
                '"' => quoted = !quoted,
                '#' if !quoted => return &line[..i],
                _ => {}
            }
        }
    }
    line
}

fn string_value(value: &str) -> Result<Option<String>, &'static str> {
    const INVALID: &str = "invalid quoted string";
    let body = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or(INVALID)?;
    let mut result = String::new();
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(ch @ ('\\' | '"')) => result.push(ch),
                _ => return Err(INVALID),
            },
            '"' => return Err(INVALID),
            ch if ch.is_control() => return Err(INVALID),
            _ => result.push(ch),
        }
    }
    Ok((!result.is_empty()).then_some(result))
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn unsigned(value: &str) -> &str {
    value.strip_prefix(['+', '-']).unwrap_or(value)
}

fn decimal_integer(value: &str) -> bool {
    digits(value) && (value.len() == 1 || !value.starts_with('0'))
}

fn decimal(value: &str) -> bool {
    let mantissa = match unsigned(value).split_once(['e', 'E']) {
        Some((mantissa, exponent)) if digits(unsigned(exponent)) => mantissa,
        Some(_) => return false,
        None => unsigned(value),
    };
    match mantissa.split_once('.') {
        Some((integer, fraction)) => decimal_integer(integer) && digits(fraction),
        None => decimal_integer(mantissa),
    }
}

fn parse_float(line: usize, value: &str, min: f32, max: f32) -> Result<f32, String> {
    decimal(value)
        .then(|| value.parse::<f32>().ok())
        .flatten()
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(min, max))
        .ok_or_else(|| line_error(line, "invalid numeric value"))
}

fn parse_integer(line: usize, value: &str, min: i64, max: i64) -> Result<i64, String> {
    decimal_integer(unsigned(value))
        .then(|| value.parse::<i64>().ok())
        .flatten()
        .map(|n| n.clamp(min, max))
        .ok_or_else(|| line_error(line, "invalid integer value"))
}

fn parse_boolean(line: usize, value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(line_error(line, "invalid boolean value")),
    }
}

fn parse_string(line: usize, value: &str) -> Result<Option<String>, String> {
    string_value(value).map_err(|message| line_error(line, message))
}

fn check_secret_key(key: &str) -> Result<(), String> {
    let lower = key.to_ascii_lowercase();
    // Inspect even unsupported quoted keys before reporting an unknown key.
    let lower = lower.trim_matches(['\'', '"']);
    if ["token", "secret", "password", "api_key", "authorization"]
        .iter()
        .any(|part| lower.contains(part))
    {
        return Err(SECRET_ERROR.into());
    }
    Ok(())
}

struct Parser {
    config: AppConfig,
    section: &'static str,
    sections: HashSet<&'static str>,
    keys: HashSet<(&'static str, String)>,
    overrides: Vec<(usize, String, Color)>,
}

impl Parser {
    fn new() -> Self {
        Self {
            config: AppConfig::default(),
            section: "",
            sections: HashSet::new(),
            keys: HashSet::new(),
            overrides: Vec::new(),
        }
    }

    fn parse_line(&mut self, line_no: usize, raw: &str) -> Result<(), String> {
        let line = uncomment(raw).trim_matches([' ', '\t']);
        if line.is_empty() {
            return Ok(());
        }
        if line.starts_with('[') {
            return self.parse_section(line_no, line);
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| line_error(line_no, "expected key = value"))?;
        let key = key.trim_matches([' ', '\t']);
        check_secret_key(key)?;
        if !self.keys.insert((self.section, key.to_owned())) {
            return Err(line_error(line_no, "duplicate key"));
        }
        let value = value.trim_matches([' ', '\t']);
        self.apply_entry(line_no, key, value)
    }

    fn parse_section(&mut self, line_no: usize, line: &str) -> Result<(), String> {
        let section = match line {
            "[terminal]" => "terminal",
            "[theme]" => "theme",
            "[ui]" => "ui",
            "[keybindings]" => "keybindings",
            "[agent]" => "agent",
            _ => return Err(line_error(line_no, "unknown or invalid section")),
        };
        if !self.sections.insert(section) {
            return Err(line_error(line_no, "duplicate section"));
        }
        self.section = section;
        Ok(())
    }

    fn apply_entry(&mut self, line_no: usize, key: &str, value: &str) -> Result<(), String> {
        match self.section {
            "terminal" => self.apply_terminal(line_no, key, value),
            "theme" => self.apply_theme(line_no, key, value),
            "ui" => self.apply_ui(line_no, key, value),
            "keybindings" => self.apply_keybinding(line_no, key, value),
            "agent" => self.apply_agent(line_no, key, value),
            _ => Err(line_error(line_no, "unknown key")),
        }
    }

    fn apply_terminal(&mut self, line_no: usize, key: &str, value: &str) -> Result<(), String> {
        match key {
            "font_size" => self.config.font_size = parse_float(line_no, value, 8.0, 32.0)?,
            "line_height" => self.config.line_height = parse_float(line_no, value, 1.0, 2.0)?,
            "padding" => self.config.padding = parse_integer(line_no, value, 0, 32)? as u16,
            "scrollback_lines" => {
                self.config.scrollback_lines = parse_integer(line_no, value, 100, 50_000)? as usize
            }
            "font_family" => {
                self.config.font_family = parse_string(line_no, value)?;
                if self
                    .config
                    .font_family
                    .as_ref()
                    .is_some_and(|family| family.chars().count() > 64)
                {
                    return Err(line_error(line_no, "font family exceeds 64 characters"));
                }
            }
            "cursor_style" => {
                self.config.cursor_style = match parse_string(line_no, value)?.as_deref() {
                    Some("block") => CursorStyleConfig::Block,
                    Some("beam") => CursorStyleConfig::Beam,
                    Some("underline") => CursorStyleConfig::Underline,
                    _ => return Err(line_error(line_no, "invalid cursor style")),
                };
            }
            "shell" => self.config.shell = parse_string(line_no, value)?,
            _ => return Err(line_error(line_no, "unknown key")),
        }
        Ok(())
    }

    fn apply_theme(&mut self, line_no: usize, key: &str, value: &str) -> Result<(), String> {
        if key == "preset" {
            let preset = parse_string(line_no, value)?
                .ok_or_else(|| line_error(line_no, "invalid theme preset"))?;
            self.config.theme = Theme::from_preset(&preset)
                .ok_or_else(|| line_error(line_no, "invalid theme preset"))?;
            self.config.theme_preset = preset;
            return Ok(());
        }
        let value = parse_string(line_no, value)?
            .ok_or_else(|| line_error(line_no, "expected a #RRGGBB color"))?;
        let color = parse_hex_color(&value)
            .ok_or_else(|| line_error(line_no, "expected a #RRGGBB color"))?;
        self.config.theme_overrides.push((key.to_owned(), value));
        self.overrides.push((line_no, key.to_owned(), color));
        Ok(())
    }

    fn apply_ui(&mut self, line_no: usize, key: &str, value: &str) -> Result<(), String> {
        match key {
            "compact" => self.config.ui.compact = parse_boolean(line_no, value)?,
            "show_topbar" => self.config.ui.show_topbar = parse_boolean(line_no, value)?,
            "show_tabbar" => self.config.ui.show_tabbar = parse_boolean(line_no, value)?,
            "show_crumbbar" => self.config.ui.show_crumbbar = parse_boolean(line_no, value)?,
            "show_pane_headers" => {
                self.config.ui.show_pane_headers = parse_boolean(line_no, value)?
            }
            "show_statusbar" => self.config.ui.show_statusbar = parse_boolean(line_no, value)?,
            "drawer_open" => self.config.ui.drawer_open = parse_boolean(line_no, value)?,
            "drawer_width" => {
                self.config.ui.drawer_width = parse_integer(line_no, value, 200, 800)? as u32
            }
            "pane_gap" => self.config.ui.pane_gap = parse_integer(line_no, value, 0, 16)? as u16,
            _ => return Err(line_error(line_no, "unknown key")),
        }
        Ok(())
    }

    fn apply_keybinding(&mut self, line_no: usize, key: &str, value: &str) -> Result<(), String> {
        let shortcut = parse_string(line_no, value)?
            .as_deref()
            .and_then(Shortcut::parse)
            .ok_or_else(|| line_error(line_no, "invalid shortcut"))?;
        if !self.config.keybindings.set(key, shortcut) {
            return Err(line_error(line_no, "unknown key"));
        }
        Ok(())
    }

    fn apply_agent(&mut self, line_no: usize, key: &str, value: &str) -> Result<(), String> {
        match key {
            "endpoint" => self.config.agent_endpoint = parse_string(line_no, value)?,
            "model" => self.config.agent_model = parse_string(line_no, value)?,
            _ => return Err(line_error(line_no, "unknown key")),
        }
        Ok(())
    }

    fn finish(mut self) -> Result<AppConfig, String> {
        for (line, key, color) in self.overrides {
            if !self.config.theme.apply_override(&key, color) {
                return Err(line_error(line, "unknown theme token"));
            }
        }
        Ok(self.config)
    }
}

/// Parses the supported TOML subset, rejecting unknown and duplicate entries.
pub fn parse_toml(input: &str) -> Result<AppConfig, String> {
    if input.len() > MAX_CONFIG_BYTES {
        return Err("configuration exceeds 64 KiB".into());
    }
    let mut parser = Parser::new();
    for (index, raw) in input.lines().enumerate() {
        parser.parse_line(index + 1, raw)?;
    }
    parser.finish()
}
