use super::*;

#[test]
fn defaults_and_reference() {
    let defaults = AppConfig::default();
    assert_eq!(
        (defaults.font_size, defaults.line_height, defaults.padding),
        (14.0, 1.2, 6)
    );
    assert_eq!(defaults.scrollback_lines, 4000);
    assert!(!defaults.ui.drawer_open);
    assert_eq!(parse_toml("").unwrap(), defaults);
    assert_eq!(
        parse_toml(include_str!("../../../../config/default.toml")).unwrap(),
        defaults
    );
}

#[test]
fn clamps_and_parses_strings() {
    let low = parse_toml("[terminal]\nfont_size = 1.0\nscrollback_lines = -3").unwrap();
    assert_eq!((low.font_size, low.scrollback_lines), (8.0, 100));
    let high = parse_toml(
        r#"
[terminal] # comment
font_size = 1e2
scrollback_lines = 99999
shell = "/tmp/a#b\\c\"d" # comment
[agent]
endpoint = "https://example.invalid/"
model = "fixture"
"#,
    )
    .unwrap();
    assert_eq!((high.font_size, high.scrollback_lines), (32.0, 50_000));
    assert_eq!(high.shell.as_deref(), Some("/tmp/a#b\\c\"d"));
    assert_eq!(
        high.agent_endpoint.as_deref(),
        Some("https://example.invalid/")
    );
    assert_eq!(high.agent_model.as_deref(), Some("fixture"));
}

#[test]
fn theme_overrides_apply_after_the_preset_regardless_of_order() {
    let preset = "preset = \"flux-light\"\n";
    let overrides = "bg = \"#ff00AA\" # terminal\nansi_15 = \"#000001\"\n";
    let before = parse_toml(&format!("[theme]\n{overrides}{preset}")).unwrap();
    let after = parse_toml(&format!("[theme]\n{preset}{overrides}")).unwrap();
    assert_eq!(before, after);
    assert_eq!(after.theme_preset, "flux-light");
    assert_eq!(Some(after.theme.bg), parse_hex_color("#ff00aa"));
    assert_eq!(Some(after.theme.ansi16[15]), parse_hex_color("#000001"));
    assert_eq!(
        after.theme.text,
        Theme::from_preset("flux-light").unwrap().text
    );
    for entry in [
        "preset = \"unknown\"",
        "ansi_16 = \"#ffffff\"",
        "text = \"#gg0000\"",
        "bg = #ffffff",
    ] {
        assert!(parse_toml(&format!("[theme]\n{entry}")).is_err());
    }
}

#[test]
fn parses_ui_and_terminal_appearance() {
    let config = parse_toml(
        r#"
[terminal]
font_family = "Fixture Mono"
line_height = 2.5
padding = 33
cursor_style = "beam"
[ui]
show_topbar = false
show_tabbar = false
show_crumbbar = false
show_pane_headers = false
show_statusbar = false
drawer_open = true
drawer_width = 1000
pane_gap = -1
"#,
    )
    .unwrap();
    assert_eq!(config.font_family.as_deref(), Some("Fixture Mono"));
    assert_eq!(
        (config.line_height, config.padding, config.cursor_style),
        (2.0, 32, CursorStyleConfig::Beam)
    );
    assert_eq!(
        config.ui,
        UiConfig {
            compact: true,
            show_topbar: false,
            show_tabbar: false,
            show_crumbbar: false,
            show_pane_headers: false,
            show_statusbar: false,
            drawer_open: true,
            drawer_width: 800,
            pane_gap: 0,
        }
    );
    let name = "é".repeat(65);
    assert!(parse_toml(&format!("[terminal]\nfont_family = \"{name}\"")).is_err());
    for input in [
        "[ui]\ndrawer_open = \"true\"",
        "[ui]\npane_gap = 2.1",
        "[terminal]\ncursor_style = \"other\"",
    ] {
        assert!(parse_toml(input).is_err());
    }
}

#[test]
fn shortcut_grammar_and_exact_matching() {
    let config = parse_toml(
        r#"
[keybindings]
command_palette = "Ctrl+Shift+P"
toggle_drawer = "Ctrl+Alt+F"
search = "Alt+D"
new_tab = "Ctrl+PageUp"
reload_config = "Ctrl+Shift+,"
"#,
    )
    .unwrap();
    let keys = config.keybindings;
    // En macOS el modificador principal se muestra como `Cmd+`.
    #[cfg(target_os = "macos")]
    let ui = "Cmd";
    #[cfg(not(target_os = "macos"))]
    let ui = "Ctrl";
    for (binding, text) in [
        (keys.command_palette, format!("{ui}+Shift+P")),
        (keys.toggle_drawer, format!("{ui}+Alt+F")),
        (keys.search, "Alt+D".to_string()),
        (keys.new_tab, format!("{ui}+PageUp")),
        (keys.reload_config, format!("{ui}+Shift+,")),
    ] {
        assert_eq!(binding.to_string(), text);
    }
    let (key, state) = (Key::Character("d".into()), ElementState::Pressed);
    assert!(keys.search.matches(&key, state, false, ModifiersState::ALT));
    assert!(!keys.search.matches(
        &key,
        state,
        false,
        ModifiersState::ALT | ModifiersState::SHIFT
    ));
    assert!(!keys.search.matches(&key, state, true, ModifiersState::ALT));
    assert!(
        !keys
            .search
            .matches(&key, ElementState::Released, false, ModifiersState::ALT)
    );
    for invalid in [
        "P",
        "Shift+P",
        "Ctrl+Ctrl+P",
        "Ctrl +P",
        "Ctrl+",
        "Ctrl+P+F",
        "Alt+NoSuchKey",
        "Ctrl+é",
    ] {
        assert!(parse_toml(&format!("[keybindings]\nnew_tab = \"{invalid}\"")).is_err());
    }
}

#[test]
fn rejects_secrets_and_unsupported_syntax() {
    for section in ["terminal", "agent", "theme", "ui", "keybindings"] {
        for key in [
            "my_api_key",
            "token",
            "PASSWORD",
            "AuthToken",
            "my_secret",
            "extra_authorization",
        ] {
            assert_eq!(
                parse_toml(&format!("[{section}]\n{key} = \"fixture\"")),
                Err(SECRET_ERROR.into())
            );
        }
    }
    for input in [
        "[unknown]",
        "[agent]\nunknown = 1",
        "font_size = 14",
        "[terminal]\nfont_size = NaN",
        "[terminal]\nscrollback_lines = 1.0",
        "[terminal]\nfont_size = .5",
        "[agent]\nmodel = \"ok\"\nmodel = \"other\"",
        "[agent]\n[agent]",
        r#"[agent]
model = "no\n""#,
    ] {
        assert!(parse_toml(input).is_err(), "{input}");
    }
}

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )
))]
#[test]
fn rejects_symlinks_nonregular_and_oversized_files() {
    use std::{fs, os::unix::fs::symlink, time::SystemTime};
    let dir = std::env::temp_dir().join(format!(
        "flux-config-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("config.toml");
    let link = dir.join("link.toml");
    fs::write(&file, "[terminal]\nfont_size = 16").unwrap();
    assert_eq!(load(&file).unwrap().font_size, 16.0);
    symlink(&file, &link).unwrap();
    assert!(load(&link).is_err());
    assert!(load(&dir).is_err());
    let mut bytes = vec![b' '; MAX_CONFIG_BYTES];
    bytes[0] = b'#';
    fs::write(&file, &bytes).unwrap();
    assert_eq!(load(&file).unwrap(), AppConfig::default());
    bytes.push(b' ');
    fs::write(&file, &bytes).unwrap();
    assert_eq!(load(&file), Err("configuration exceeds 64 KiB".into()));
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn serializer_roundtrips_and_preserves_overrides() {
    let mut config = AppConfig::default();
    config.font_family = Some("Fixture Mono".into());
    config.font_size = 16.5;
    config.line_height = 1.35;
    config.padding = 12;
    config.cursor_style = CursorStyleConfig::Beam;
    config.scrollback_lines = 9000;
    config.shell = Some("/bin/bash".into());
    config.theme_preset = "tokyo-night".into();
    config.theme_overrides = vec![("accent".into(), "#010203".into())];
    config.theme = theme_with_overrides("tokyo-night", &config.theme_overrides).unwrap();
    config.ui.compact = false;
    config.ui.show_topbar = false;
    config.ui.pane_gap = 4;
    config.keybindings.new_tab = Shortcut::parse("Ctrl+Alt+T").unwrap();
    config.agent_endpoint = Some("https://example.invalid/v1/chat/completions".into());
    config.agent_model = Some("fixture-model".into());
    let text = to_toml(&config).unwrap();
    let parsed = parse_toml(&text).unwrap();
    assert_eq!(parsed, config);
    assert!(text.contains("[agent]"));
    assert!(!text.to_lowercase().contains("token ="));
    // Cambiar de preset conserva el override.
    let theme = theme_with_overrides("flux-light", &config.theme_overrides).unwrap();
    assert_eq!(Some(theme.accent), parse_hex_color("#010203"));
    // Valores inválidos de override se rechazan al serializar.
    config
        .theme_overrides
        .push(("nope".into(), "#ffffff".into()));
    assert!(to_toml(&config).is_err());
}

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )
))]
#[test]
fn save_writes_new_file_and_rejects_symlink() {
    use std::{fs, os::unix::fs::symlink, time::SystemTime};
    let dir = std::env::temp_dir().join(format!(
        "flux-config-save-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("nested/config.toml");
    let mut config = AppConfig {
        font_size: 19.0,
        ..AppConfig::default()
    };
    save(&path, &config).unwrap();
    assert_eq!(load(&path).unwrap(), config);
    config.font_size = 20.0;
    save(&path, &config).unwrap();
    assert_eq!(load(&path).unwrap().font_size, 20.0);
    let link = dir.join("link.toml");
    symlink(&path, &link).unwrap();
    assert!(save(&link, &config).is_err());
    assert_eq!(load(&path).unwrap(), config);
    // Los temporales no quedan en el directorio.
    let names: Vec<_> = fs::read_dir(dir.join("nested"))
        .unwrap()
        .filter_map(|entry| {
            entry
                .ok()
                .map(|e| e.file_name().to_string_lossy().into_owned())
        })
        .collect();
    assert_eq!(names, vec!["config.toml".to_string()]);
    fs::remove_dir_all(dir).unwrap();
}
