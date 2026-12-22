//! Mapa puro de entrada de terminal: tecla lógica + texto producido +
//! modificadores → bytes para la PTY. Separado de `winit`/ventanas para
//! probarse sin display ni procesos.
//!
//! Reglas:
//! - Las teclas nombradas se procesan por nombre y su `text` opcional se
//!   descarta (p. ej. el `"\r"` de Enter): el texto imprimible se manda una
//!   sola vez, sin duplicar.
//! - `Space` llega como tecla nombrada en Wayland/XWayland con XKB real; sin
//!   su caso el espacio se perdía (`u áñ 世界` → `uáñ世界`).
//! - Combos de control estilo readline (Ctrl+C/D/Z y Ctrl+A/B/E/U/L/W);
//!   Ctrl+Alt no es control puro y cae al texto.
//!
//! Cursor keys read the live mode of the focused PTY. Modified arrows other
//! than Shift are not implemented.

use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Tecla → bytes de terminal; `None` cuando no se envía nada. Solo teclas
/// presionadas (los releases no producen bytes).
pub fn keystroke_to_bytes(
    event: &KeyEvent,
    modifiers: ModifiersState,
    app_cursor: impl FnOnce() -> bool,
) -> Option<Vec<u8>> {
    if !event.state.is_pressed() {
        return None;
    }
    if let Some(final_byte) = cursor_key(&event.logical_key, modifiers) {
        return Some(cursor_bytes(final_byte, app_cursor()));
    }
    // macOS: Option es Meta aunque el layout produzca un carácter especial
    // (Option+e debe enviar ESC e, no "´").
    #[cfg(target_os = "macos")]
    if modifiers.alt_key() && !modifiers.control_key() && !modifiers.super_key() {
        use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
        if let Key::Character(ch) = event.key_without_modifiers() {
            let mut chars = ch.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && c.is_ascii()
            {
                return Some(vec![0x1b, c as u8]);
            }
        }
    }
    map_keystroke(&event.logical_key, event.text.as_deref(), modifiers)
}

/// Gesto de desplazamiento del histórico (solo pantalla normal, sin mouse
/// reporting): Shift+PageUp/PageDown, Shift+Home/End y Ctrl+Shift+Arriba/Abajo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollbackGesture {
    PageUp,
    PageDown,
    Top,
    Bottom,
    LineUp,
    LineDown,
}

pub fn scrollback_gesture(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> Option<ScrollbackGesture> {
    if !state.is_pressed() || repeat || modifiers.super_key() || modifiers.alt_key() {
        return None;
    }
    if !modifiers.shift_key() {
        return None;
    }
    let ctrl = modifiers.control_key();
    match key {
        Key::Named(NamedKey::PageUp) if !ctrl => Some(ScrollbackGesture::PageUp),
        Key::Named(NamedKey::PageDown) if !ctrl => Some(ScrollbackGesture::PageDown),
        Key::Named(NamedKey::Home) if !ctrl => Some(ScrollbackGesture::Top),
        Key::Named(NamedKey::End) if !ctrl => Some(ScrollbackGesture::Bottom),
        Key::Named(NamedKey::ArrowUp) if ctrl => Some(ScrollbackGesture::LineUp),
        Key::Named(NamedKey::ArrowDown) if ctrl => Some(ScrollbackGesture::LineDown),
        _ => None,
    }
}

fn cursor_key(key: &Key, modifiers: ModifiersState) -> Option<u8> {
    if !plain_arrows(modifiers) {
        return None;
    }
    match key {
        Key::Named(NamedKey::ArrowUp) => Some(b'A'),
        Key::Named(NamedKey::ArrowDown) => Some(b'B'),
        Key::Named(NamedKey::ArrowRight) => Some(b'C'),
        Key::Named(NamedKey::ArrowLeft) => Some(b'D'),
        Key::Named(NamedKey::End) => Some(b'F'),
        Key::Named(NamedKey::Home) => Some(b'H'),
        _ => None,
    }
}

pub(crate) fn cursor_bytes(final_byte: u8, app_cursor: bool) -> Vec<u8> {
    vec![0x1b, if app_cursor { b'O' } else { b'[' }, final_byte]
}

/// Mapeo puro con modo por defecto (CSI normal).
fn map_keystroke(key: &Key, text: Option<&str>, modifiers: ModifiersState) -> Option<Vec<u8>> {
    if let Some(final_byte) = cursor_key(key, modifiers) {
        return Some(cursor_bytes(final_byte, false));
    }
    // El modificador de UI (Cmd en macOS, Super en Linux) no escribe en la
    // PTY: si un gesto de UI no lo consumió, se descarta en vez de mandar
    // texto.
    if modifiers.contains(ModifiersState::SUPER) {
        return None;
    }
    match key {
        Key::Named(NamedKey::Enter) => return Some(b"\r".to_vec()),
        // Corrección confirmada con XKB real: Space es tecla nombrada y su
        // `text` (a veces `Some(" ")`) no debe enviarse además. Ctrl+Space
        // (sin Alt) es NUL clásico de terminal.
        Key::Named(NamedKey::Space) => {
            if modifiers.contains(ModifiersState::CONTROL)
                && !modifiers.contains(ModifiersState::ALT)
            {
                return Some(vec![0x00]);
            }
            return Some(b" ".to_vec());
        }
        Key::Named(NamedKey::Backspace) => return Some(vec![0x7f]),
        Key::Named(NamedKey::Tab) => return Some(b"\t".to_vec()),
        Key::Named(NamedKey::Escape) => return Some(vec![0x1b]),
        Key::Named(NamedKey::Delete) => return Some(b"\x1b[3~".to_vec()),
        // Ctrl+PageUp/PageDown son gestos de pestañas de la UI: no se
        // envían a la PTY.
        Key::Named(NamedKey::PageUp) if !modifiers.contains(ModifiersState::CONTROL) => {
            return Some(b"\x1b[5~".to_vec());
        }
        Key::Named(NamedKey::PageDown) if !modifiers.contains(ModifiersState::CONTROL) => {
            return Some(b"\x1b[6~".to_vec());
        }
        Key::Character(_) => {}
        _ => return None,
    }

    // Combos de control (readline) sin duplicar el texto.
    let control_only =
        modifiers.contains(ModifiersState::CONTROL) && !modifiers.contains(ModifiersState::ALT);
    if control_only && let Key::Character(ch) = key {
        // Los gestos de la UI no van a la PTY, ni siquiera en repeat.
        // Ctrl+C/W/Z sin Shift mantienen los combos de control.
        if modifiers.contains(ModifiersState::SHIFT)
            && matches!(
                ch.to_ascii_lowercase().as_str(),
                "c" | "v" | "t" | "w" | "e" | "o" | "q" | "f" | "r" | "s" | "z" | "n" | "p" | "b"
            )
        {
            return None;
        }
        // Ctrl+Shift+A lo captura solo el compositor del agente (opt-in
        // `agent-ui`); el build por defecto queda 100% intacto.
        #[cfg(feature = "agent-ui")]
        if modifiers.contains(ModifiersState::SHIFT) && ch.to_ascii_lowercase().as_str() == "a" {
            return None;
        }
        // Cualquier letra ASCII con Ctrl produce su código de control
        // (Ctrl+V = 0x16 permite pegar texto/imágenes en TUIs como Pi).
        let mut chars = ch.chars();
        if let (Some(letter), None) = (chars.next(), chars.next())
            && letter.is_ascii_alphabetic()
        {
            return Some(vec![(letter.to_ascii_lowercase() as u8) & 0x1f]);
        }
        return None;
    }

    // Texto imprimible: una sola vez.
    text.map(|t| t.as_bytes().to_vec())
        .filter(|bytes| !bytes.is_empty())
}

/// Flechas sin Ctrl/Alt/Super (Shift se permite: selección futura, mismo CSI).
fn plain_arrows(modifiers: ModifiersState) -> bool {
    !modifiers.contains(ModifiersState::CONTROL)
        && !modifiers.contains(ModifiersState::ALT)
        && !modifiers.contains(ModifiersState::SUPER)
}

/// Gesto de salida: Cmd+Q en macOS (no hay menú de aplicación que lo capture).
#[cfg(target_os = "macos")]
pub fn quit_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    state.is_pressed()
        && !repeat
        && ui_only(modifiers)
        && !modifiers.shift_key()
        && matches!(key, Key::Character(ch) if ch.chars().count() == 1
            && ch.chars().next().is_some_and(|c| c.eq_ignore_ascii_case(&'q')))
}

/// Gesto de copia: Ctrl+Shift+C (la UI lo consume; no va a la PTY).
/// Solo en Press y sin repeat (el repeat no re-dispara gestos).
/// Atajo fijo de preferencias: Ctrl+, (sin Shift/Alt/Super).
pub fn settings_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    state.is_pressed()
        && !repeat
        && ui_only(modifiers)
        && !modifiers.shift_key()
        && matches!(key, Key::Character(ch) if ch == ",")
}

pub fn copy_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    letter_shortcut(key, state, repeat, modifiers, 'c')
}

/// Gesto de pegado: Ctrl+Shift+V (la UI lo consume; no va a la PTY).
pub fn paste_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    letter_shortcut(key, state, repeat, modifiers, 'v')
}

/// El commit IME entrega el texto UTF-8 exacto una sola vez.
pub fn ime_commit_bytes(text: &str) -> Option<Vec<u8>> {
    (!text.is_empty()).then(|| text.as_bytes().to_vec())
}

/// Gesto de pestaña anterior: Ctrl+PageUp (sin Shift: con Shift es foco de
/// panel).
pub fn prev_tab_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    page_shortcut(
        key,
        state,
        repeat,
        modifiers,
        NamedKey::PageUp,
        ModifiersState::CONTROL,
    )
}

/// Gesto de pestaña siguiente: Ctrl+PageDown (sin Shift).
pub fn next_tab_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    page_shortcut(
        key,
        state,
        repeat,
        modifiers,
        NamedKey::PageDown,
        ModifiersState::CONTROL,
    )
}

/// Gesto de foco de panel anterior: Ctrl+Shift+PageUp.
pub fn focus_prev_panel_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    page_shortcut(
        key,
        state,
        repeat,
        modifiers,
        NamedKey::PageUp,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    )
}

/// Gesto de foco de panel siguiente: Ctrl+Shift+PageDown.
pub fn focus_next_panel_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    page_shortcut(
        key,
        state,
        repeat,
        modifiers,
        NamedKey::PageDown,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    )
}

pub fn move_tab_left_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    page_shortcut(
        key,
        state,
        repeat,
        modifiers,
        NamedKey::ArrowLeft,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    )
}

pub fn move_tab_right_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    page_shortcut(
        key,
        state,
        repeat,
        modifiers,
        NamedKey::ArrowRight,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    )
}

/// Modificador principal de los gestos de UI: Cmd en macOS, Ctrl en el resto.
/// Nunca se acepta el otro (Ctrl en macOS es de la PTY, Super en Linux no es
/// un gesto de Flux).
#[cfg(target_os = "macos")]
pub fn ui_only(modifiers: ModifiersState) -> bool {
    modifiers.super_key() && !modifiers.control_key() && !modifiers.alt_key()
}

#[cfg(not(target_os = "macos"))]
pub fn ui_only(modifiers: ModifiersState) -> bool {
    modifiers.control_key() && !modifiers.super_key() && !modifiers.alt_key()
}

/// Modificador principal de UI sin Shift: Cmd en macOS, Ctrl en el resto.
/// Solo lo usan las pruebas: en producción el criterio es [`ui_only`].
#[cfg(all(test, target_os = "macos"))]
pub fn ui_primary() -> ModifiersState {
    ModifiersState::SUPER
}

#[cfg(all(test, not(target_os = "macos")))]
pub fn ui_primary() -> ModifiersState {
    ModifiersState::CONTROL
}

/// Traduce los modificadores "de UI" escritos como Ctrl en la tabla de gestos
/// fijos al modificador real de la plataforma.
fn platform_ui_mods(mods: ModifiersState) -> ModifiersState {
    #[cfg(target_os = "macos")]
    {
        let mut out = ModifiersState::empty();
        if mods.contains(ModifiersState::CONTROL) {
            out |= ModifiersState::SUPER;
        }
        if mods.contains(ModifiersState::SHIFT) {
            out |= ModifiersState::SHIFT;
        }
        out
    }
    #[cfg(not(target_os = "macos"))]
    {
        mods
    }
}

fn letter_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
    ch: char,
) -> bool {
    if state != ElementState::Pressed || repeat || !ui_only(modifiers) {
        return false;
    }
    // En Linux el gesto es siempre Ctrl+Shift+<letra> (Ctrl+<letra> es de la
    // PTY). En macOS Shift es opcional: Cmd+C y Cmd+Shift+C son lo mismo.
    #[cfg(not(target_os = "macos"))]
    if !modifiers.shift_key() {
        return false;
    }
    matches!(key, Key::Character(c)
        if c.chars().count() == 1
            && c.chars().next().is_some_and(|c0| c0.eq_ignore_ascii_case(&ch)))
}

fn page_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
    named: NamedKey,
    mods: ModifiersState,
) -> bool {
    if state != ElementState::Pressed || repeat || modifiers != platform_ui_mods(mods) {
        return false;
    }
    matches!(key, Key::Named(n) if *n == named)
}

/// Gesto de envío del compositor: Ctrl+Enter (sólo aprueba desde Preview;
/// fuera de él no ejecuta nada y no va a la PTY). Solo existe con
/// `agent-ui`.
#[cfg(feature = "agent-ui")]
pub fn composer_send_shortcut(
    key: &Key,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
) -> bool {
    modifiers.contains(ModifiersState::CONTROL)
        && !modifiers.contains(ModifiersState::ALT)
        && !modifiers.contains(ModifiersState::SHIFT)
        && matches!(key, Key::Named(NamedKey::Enter))
        && state == ElementState::Pressed
        && !repeat
}

/// Teclas de navegación del drawer: solo se consumen con el cajón
/// explícitamente enfocado (el gating vive en la app); sin Ctrl/Alt y sin
/// repeat.
fn drawer_key(key: &Key, state: ElementState, repeat: bool, named: NamedKey) -> bool {
    if state != ElementState::Pressed || repeat {
        return false;
    }
    matches!(key, Key::Named(n) if *n == named)
}

pub fn drawer_up(key: &Key, state: ElementState, repeat: bool) -> bool {
    drawer_key(key, state, repeat, NamedKey::ArrowUp)
}

pub fn drawer_down(key: &Key, state: ElementState, repeat: bool) -> bool {
    drawer_key(key, state, repeat, NamedKey::ArrowDown)
}

/// ArrowRight: expande la carpeta del cursor (o baja al primer hijo).
pub fn drawer_right(key: &Key, state: ElementState, repeat: bool) -> bool {
    drawer_key(key, state, repeat, NamedKey::ArrowRight)
}

/// ArrowLeft: colapsa la carpeta expandida o sube al padre directo.
pub fn drawer_left(key: &Key, state: ElementState, repeat: bool) -> bool {
    drawer_key(key, state, repeat, NamedKey::ArrowLeft)
}

pub fn drawer_enter(key: &Key, state: ElementState, repeat: bool) -> bool {
    if state != ElementState::Pressed || repeat {
        return false;
    }
    matches!(key, Key::Named(NamedKey::Enter))
}

pub fn drawer_parent(key: &Key, state: ElementState, repeat: bool) -> bool {
    if state != ElementState::Pressed || repeat {
        return false;
    }
    matches!(key, Key::Named(NamedKey::Backspace))
}

pub fn drawer_escape(key: &Key, state: ElementState, repeat: bool) -> bool {
    if state != ElementState::Pressed || repeat {
        return false;
    }
    matches!(key, Key::Named(NamedKey::Escape))
}

#[cfg(test)]
mod tests;
