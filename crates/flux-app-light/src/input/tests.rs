use super::*;

/// Combinación de UI esperada por la plataforma: Ctrl+Shift en Linux, Cmd+Shift
/// en macOS (donde además Shift es opcional en letras).
#[cfg(target_os = "macos")]
fn ui_combo() -> ModifiersState {
    ModifiersState::SUPER | ModifiersState::SHIFT
}

#[cfg(not(target_os = "macos"))]
fn ui_combo() -> ModifiersState {
    ModifiersState::CONTROL | ModifiersState::SHIFT
}

/// Modificador de UI sin Shift (Cmd en macOS, Ctrl en Linux).
#[cfg(target_os = "macos")]
fn ui_plain() -> ModifiersState {
    ModifiersState::SUPER
}

#[cfg(not(target_os = "macos"))]
fn ui_plain() -> ModifiersState {
    ModifiersState::CONTROL
}

#[test]
fn palette_shortcut_is_reserved_for_the_ui() {
    let press = ElementState::Pressed;
    let combo = ui_combo();
    let key = char_key("P");
    assert!(
        crate::config::Keybindings::default()
            .command_palette
            .matches(&key, press, false, combo)
    );
    assert!(
        crate::config::Keybindings::default()
            .command_palette
            .matches(&char_key("p"), press, false, combo)
    );
    assert!(
        !crate::config::Keybindings::default()
            .command_palette
            .matches(&key, press, true, combo)
    );
    assert!(
        !crate::config::Keybindings::default()
            .command_palette
            .matches(&key, ElementState::Released, false, combo)
    );
    assert!(
        !crate::config::Keybindings::default()
            .command_palette
            .matches(&key, press, false, combo | ModifiersState::ALT)
    );
    assert!(
        !crate::config::Keybindings::default()
            .command_palette
            .matches(&key, press, false, ModifiersState::CONTROL)
    );
    assert_eq!(map_keystroke(&key, Some("P"), combo), None);
    assert_eq!(
        map_keystroke(&key, Some("P"), ModifiersState::SHIFT),
        bytes(b"P")
    );
}

#[test]
fn blocks_shortcut_reserves_only_the_shifted_ctrl_b() {
    let press = ElementState::Pressed;
    let ctrl = ui_plain();
    let combo = ui_combo();
    for letter in ["b", "B"] {
        let key = char_key(letter);
        assert!(
            crate::config::Keybindings::default()
                .blocks
                .matches(&key, press, false, combo)
        );
        assert!(
            !crate::config::Keybindings::default()
                .blocks
                .matches(&key, press, true, combo)
        );
        assert!(!crate::config::Keybindings::default().blocks.matches(
            &key,
            ElementState::Released,
            false,
            combo
        ));
        // En Linux Ctrl+B es entrada de la PTY (el gesto exige Shift). En
        // macOS Cmd+B y Cmd+Shift+B son el mismo gesto.
        let matches_without_shift = crate::config::Keybindings::default()
            .blocks
            .matches(&key, press, false, ctrl);
        if cfg!(target_os = "macos") {
            assert!(matches_without_shift);
        } else {
            assert!(!matches_without_shift);
        }
        // Ctrl+<letra> es entrada de la PTY en ambas plataformas (en macOS
        // Ctrl nunca es gesto de UI).
        assert_eq!(
            map_keystroke(&key, Some("\x02"), ModifiersState::CONTROL),
            bytes(b"\x02")
        );
        assert_eq!(map_keystroke(&key, Some(letter), combo), None);
    }
}

#[test]
fn live_dec_cursor_mode_uses_ss3() {
    let empty = ModifiersState::empty();
    for (key, byte) in [
        (NamedKey::ArrowUp, b'A'),
        (NamedKey::ArrowDown, b'B'),
        (NamedKey::ArrowRight, b'C'),
        (NamedKey::ArrowLeft, b'D'),
        (NamedKey::Home, b'H'),
        (NamedKey::End, b'F'),
    ] {
        assert_eq!(cursor_key(&Key::Named(key), empty), Some(byte));
        assert_eq!(cursor_bytes(byte, true), [0x1b, b'O', byte]);
        assert_eq!(cursor_bytes(byte, false), [0x1b, b'[', byte]);
    }
}

fn char_key(s: &str) -> Key {
    Key::Character(s.into())
}

fn bytes(v: &[u8]) -> Option<Vec<u8>> {
    Some(v.to_vec())
}

/// El espacio se envía una sola vez, con o sin `text` producido.
#[test]
fn space_se_envia_una_sola_vez() {
    let empty = ModifiersState::empty();
    // Backend que no produce text: el nombre genera el espacio.
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Space), None, empty),
        bytes(b" ")
    );
    // Backend que produce text `" "`: no se duplica.
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Space), Some(" "), empty),
        bytes(b" ")
    );
}

/// Regresión del fallo confirmado: la secuencia `u áñ 世界` debe llegar
/// completa a la PTY (antes los espacios se perdían: `uáñ世界`).
#[test]
fn regresion_espacios_en_frase_mixta() {
    let seq = [
        (char_key("u"), Some("u")),
        (Key::Named(NamedKey::Space), None),
        (char_key("á"), Some("á")),
        (char_key("ñ"), Some("ñ")),
        (Key::Named(NamedKey::Space), Some(" ")),
        (char_key("世"), Some("世")),
        (char_key("界"), Some("界")),
    ];
    let out: Vec<u8> = seq
        .iter()
        .filter_map(|(k, t)| map_keystroke(k, *t, ModifiersState::empty()))
        .flatten()
        .collect();
    assert_eq!(String::from_utf8(out).unwrap(), "u áñ 世界");
}

/// Ctrl+C/D/Z y Ctrl+A/E/U/L/W (readline); minúsculas normalizadas;
/// Ctrl+otra tecla sin mapear no envía nada; Ctrl+Alt cae al texto.
#[test]
fn ctrl_c_d_z_y_readline() {
    let ctrl = ModifiersState::CONTROL;
    assert_eq!(
        map_keystroke(&char_key("c"), Some("c"), ctrl),
        bytes(b"\x03")
    );
    assert_eq!(
        map_keystroke(&char_key("D"), Some("D"), ctrl),
        bytes(b"\x04")
    );
    assert_eq!(
        map_keystroke(&char_key("z"), Some("z"), ctrl),
        bytes(b"\x1a")
    );
    assert_eq!(
        map_keystroke(&char_key("a"), Some("a"), ctrl),
        bytes(b"\x01")
    );
    assert_eq!(
        map_keystroke(&char_key("e"), Some("e"), ctrl),
        bytes(b"\x05")
    );
    assert_eq!(
        map_keystroke(&char_key("u"), Some("u"), ctrl),
        bytes(b"\x15")
    );
    assert_eq!(
        map_keystroke(&char_key("l"), Some("l"), ctrl),
        bytes(b"\x0c")
    );
    assert_eq!(
        map_keystroke(&char_key("w"), Some("w"), ctrl),
        bytes(b"\x17")
    );
    assert_eq!(
        map_keystroke(&char_key("x"), Some("x"), ctrl),
        bytes(b"\x18")
    );
    let ctrl_alt = ModifiersState::CONTROL | ModifiersState::ALT;
    assert_eq!(
        map_keystroke(&char_key("c"), Some("c"), ctrl_alt),
        bytes(b"c")
    );
}

/// Navegación: flechas/Home/End/Página/Supr/retroceso/Tab/Enter/Esc en
/// CSI normal; Shift no cambia el código; Ctrl/Alt en flechas sin mapear
/// (pendiente de protocolo, no se adivina).
#[test]
fn navegacion_flechas_y_nombradas() {
    let empty = ModifiersState::empty();
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::ArrowLeft), None, empty),
        bytes(b"\x1b[D")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::ArrowRight), None, empty),
        bytes(b"\x1b[C")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::ArrowUp), None, empty),
        bytes(b"\x1b[A")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::ArrowDown), None, empty),
        bytes(b"\x1b[B")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Home), None, empty),
        bytes(b"\x1b[H")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::End), None, empty),
        bytes(b"\x1b[F")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::PageUp), None, empty),
        bytes(b"\x1b[5~")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::PageDown), None, empty),
        bytes(b"\x1b[6~")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Delete), None, empty),
        bytes(b"\x1b[3~")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Backspace), None, empty),
        bytes(&[0x7f])
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Tab), None, empty),
        bytes(b"\t")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Enter), None, empty),
        bytes(b"\r")
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Escape), None, empty),
        bytes(&[0x1b])
    );

    // Shift en flechas: mismo CSI normal.
    let shift = ModifiersState::SHIFT;
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::ArrowUp), None, shift),
        bytes(b"\x1b[A")
    );
    // Ctrl/Alt en flechas: sin mapear hasta tener API de modo.
    assert_eq!(
        map_keystroke(
            &Key::Named(NamedKey::ArrowLeft),
            None,
            ModifiersState::CONTROL
        ),
        None
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::ArrowLeft), None, ModifiersState::ALT),
        None
    );
}

/// UTF-8 sin duplicación: texto una sola vez; teclas nombradas descartan
/// su `text`; sin texto o texto vacío no se envía nada.
#[test]
fn unicode_sin_duplicar() {
    let empty = ModifiersState::empty();
    assert_eq!(
        map_keystroke(&char_key("ñ"), Some("ñ"), empty),
        bytes("ñ".as_bytes())
    );
    assert_eq!(
        map_keystroke(&char_key("世"), Some("世"), empty),
        bytes("世".as_bytes())
    );
    // Enter nombrado: su text "\r" se descarta y se envía una sola vez.
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Enter), Some("\r"), empty),
        bytes(b"\r")
    );
    // Character sin texto producido: nada.
    assert_eq!(map_keystroke(&char_key("F5"), None, empty), None);
    // Texto vacío: nada.
    assert_eq!(map_keystroke(&char_key("a"), Some(""), empty), None);
    // Tecla nombrada sin mapear: nada.
    assert_eq!(map_keystroke(&Key::Named(NamedKey::F5), None, empty), None);
}

/// Gestos de clipboard: Ctrl+Shift+C/V los consume la UI (no producen
/// bytes para la PTY); Ctrl+C sin Shift sigue intacto (0x03).
#[test]
fn gestos_clipboard_y_ctrl_c_intacto() {
    let mods_cs = ui_combo();
    let mods_c = ModifiersState::CONTROL;
    let pressed = ElementState::Pressed;
    let copy = char_key("c");
    let paste = char_key("v");
    assert!(copy_shortcut(&copy, pressed, false, mods_cs));
    assert!(paste_shortcut(&paste, pressed, false, mods_cs));
    assert!(
        !copy_shortcut(&copy, pressed, false, mods_c),
        "Ctrl+C sin Shift no es gesto"
    );
    assert!(!paste_shortcut(&paste, pressed, false, mods_c));
    // El combo no produce bytes para la PTY...
    assert_eq!(map_keystroke(&char_key("c"), None, mods_cs), None);
    assert_eq!(map_keystroke(&char_key("v"), Some("V"), mods_cs), None);
    // ...y Ctrl+C intacto: 0x03.
    assert_eq!(map_keystroke(&char_key("c"), None, mods_c), bytes(b"\x03"));
    // Release: no es gesto.
    assert!(!copy_shortcut(
        &copy,
        ElementState::Released,
        false,
        mods_cs
    ));
}

/// Gestos de pestañas: solo Press y sin repeat; Ctrl+Shift+T/W y
/// Ctrl+PageUp/PageDown no producen bytes para la PTY; Ctrl+W y Ctrl+C
/// sin Shift intactos.
#[test]
fn search_toggle_is_not_terminal_input() {
    let key = char_key("S");
    let combo = ui_combo();
    let press = ElementState::Pressed;
    assert!(
        crate::config::Keybindings::default()
            .search
            .matches(&key, press, false, combo)
    );
    assert!(
        !crate::config::Keybindings::default()
            .search
            .matches(&key, press, true, combo)
    );
    assert!(!crate::config::Keybindings::default().search.matches(
        &key,
        ElementState::Released,
        false,
        combo
    ));
    assert!(!crate::config::Keybindings::default().search.matches(
        &key,
        press,
        false,
        ModifiersState::CONTROL
    ));
    assert!(!crate::config::Keybindings::default().search.matches(
        &key,
        press,
        false,
        combo | ModifiersState::ALT
    ));
    assert_eq!(map_keystroke(&key, Some("S"), combo), None);
    assert_eq!(
        map_keystroke(&key, Some("S"), ModifiersState::SHIFT),
        bytes(b"S")
    );
}

#[test]
fn ime_commit_is_exact_utf8() {
    assert_eq!(ime_commit_bytes(""), None);
    assert_eq!(ime_commit_bytes("漢字 é"), bytes("漢字 é".as_bytes()));
}

#[test]
fn gestos_mux_no_llegan_a_la_pty_y_ctrl_z_se_conserva() {
    let mods = ui_combo();
    let shortcuts = [
        (
            move_tab_left_shortcut as fn(&Key, ElementState, bool, ModifiersState) -> bool,
            Key::Named(NamedKey::ArrowLeft),
        ),
        (move_tab_right_shortcut, Key::Named(NamedKey::ArrowRight)),
    ];
    for (shortcut, key) in shortcuts {
        assert!(shortcut(&key, ElementState::Pressed, false, mods));
        assert!(!shortcut(&key, ElementState::Pressed, true, mods));
        assert!(!shortcut(&key, ElementState::Released, false, mods));
        assert!(!shortcut(
            &key,
            ElementState::Pressed,
            false,
            ModifiersState::CONTROL
        ));
        assert_eq!(map_keystroke(&key, Some("text"), mods), None);
    }
    assert_eq!(
        map_keystroke(&char_key("z"), None, ModifiersState::CONTROL),
        bytes(&[0x1a])
    );
}

#[test]
fn gestos_de_tabs_solo_press_sin_repeat() {
    let ctrl_shift = ui_combo();
    let ctrl = ModifiersState::CONTROL;
    let pressed = ElementState::Pressed;
    assert!(crate::config::Keybindings::default().new_tab.matches(
        &char_key("T"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(
        !crate::config::Keybindings::default().new_tab.matches(
            &char_key("t"),
            pressed,
            true,
            ctrl_shift
        ),
        "repeat no re-dispara el gesto"
    );
    assert!(
        !crate::config::Keybindings::default().new_tab.matches(
            &char_key("t"),
            pressed,
            false,
            ctrl
        ),
        "sin Shift no es gesto"
    );
    assert!(!crate::config::Keybindings::default().new_tab.matches(
        &char_key("t"),
        ElementState::Released,
        false,
        ctrl_shift
    ));
    assert!(crate::config::Keybindings::default().close_tab.matches(
        &char_key("w"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(!crate::config::Keybindings::default().close_tab.matches(
        &char_key("w"),
        pressed,
        true,
        ctrl_shift
    ));
    assert!(prev_tab_shortcut(
        &Key::Named(NamedKey::PageUp),
        pressed,
        false,
        ui_plain()
    ));
    assert!(!prev_tab_shortcut(
        &Key::Named(NamedKey::PageUp),
        pressed,
        true,
        ui_plain()
    ));
    assert!(next_tab_shortcut(
        &Key::Named(NamedKey::PageDown),
        pressed,
        false,
        ui_plain()
    ));
    // Los gestos no producen bytes para la PTY...
    assert_eq!(map_keystroke(&char_key("t"), None, ctrl_shift), None);
    assert_eq!(map_keystroke(&char_key("w"), None, ctrl_shift), None);
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::PageUp), None, ctrl),
        None
    );
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::PageDown), None, ctrl),
        None
    );
    // ...y los combos de control sin Shift siguen intactos.
    assert_eq!(map_keystroke(&char_key("w"), None, ctrl), bytes(b"\x17"));
    assert_eq!(map_keystroke(&char_key("c"), None, ctrl), bytes(b"\x03"));
    // PageUp/PageDown sin Ctrl siguen emitiendo su CSI.
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::PageUp), None, ModifiersState::empty()),
        bytes(b"\x1b[5~")
    );
}

/// Gestos de paneles: Ctrl+Shift+E/O lado a lado y apilado, Ctrl+Shift+Q
/// cierra panel, Ctrl+Shift+PageUp/Down foco anterior/siguiente; todos
/// solo Press y sin repeat; no interfieren con pestañas (Ctrl+PageUp sin
/// Shift), Ctrl+C ni portapapeles.
#[test]
fn gestos_de_paneles_solo_press_sin_repeat() {
    let ctrl_shift = ui_combo();
    let ctrl = ModifiersState::CONTROL;
    let pressed = ElementState::Pressed;
    assert!(crate::config::Keybindings::default().split_right.matches(
        &char_key("E"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(crate::config::Keybindings::default().split_down.matches(
        &char_key("o"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(crate::config::Keybindings::default().close_pane.matches(
        &char_key("q"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(!crate::config::Keybindings::default().split_right.matches(
        &char_key("e"),
        pressed,
        true,
        ctrl_shift
    ));
    assert!(!crate::config::Keybindings::default().close_pane.matches(
        &char_key("q"),
        ElementState::Released,
        false,
        ctrl_shift
    ));
    assert!(focus_prev_panel_shortcut(
        &Key::Named(NamedKey::PageUp),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(focus_next_panel_shortcut(
        &Key::Named(NamedKey::PageDown),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(!focus_prev_panel_shortcut(
        &Key::Named(NamedKey::PageUp),
        pressed,
        true,
        ctrl_shift
    ));
    // Sin Shift: gestos de pestañas, no de paneles.
    assert!(prev_tab_shortcut(
        &Key::Named(NamedKey::PageUp),
        pressed,
        false,
        ui_plain()
    ));
    assert!(!focus_prev_panel_shortcut(
        &Key::Named(NamedKey::PageUp),
        pressed,
        false,
        ui_plain()
    ));
    assert!(!crate::config::Keybindings::default().split_right.matches(
        &char_key("e"),
        pressed,
        false,
        ctrl
    ));
    // Los gestos no producen bytes para la PTY...
    assert_eq!(map_keystroke(&char_key("e"), None, ctrl_shift), None);
    assert_eq!(map_keystroke(&char_key("o"), None, ctrl_shift), None);
    assert_eq!(map_keystroke(&char_key("q"), None, ctrl_shift), None);
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::PageUp), None, ctrl_shift),
        None
    );
    // ...y los combos de control sin Shift y el clipboard intactos.
    assert_eq!(map_keystroke(&char_key("c"), None, ctrl), bytes(b"\x03"));
    assert_eq!(map_keystroke(&char_key("v"), Some("V"), ctrl_shift), None);
    assert_eq!(
        map_keystroke(&char_key("e"), Some("e"), ctrl),
        bytes(b"\x05")
    );
}

/// Ctrl+Shift+R es de la UI (refresh manual) y no va a la PTY.
#[test]
fn refresh_solo_press_sin_repeat() {
    let ctrl_shift = ui_combo();
    let pressed = ElementState::Pressed;
    assert!(
        crate::config::Keybindings::default()
            .refresh_drawer
            .matches(&char_key("R"), pressed, false, ctrl_shift)
    );
    assert!(
        !crate::config::Keybindings::default()
            .refresh_drawer
            .matches(&char_key("r"), pressed, true, ctrl_shift)
    );
    assert!(
        !crate::config::Keybindings::default()
            .refresh_drawer
            .matches(&char_key("r"), pressed, false, ModifiersState::CONTROL)
    );
    assert_eq!(map_keystroke(&char_key("r"), None, ctrl_shift), None);
}

/// Ctrl+Shift+A abre el compositor y Ctrl+Enter sólo se reconoce en
/// Press y sin repeat (el envío no se repite ni viaja a la PTY).
#[cfg(all(feature = "agent-ui", target_os = "macos"))]
#[test]
fn atajo_del_agente_remapeado_no_captura_ctrl_i() {
    let config = crate::config::parse_toml("[keybindings]\nagent = \"Cmd+I\"").unwrap();
    let key = char_key("i");
    let pressed = ElementState::Pressed;
    assert!(
        config
            .keybindings
            .agent
            .matches(&key, pressed, false, ModifiersState::SUPER)
    );
    assert!(
        !config
            .keybindings
            .agent
            .matches(&key, pressed, false, ModifiersState::CONTROL)
    );
    assert_eq!(
        map_keystroke(&key, None, ModifiersState::CONTROL),
        bytes(b"\t")
    );
}

#[cfg(feature = "agent-ui")]
#[test]
fn gestos_composer_solo_press_sin_repeat() {
    let ctrl_shift = ui_combo();
    let pressed = ElementState::Pressed;
    assert!(crate::config::Keybindings::default().agent.matches(
        &char_key("A"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(!crate::config::Keybindings::default().agent.matches(
        &char_key("a"),
        pressed,
        true,
        ctrl_shift
    ));
    assert!(!crate::config::Keybindings::default().agent.matches(
        &char_key("a"),
        pressed,
        false,
        ModifiersState::CONTROL
    ));
    let ctrl = ModifiersState::CONTROL;
    assert!(composer_send_shortcut(
        &Key::Named(NamedKey::Enter),
        pressed,
        false,
        ctrl
    ));
    assert!(!composer_send_shortcut(
        &Key::Named(NamedKey::Enter),
        pressed,
        true,
        ctrl
    ));
    assert!(!composer_send_shortcut(
        &Key::Named(NamedKey::Enter),
        pressed,
        false,
        ctrl | ModifiersState::SHIFT
    ));
    assert!(!composer_send_shortcut(
        &char_key("a"),
        pressed,
        false,
        ctrl
    ));
}

/// Gestos del drawer: Ctrl+Shift+F es de la UI (no va a la PTY); las
/// teclas de navegación solo se reconocen en Press y sin repeat.
#[test]
fn gestos_del_drawer_solo_press_sin_repeat() {
    let ctrl_shift = ui_combo();
    let pressed = ElementState::Pressed;
    assert!(crate::config::Keybindings::default().toggle_drawer.matches(
        &char_key("F"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(crate::config::Keybindings::default().toggle_drawer.matches(
        &char_key("f"),
        pressed,
        false,
        ctrl_shift
    ));
    assert!(
        !crate::config::Keybindings::default().toggle_drawer.matches(
            &char_key("f"),
            pressed,
            true,
            ctrl_shift
        )
    );
    assert!(
        !crate::config::Keybindings::default().toggle_drawer.matches(
            &char_key("f"),
            ElementState::Released,
            false,
            ctrl_shift
        )
    );
    assert!(
        !crate::config::Keybindings::default().toggle_drawer.matches(
            &char_key("f"),
            pressed,
            false,
            ModifiersState::CONTROL
        )
    );
    // Ctrl+Shift+F no produce bytes para la PTY.
    assert_eq!(map_keystroke(&char_key("f"), None, ctrl_shift), None);
    // Navegación: solo Press y sin repeat.
    assert!(drawer_up(&Key::Named(NamedKey::ArrowUp), pressed, false));
    assert!(drawer_down(
        &Key::Named(NamedKey::ArrowDown),
        pressed,
        false
    ));
    assert!(drawer_right(
        &Key::Named(NamedKey::ArrowRight),
        pressed,
        false
    ));
    assert!(drawer_left(
        &Key::Named(NamedKey::ArrowLeft),
        pressed,
        false
    ));
    assert!(!drawer_right(
        &Key::Named(NamedKey::ArrowRight),
        pressed,
        true
    ));
    assert!(!drawer_up(&Key::Named(NamedKey::ArrowUp), pressed, true));
    assert!(!drawer_up(
        &Key::Named(NamedKey::ArrowUp),
        ElementState::Released,
        false
    ));
    assert!(drawer_enter(&Key::Named(NamedKey::Enter), pressed, false));
    assert!(drawer_parent(
        &Key::Named(NamedKey::Backspace),
        pressed,
        false
    ));
    assert!(drawer_escape(&Key::Named(NamedKey::Escape), pressed, false));
    assert!(!drawer_enter(&Key::Named(NamedKey::Enter), pressed, true));
    // El predicado de navegación no mira modificadores: el gating de
    // foco/teclas crudas vive en la app (drawer enfocado o no).
    assert!(drawer_up(&Key::Named(NamedKey::ArrowUp), pressed, false));
}
#[test]
fn ctrl_letters_map_to_control_bytes_including_v() {
    let ctrl = ModifiersState::CONTROL;
    for (letter, expected) in [
        ("v", 0x16u8),
        ("x", 0x18),
        ("r", 0x12),
        ("g", 0x07),
        ("p", 0x10),
        ("a", 0x01),
        ("z", 0x1a),
        ("w", 0x17),
    ] {
        assert_eq!(
            map_keystroke(&Key::Character(letter.into()), None, ctrl),
            Some(vec![expected]),
            "Ctrl+{letter}"
        );
    }
    // Ctrl+Space es NUL; Ctrl+Shift+V sigue siendo gesto de la UI.
    assert_eq!(
        map_keystroke(&Key::Named(NamedKey::Space), None, ctrl),
        Some(vec![0x00])
    );
    assert_eq!(
        map_keystroke(&Key::Character("V".into()), None, ui_combo()),
        None
    );
}

#[test]
fn scrollback_gesture_respeta_repeat_y_modificadores() {
    let press = ElementState::Pressed;
    let release = ElementState::Released;
    let shift = ModifiersState::SHIFT;
    let ctrl = ModifiersState::CONTROL;
    for (key, gesture) in [
        (NamedKey::PageUp, ScrollbackGesture::PageUp),
        (NamedKey::PageDown, ScrollbackGesture::PageDown),
        (NamedKey::Home, ScrollbackGesture::Top),
        (NamedKey::End, ScrollbackGesture::Bottom),
    ] {
        let key = Key::Named(key);
        assert_eq!(scrollback_gesture(&key, press, false, shift), Some(gesture));
        assert_eq!(scrollback_gesture(&key, press, true, shift), None);
        assert_eq!(scrollback_gesture(&key, release, false, shift), None);
        assert_eq!(scrollback_gesture(&key, press, false, ctrl | shift), None);
        assert_eq!(
            scrollback_gesture(&key, press, false, shift | ModifiersState::ALT),
            None
        );
        assert_eq!(
            scrollback_gesture(&key, press, false, shift | ModifiersState::SUPER),
            None
        );
        assert_eq!(scrollback_gesture(&key, press, false, ctrl), None);
    }
    let up = Key::Named(NamedKey::ArrowUp);
    let down = Key::Named(NamedKey::ArrowDown);
    assert_eq!(scrollback_gesture(&up, press, false, shift), None);
    assert_eq!(
        scrollback_gesture(&up, press, false, ctrl | shift),
        Some(ScrollbackGesture::LineUp)
    );
    assert_eq!(
        scrollback_gesture(&down, press, false, ctrl | shift),
        Some(ScrollbackGesture::LineDown)
    );
}

#[test]
fn settings_shortcut_solo_ctrl_coma_press_sin_repeat() {
    let press = ElementState::Pressed;
    let ctrl = ui_plain();
    let comma = char_key(",");
    assert!(settings_shortcut(&comma, press, false, ctrl));
    assert!(!settings_shortcut(&comma, press, true, ctrl));
    assert!(!settings_shortcut(
        &comma,
        ElementState::Released,
        false,
        ctrl
    ));
    assert!(!settings_shortcut(
        &comma,
        press,
        false,
        ModifiersState::empty()
    ));
    assert!(!settings_shortcut(
        &comma,
        press,
        false,
        ctrl | ModifiersState::SHIFT
    ));
    assert!(!settings_shortcut(
        &comma,
        press,
        false,
        ctrl | ModifiersState::ALT
    ));
    // El otro modificador principal (Ctrl en macOS, Super en Linux) no
    // activa el gesto de UI.
    #[cfg(target_os = "macos")]
    let other_primary = ModifiersState::CONTROL;
    #[cfg(not(target_os = "macos"))]
    let other_primary = ModifiersState::SUPER;
    assert!(!settings_shortcut(
        &comma,
        press,
        false,
        ctrl | other_primary
    ));
    assert!(!settings_shortcut(&char_key("."), press, false, ctrl));
}

#[test]
fn atajos_de_letra_exigen_modificadores_exactos() {
    let press = ElementState::Pressed;
    let mods = ui_combo();
    let copy = char_key("c");
    let paste = char_key("v");
    assert!(copy_shortcut(&copy, press, false, mods));
    assert!(paste_shortcut(&paste, press, false, mods));
    assert!(!copy_shortcut(
        &copy,
        press,
        false,
        mods | ModifiersState::ALT
    ));
    // El modificador principal ajeno (Ctrl en macOS, Super en Linux) no es
    // gesto de UI.
    #[cfg(target_os = "macos")]
    let other_primary = ModifiersState::CONTROL;
    #[cfg(not(target_os = "macos"))]
    let other_primary = ModifiersState::SUPER;
    assert!(!copy_shortcut(&copy, press, false, mods | other_primary));
    assert!(!paste_shortcut(&paste, press, false, ModifiersState::SHIFT));
    assert!(!copy_shortcut(&char_key("cv"), press, false, mods));
}
