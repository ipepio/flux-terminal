//! Bounded startup and reload configuration. Errors never echo file contents.

use std::io;
use std::path::{Path, PathBuf};
use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::theme::{Theme, parse_hex_color};

pub const MAX_CONFIG_BYTES: usize = 64 * 1024;
const SECRET_ERROR: &str = "secrets are not allowed in config.toml; use environment variables";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CursorStyleConfig {
    #[default]
    Block,
    Beam,
    Underline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiConfig {
    pub compact: bool,
    pub show_topbar: bool,
    pub show_tabbar: bool,
    pub show_crumbbar: bool,
    pub show_pane_headers: bool,
    pub show_statusbar: bool,
    pub drawer_open: bool,
    pub drawer_width: u32,
    pub pane_gap: u16,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            compact: true,
            show_topbar: true,
            show_tabbar: true,
            show_crumbbar: true,
            show_pane_headers: true,
            show_statusbar: true,
            drawer_open: false,
            drawer_width: 340,
            pane_gap: 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutKey {
    Character(char),
    Named(NamedKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: ShortcutKey,
}

impl Shortcut {
    const fn ctrl_shift(ch: char) -> Self {
        Self {
            ctrl: true,
            shift: true,
            alt: false,
            key: ShortcutKey::Character(ch),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let (prefix, key) = if let Some(prefix) = value.strip_suffix("++") {
            (prefix, "+")
        } else {
            value.rsplit_once('+')?
        };
        let mut shortcut = Self {
            ctrl: false,
            shift: false,
            alt: false,
            key: ShortcutKey::Character(' '),
        };
        for part in prefix.split('+') {
            let flag = match part {
                // `Cmd` es el mismo modificador principal que `Ctrl`, pero
                // escrito como se muestra en macOS.
                "Ctrl" | "Cmd" | "Command" => &mut shortcut.ctrl,
                "Shift" => &mut shortcut.shift,
                "Alt" => &mut shortcut.alt,
                _ => return None,
            };
            if std::mem::replace(flag, true) {
                return None;
            }
        }
        if !shortcut.ctrl && !shortcut.alt {
            return None;
        }
        shortcut.key = match key.as_bytes() {
            [ch] if ch.is_ascii_graphic() => {
                ShortcutKey::Character(ch.to_ascii_lowercase() as char)
            }
            _ => ShortcutKey::Named(match key {
                "PageUp" => NamedKey::PageUp,
                "PageDown" => NamedKey::PageDown,
                "Home" => NamedKey::Home,
                "End" => NamedKey::End,
                "ArrowLeft" => NamedKey::ArrowLeft,
                "ArrowRight" => NamedKey::ArrowRight,
                "ArrowUp" => NamedKey::ArrowUp,
                "ArrowDown" => NamedKey::ArrowDown,
                "Enter" => NamedKey::Enter,
                "Escape" => NamedKey::Escape,
                "Tab" => NamedKey::Tab,
                "Space" => NamedKey::Space,
                "F1" => NamedKey::F1,
                "F2" => NamedKey::F2,
                "F3" => NamedKey::F3,
                "F4" => NamedKey::F4,
                "F5" => NamedKey::F5,
                "F6" => NamedKey::F6,
                "F7" => NamedKey::F7,
                "F8" => NamedKey::F8,
                "F9" => NamedKey::F9,
                "F10" => NamedKey::F10,
                "F11" => NamedKey::F11,
                "F12" => NamedKey::F12,
                _ => return None,
            }),
        };
        Some(shortcut)
    }

    pub fn matches(
        self,
        key: &Key,
        state: ElementState,
        repeat: bool,
        modifiers: ModifiersState,
    ) -> bool {
        if !state.is_pressed() || repeat {
            return false;
        }
        // El campo `ctrl` del atajo es el modificador principal de UI: Ctrl en
        // Linux, Cmd (Super) en macOS. El otro queda excluido siempre.
        #[cfg(target_os = "macos")]
        let primary_ok = self.ctrl == modifiers.super_key()
            && !modifiers.control_key()
            && modifiers.alt_key() == self.alt;
        #[cfg(not(target_os = "macos"))]
        let primary_ok = self.ctrl == modifiers.control_key()
            && !modifiers.super_key()
            && modifiers.alt_key() == self.alt;
        // En macOS `Shift` es opcional para letras (Cmd+T == Cmd+Shift+T).
        // Shift es opcional solo cuando el gesto usa el modificador principal
        // (Cmd): Cmd+T y Cmd+Shift+T son el mismo gesto. Con Alt se exige
        // exactitud para no robar combinaciones a la PTY.
        #[cfg(target_os = "macos")]
        let shift_ok = match self.key {
            ShortcutKey::Character(_) if self.ctrl => true,
            _ => self.shift == modifiers.shift_key(),
        };
        #[cfg(not(target_os = "macos"))]
        let shift_ok = self.shift == modifiers.shift_key();
        primary_ok
            && shift_ok
            && match (self.key, key) {
                (ShortcutKey::Named(expected), Key::Named(actual)) => expected == *actual,
                (ShortcutKey::Character(expected), Key::Character(actual)) => {
                    let mut chars = actual.chars();
                    chars
                        .next()
                        .is_some_and(|c| c.eq_ignore_ascii_case(&expected))
                        && chars.next().is_none()
                }
                _ => false,
            }
    }
}

impl Shortcut {
    /// Construye un atajo desde un evento real de teclado: exige Ctrl o Alt
    /// (sin Super), una tecla ASCII gráfica o una Named soportada por el
    /// parser TOML.
    pub fn from_event(key: &Key, base: &Key, modifiers: ModifiersState) -> Option<Self> {
        // En macOS el modificador principal es Cmd; en Linux es Ctrl.
        #[cfg(target_os = "macos")]
        let (primary, other) = (modifiers.super_key(), modifiers.control_key());
        #[cfg(not(target_os = "macos"))]
        let (primary, other) = (modifiers.control_key(), modifiers.super_key());
        if other || (!primary && !modifiers.alt_key()) {
            return None;
        }
        let shortcut_key = match base {
            Key::Character(text) => {
                let mut chars = text.chars();
                let ch = chars.next()?;
                if chars.next().is_some() || !ch.is_ascii_graphic() {
                    let mut alt = key_text(key)?.chars();
                    let ch = alt.next()?;
                    if alt.next().is_some() || !ch.is_ascii_graphic() {
                        return None;
                    }
                    ShortcutKey::Character(ch.to_ascii_lowercase())
                } else {
                    ShortcutKey::Character(ch.to_ascii_lowercase())
                }
            }
            Key::Named(named) if supported_named(*named) => ShortcutKey::Named(*named),
            _ => return None,
        };
        Some(Self {
            ctrl: primary,
            shift: modifiers.shift_key(),
            alt: modifiers.alt_key(),
            key: shortcut_key,
        })
    }
}

fn key_text(key: &Key) -> Option<&str> {
    match key {
        Key::Character(text) => Some(text.as_str()),
        _ => None,
    }
}

fn supported_named(key: NamedKey) -> bool {
    matches!(
        key,
        NamedKey::PageUp
            | NamedKey::PageDown
            | NamedKey::Home
            | NamedKey::End
            | NamedKey::ArrowLeft
            | NamedKey::ArrowRight
            | NamedKey::ArrowUp
            | NamedKey::ArrowDown
            | NamedKey::Enter
            | NamedKey::Escape
            | NamedKey::Tab
            | NamedKey::Space
            | NamedKey::F1
            | NamedKey::F2
            | NamedKey::F3
            | NamedKey::F4
            | NamedKey::F5
            | NamedKey::F6
            | NamedKey::F7
            | NamedKey::F8
            | NamedKey::F9
            | NamedKey::F10
            | NamedKey::F11
            | NamedKey::F12
    )
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        #[cfg(target_os = "macos")]
        let primary_label = "Cmd+";
        #[cfg(not(target_os = "macos"))]
        let primary_label = "Ctrl+";
        for (enabled, label) in [
            (self.ctrl, primary_label),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if enabled {
                f.write_str(label)?;
            }
        }
        match self.key {
            ShortcutKey::Character(ch) => write!(f, "{}", ch.to_ascii_uppercase()),
            ShortcutKey::Named(key) => write!(f, "{key:?}"),
        }
    }
}

macro_rules! keybindings {
    ($($name:ident = $key:literal),+ $(,)?) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct Keybindings { $(pub $name: Shortcut,)+ }

        impl Default for Keybindings {
            fn default() -> Self {
                Self { $($name: Shortcut::ctrl_shift($key),)+ }
            }
        }

        impl Keybindings {
            /// A held remapped key must not fall through to raw PTY input.
            pub fn captures_repeat(&self, key: &Key, base: &Key, modifiers: ModifiersState) -> bool {
                false $(|| ((cfg!(feature = "agent-ui") || stringify!($name) != "agent")
                    && (self.$name.matches(base, ElementState::Pressed, false, modifiers)
                        || self.$name.matches(key, ElementState::Pressed, false, modifiers))))+
            }

            pub fn get(&self, key: &str) -> Option<Shortcut> {
                match key {
                    $(stringify!($name) => Some(self.$name),)+
                    _ => None,
                }
            }

            pub fn set(&mut self, key: &str, shortcut: Shortcut) -> bool {
                match key {
                    $(stringify!($name) => self.$name = shortcut,)+
                    _ => return false,
                }
                true
            }

            pub fn entries(&self) -> Vec<(&'static str, Shortcut)> {
                vec![$( (stringify!($name), self.$name), )+]
            }
        }
    };
}

keybindings! {
    new_tab = 't', close_tab = 'w', split_right = 'e', split_down = 'o',
    close_pane = 'q', toggle_drawer = 'f', refresh_drawer = 'r', command_palette = 'p',
    search = 's', zoom_pane = 'z', rename_tab = 'n', blocks = 'b', agent = 'a',
    reload_config = ',',
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppConfig {
    pub font_family: Option<String>,
    pub font_size: f32,
    pub line_height: f32,
    pub padding: u16,
    pub cursor_style: CursorStyleConfig,
    pub theme_preset: String,
    pub theme: Theme,
    /// Overrides `#RRGGBB` tal como se leyeron (clave, valor), para
    /// conservarlos al cambiar de preset o guardar desde Settings.
    pub theme_overrides: Vec<(String, String)>,
    pub ui: UiConfig,
    pub keybindings: Keybindings,
    pub scrollback_lines: usize,
    pub shell: Option<String>,
    pub agent_endpoint: Option<String>,
    pub agent_model: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: crate::renderer::FONT_SIZE_LOGICAL,
            line_height: crate::renderer::LINE_HEIGHT_RATIO,
            padding: 6,
            cursor_style: CursorStyleConfig::default(),
            theme_preset: Theme::preset_names()[0].into(),
            theme: Theme::default(),
            theme_overrides: Vec::new(),
            ui: UiConfig::default(),
            keybindings: Keybindings::default(),
            scrollback_lines: 4000,
            shell: None,
            agent_endpoint: None,
            agent_model: None,
        }
    }
}

// Linux UAPI flags. AArch64 has a different O_NOFOLLOW from the generic ABI.
// Fail closed elsewhere rather than guessing the ABI or following symlinks.
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )
))]
fn load_file(path: &Path) -> io::Result<AppConfig> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    const O_NOFOLLOW: i32 = if cfg!(target_arch = "aarch64") {
        0x8000
    } else {
        0x20000
    };
    const O_NONBLOCK: i32 = 0x800;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)?;
    read_config_file(file)
}

/// macOS: `O_NOFOLLOW` y `O_NONBLOCK` son estables en la ABI de Darwin
/// (`libc` los expone sin adivinar valores).
#[cfg(target_os = "macos")]
fn load_file(path: &Path) -> io::Result<AppConfig> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    read_config_file(file)
}

/// Cuerpo común: solo archivos regulares, tope de 64 KiB y TOML estricto.
#[cfg(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "x86",
            target_arch = "aarch64",
            target_arch = "riscv64"
        )
    )
))]
fn read_config_file(file: std::fs::File) -> io::Result<AppConfig> {
    use std::io::Read;

    if !file.metadata()?.is_file() {
        return Err(io::Error::other("configuration must be a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err(io::Error::other("configuration exceeds 64 KiB"));
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|_| io::Error::other("configuration must be UTF-8"))?;
    parse_toml(text).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

#[cfg(not(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "x86",
            target_arch = "aarch64",
            target_arch = "riscv64"
        )
    )
)))]
fn load_file(_: &Path) -> io::Result<AppConfig> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "secure configuration opening is unavailable",
    ))
}

pub fn load(path: &Path) -> Result<AppConfig, String> {
    load_file(path).map_err(|err| err.to_string())
}

mod parse;
pub use parse::parse_toml;

/// Construye el tema del preset y aplica los overrides; `None` si el preset
/// o algún token/color son inválidos.
pub fn theme_with_overrides(preset: &str, overrides: &[(String, String)]) -> Option<Theme> {
    let mut theme = Theme::from_preset(preset)?;
    for (key, value) in overrides {
        let color = parse_hex_color(value)?;
        if !theme.apply_override(key, color) {
            return None;
        }
    }
    Some(theme)
}

fn quote_string(value: &str) -> Result<String, String> {
    if value.chars().any(char::is_control) {
        return Err("configuration strings must not contain control characters".into());
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out.push('"');
    Ok(out)
}

/// Serializa la configuración completa a TOML compatible con [`parse_toml`].
/// Determinista y sin secretos; pierde comentarios pero conserva overrides de
/// tema y todos los campos soportados.
pub fn to_toml(config: &AppConfig) -> Result<String, String> {
    let mut out = String::new();
    let mut line = |text: &str| {
        out.push_str(text);
        out.push('\n');
    };
    line("[terminal]");
    line(&format!(
        "font_family = {}",
        quote_string(config.font_family.as_deref().unwrap_or(""))?
    ));
    line(&format!("font_size = {:.2}", config.font_size));
    line(&format!("line_height = {:.2}", config.line_height));
    line(&format!("padding = {}", config.padding));
    line(&format!(
        "cursor_style = {}",
        match config.cursor_style {
            CursorStyleConfig::Block => "\"block\"",
            CursorStyleConfig::Beam => "\"beam\"",
            CursorStyleConfig::Underline => "\"underline\"",
        }
    ));
    line(&format!("scrollback_lines = {}", config.scrollback_lines));
    line(&format!(
        "shell = {}",
        quote_string(config.shell.as_deref().unwrap_or(""))?
    ));
    line("\n[theme]");
    // Valida preset y overrides antes de escribir.
    theme_with_overrides(&config.theme_preset, &config.theme_overrides)
        .ok_or_else(|| "invalid theme preset or override".to_string())?;
    line(&format!("preset = {}", quote_string(&config.theme_preset)?));
    for (key, value) in &config.theme_overrides {
        line(&format!("{key} = {}", quote_string(value)?));
    }
    line("\n[ui]");
    let bool_str = |value: bool| if value { "true" } else { "false" };
    line(&format!("compact = {}", bool_str(config.ui.compact)));
    line(&format!(
        "show_topbar = {}",
        bool_str(config.ui.show_topbar)
    ));
    line(&format!(
        "show_tabbar = {}",
        bool_str(config.ui.show_tabbar)
    ));
    line(&format!(
        "show_crumbbar = {}",
        bool_str(config.ui.show_crumbbar)
    ));
    line(&format!(
        "show_pane_headers = {}",
        bool_str(config.ui.show_pane_headers)
    ));
    line(&format!(
        "show_statusbar = {}",
        bool_str(config.ui.show_statusbar)
    ));
    line(&format!(
        "drawer_open = {}",
        bool_str(config.ui.drawer_open)
    ));
    line(&format!("drawer_width = {}", config.ui.drawer_width));
    line(&format!("pane_gap = {}", config.ui.pane_gap));
    line("\n[keybindings]");
    for (key, shortcut) in config.keybindings.entries() {
        line(&format!("{key} = {}", quote_string(&shortcut.to_string())?));
    }
    line("\n[agent]");
    line(&format!(
        "endpoint = {}",
        quote_string(config.agent_endpoint.as_deref().unwrap_or(""))?
    ));
    line(&format!(
        "model = {}",
        quote_string(config.agent_model.as_deref().unwrap_or(""))?
    ));
    if out.len() > MAX_CONFIG_BYTES {
        return Err("configuration exceeds 64 KiB".into());
    }
    Ok(out)
}

/// Guarda la configuración de forma atómica (temporal 0600 + rename),
/// rechazando destinos symlink o no regulares. Crea el directorio padre si
/// falta.
pub fn save(path: &Path, config: &AppConfig) -> Result<(), String> {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let text = to_toml(config)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err("configuration path must not be a symlink".into());
            }
            if !meta.file_type().is_file() {
                return Err("configuration must be a regular file".into());
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.to_string()),
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let name = path.file_name().ok_or("invalid configuration path")?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp = parent.join(format!(
        ".{}.tmp.{}.{}",
        name.to_string_lossy(),
        std::process::id(),
        nanos
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|err| err.to_string())?;
    if let Err(err) = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
    {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

pub fn default_config_path() -> Option<PathBuf> {
    // `XDG_CONFIG_HOME` manda si está definido (pruebas y setups compartidos).
    if let Some(path) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Some(path.join("flux/config.toml"));
    }
    // En macOS lo idiomático es `~/Library/Application Support`.
    #[cfg(target_os = "macos")]
    let suffix = "Library/Application Support/flux/config.toml";
    #[cfg(not(target_os = "macos"))]
    let suffix = ".config/flux/config.toml";
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|path| path.join(suffix))
}

pub fn load_startup(explicit: Option<&Path>) -> AppConfig {
    if let Some(path) = explicit {
        return load(path).unwrap_or_else(|err| {
            eprintln!("config: using defaults: {err}");
            AppConfig::default()
        });
    }
    if let Some(path) = default_config_path() {
        match load_file(&path) {
            Ok(config) => return config,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => eprintln!("config: using defaults: {err}"),
        }
    }
    AppConfig::default()
}

#[cfg(test)]
mod tests;
