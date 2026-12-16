//! Codificación pura de eventos de ratón para el protocolo de la VT:
//! SGR (1006) y el fallback clásico X10. Las coordenadas de entrada son
//! celdas 0-based relativas al panel; en el cable son 1-based.

pub const BTN_LEFT: u8 = 0;
pub const BTN_MIDDLE: u8 = 1;
pub const BTN_RIGHT: u8 = 2;
pub const BTN_NONE: u8 = 3;
pub const BTN_WHEEL_UP: u8 = 64;
pub const BTN_WHEEL_DOWN: u8 = 65;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouseMods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl MouseMods {
    fn bits(self) -> u16 {
        u16::from(self.shift) * 4 + u16::from(self.alt) * 8 + u16::from(self.ctrl) * 16
    }
}

/// `motion` añade el bit 32 de arrastre/movimiento. `pressed=false` solo tiene
/// sentido para botones (no rueda/movimiento): SGR usa el sufijo `m` y X10 el
/// código 3.
pub fn encode(
    sgr: bool,
    button: u8,
    pressed: bool,
    motion: bool,
    col0: usize,
    row0: usize,
    mods: MouseMods,
) -> Vec<u8> {
    let mut code = u16::from(button);
    if motion {
        code += 32;
    }
    if sgr {
        code += mods.bits();
        let suffix = if pressed { 'M' } else { 'm' };
        return format!("\x1b[<{code};{};{}{suffix}", col0 + 1, row0 + 1).into_bytes();
    }
    let raw = if pressed {
        code + mods.bits()
    } else {
        3 + mods.bits()
    };
    let c1 = (32 + raw).min(255) as u8;
    let cx = (32 + (col0 + 1).min(223)) as u8;
    let cy = (32 + (row0 + 1).min(223)) as u8;
    vec![0x1b, b'[', b'M', c1, cx, cy]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_press_release_wheel_drag_hover() {
        let none = MouseMods::default();
        assert_eq!(
            encode(true, BTN_LEFT, true, false, 4, 2, none),
            b"\x1b[<0;5;3M"
        );
        assert_eq!(
            encode(true, BTN_LEFT, false, false, 4, 2, none),
            b"\x1b[<0;5;3m"
        );
        assert_eq!(
            encode(true, BTN_RIGHT, true, false, 0, 0, none),
            b"\x1b[<2;1;1M"
        );
        assert_eq!(
            encode(true, BTN_WHEEL_UP, true, false, 10, 7, none),
            b"\x1b[<64;11;8M"
        );
        assert_eq!(
            encode(true, BTN_WHEEL_DOWN, true, false, 10, 7, none),
            b"\x1b[<65;11;8M"
        );
        assert_eq!(
            encode(true, BTN_LEFT, true, true, 3, 3, none),
            b"\x1b[<32;4;4M"
        );
        assert_eq!(
            encode(true, BTN_NONE, true, true, 3, 3, none),
            b"\x1b[<35;4;4M"
        );
        let mods = MouseMods {
            shift: true,
            alt: true,
            ctrl: true,
        };
        assert_eq!(
            encode(true, BTN_LEFT, true, false, 0, 0, mods),
            b"\x1b[<28;1;1M"
        );
    }

    #[test]
    fn x10_fallback_and_clamping() {
        let none = MouseMods::default();
        assert_eq!(
            encode(false, BTN_LEFT, true, false, 0, 0, none),
            vec![0x1b, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(
            encode(false, BTN_LEFT, false, false, 0, 0, none),
            vec![0x1b, b'[', b'M', 35, 33, 33]
        );
        assert_eq!(
            encode(false, BTN_WHEEL_UP, true, false, 10, 7, none),
            vec![0x1b, b'[', b'M', 96, 43, 40]
        );
        // Coordenadas fuera del rango X10 se saturan a 223 (byte 255).
        let far = encode(false, BTN_LEFT, true, false, 500, 500, none);
        assert_eq!(far[3], 32);
        assert_eq!(far[4], 255);
        assert_eq!(far[5], 255);
    }

    #[test]
    fn modificadores_individuales_release_y_hover() {
        let shift = MouseMods {
            shift: true,
            ..MouseMods::default()
        };
        let alt = MouseMods {
            alt: true,
            ..MouseMods::default()
        };
        let ctrl = MouseMods {
            ctrl: true,
            ..MouseMods::default()
        };
        assert_eq!(
            encode(true, BTN_LEFT, true, false, 0, 0, shift),
            b"\x1b[<4;1;1M"
        );
        assert_eq!(
            encode(true, BTN_LEFT, true, false, 0, 0, alt),
            b"\x1b[<8;1;1M"
        );
        assert_eq!(
            encode(true, BTN_LEFT, false, false, 0, 0, ctrl),
            b"\x1b[<16;1;1m"
        );
        assert_eq!(
            encode(true, BTN_NONE, true, true, 1, 1, shift),
            b"\x1b[<39;2;2M"
        );
        let mods = MouseMods {
            alt: true,
            ctrl: true,
            ..MouseMods::default()
        };
        assert_eq!(
            encode(false, BTN_LEFT, false, false, 0, 0, mods),
            vec![0x1b, b'[', b'M', 59, 33, 33]
        );
    }
}
