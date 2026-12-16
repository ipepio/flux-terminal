//! Paleta nativa Flux, basada en el concepto visual.

use cosmic_text::Color;

pub const BG: Color = Color::rgb(0x11, 0x12, 0x14);
// Tokens del concepto reservados para superficies aún no diferenciadas.
pub const SURFACE: Color = Color::rgb(0x16, 0x17, 0x1a);
pub const PANEL: Color = Color::rgb(0x14, 0x15, 0x18);
pub const CHROME_BG: Color = Color::rgb(0x18, 0x19, 0x1c);
pub const HEADER_BG: Color = Color::rgb(0x19, 0x1a, 0x1e);
pub const HEADER_FOCUSED_BG: Color = Color::rgb(0x1d, 0x1b, 0x25);
pub const DRAWER_BG: Color = Color::rgb(0x17, 0x18, 0x1b);

pub const LINE: Color = Color::rgb(0x28, 0x2a, 0x30);
pub const PANE_BORDER: Color = Color::rgb(0x29, 0x2b, 0x31);
pub const FOCUS_BORDER: Color = Color::rgb(0x66, 0x5d, 0x90);
pub const ACCENT: Color = Color::rgb(0xa9, 0xa0, 0xf7);
pub const TAB_ACCENT: Color = Color::rgb(0xb0, 0xa5, 0xfc);
pub const SEL_BG: Color = Color::rgb(0x30, 0x2b, 0x41);
pub const SEL_FG: Color = Color::rgb(0xdf, 0xd7, 0xff);

pub const TEXT: Color = Color::rgb(0xd9, 0xdb, 0xe1);
pub const BRIGHT: Color = Color::rgb(0xf1, 0xf1, 0xf4);
pub const MUTED: Color = Color::rgb(0x77, 0x7b, 0x86);
pub const LINE_NUM: Color = Color::rgb(0x57, 0x5c, 0x69);
pub const DIM: Color = Color::rgb(0x8b, 0x8e, 0x99);
pub const GREEN: Color = Color::rgb(0x99, 0xce, 0xaa);
pub const YELLOW: Color = Color::rgb(0xe5, 0xc2, 0x8d);
pub const RED: Color = Color::rgb(0xe2, 0xa1, 0xa0);
// Acentos semánticos del concepto, distintos de los índices ANSI.
pub const BLUE: Color = Color::rgb(0xa9, 0xb9, 0xe8);
pub const ORANGE: Color = Color::rgb(0xd8, 0xaa, 0x89);
pub const CYAN: Color = Color::rgb(0x9a, 0xb9, 0xd4);
pub const MAGENTA: Color = Color::rgb(0xc2, 0xa5, 0xed);

pub const ANSI16: [Color; 16] = [
    CHROME_BG,
    RED,
    GREEN,
    YELLOW,
    Color::rgb(0x89, 0xa7, 0xe0),
    MAGENTA,
    Color::rgb(0x8e, 0xc5, 0xcf),
    TEXT,
    Color::rgb(0x57, 0x5c, 0x69),
    Color::rgb(0xf0, 0xb3, 0xb2),
    Color::rgb(0xb1, 0xe2, 0xc0),
    Color::rgb(0xf2, 0xd5, 0xa3),
    Color::rgb(0xa9, 0xc2, 0xf5),
    Color::rgb(0xd4, 0xbe, 0xff),
    Color::rgb(0xa7, 0xdc, 0xe6),
    BRIGHT,
];

const fn rgb(hex: u32) -> Color {
    Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

// Keep the token names, dark defaults, and override keys in one place.
macro_rules! theme_tokens {
    ($($name:ident = $value:expr),+ $(,)?) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct Theme {
            $(pub $name: Color,)+
            pub ansi16: [Color; 16],
        }

        impl Theme {
            pub const fn flux_dark() -> Self {
                Self { $($name: $value,)+ ansi16: ANSI16 }
            }

            pub fn apply_override(&mut self, key: &str, color: Color) -> bool {
                match key {
                    $(stringify!($name) => self.$name = color,)+
                    _ => {
                        let Some(index) = key.strip_prefix("ansi_") else { return false };
                        let slot = match index.as_bytes() {
                            [d @ b'0'..=b'9'] => d - b'0',
                            [b'1', d @ b'0'..=b'5'] => 10 + d - b'0',
                            _ => return false,
                        };
                        self.ansi16[usize::from(slot)] = color;
                    }
                }
                true
            }
        }
    };
}

theme_tokens! {
    bg = BG,
    outer_bg = rgb(0x0f1012),
    surface = SURFACE,
    panel = PANEL,
    topbar_bg = rgb(0x191a1d),
    crumb_bg = rgb(0x151619),
    chrome_bg = CHROME_BG,
    header_bg = HEADER_BG,
    header_focused_bg = HEADER_FOCUSED_BG,
    drawer_bg = DRAWER_BG,
    line = LINE,
    pane_border = PANE_BORDER,
    focus_border = FOCUS_BORDER,
    accent = ACCENT,
    tab_accent = TAB_ACCENT,
    sel_bg = SEL_BG,
    sel_fg = SEL_FG,
    text = TEXT,
    bright = BRIGHT,
    muted = MUTED,
    line_num = LINE_NUM,
    dim = DIM,
    green = GREEN,
    yellow = YELLOW,
    red = RED,
    blue = BLUE,
    orange = ORANGE,
    cyan = CYAN,
    magenta = MAGENTA,
}

impl Default for Theme {
    fn default() -> Self {
        Self::flux_dark()
    }
}

impl Theme {
    pub fn preset_names() -> &'static [&'static str] {
        &[
            "flux-dark",
            "tokyo-night",
            "catppuccin-mocha",
            "gruvbox-dark",
            "flux-light",
        ]
    }

    pub fn from_preset(name: &str) -> Option<Self> {
        // Surface ramp (outer, terminal, recessed, raised, focused), text
        // ramp (text, bright, secondary, muted), accent, selection and ANSI.
        let (surfaces, text, accent, selection, ansi) = match name {
            "flux-dark" => return Some(Self::flux_dark()),
            "tokyo-night" => (
                [0x16161e, 0x1a1b26, 0x1f2335, 0x24283b, 0x292e42],
                [0xc0caf5, 0xe0e7ff, 0xa9b1d6, 0x7d8ab8],
                0x7aa2f7,
                0x343f62,
                [
                    0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                    0x545c7e, 0xff899d, 0xb9f27c, 0xffc777, 0x8db0ff, 0xc7a9ff, 0xa4daff, 0xc0caf5,
                ],
            ),
            "catppuccin-mocha" => (
                [0x11111b, 0x1e1e2e, 0x181825, 0x26263b, 0x313244],
                [0xcdd6f4, 0xf5e0dc, 0xbac2de, 0x9399b2],
                0xcba6f7,
                0x45475a,
                [
                    0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
                    0x585b70, 0xf5a2b9, 0xb5eead, 0xfce9c7, 0xa1c4fc, 0xf7d3ee, 0xabecd9, 0xcdd6f4,
                ],
            ),
            "gruvbox-dark" => (
                [0x1d2021, 0x282828, 0x242424, 0x32302f, 0x3c3836],
                [0xebdbb2, 0xfbf1c7, 0xd5c4a1, 0xa89984],
                0xfabd2f,
                0x504945,
                [
                    0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
                    0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
                ],
            ),
            "flux-light" => (
                [0xe2e4ec, 0xfafafe, 0xeff0f6, 0xe8eaf3, 0xdedff2],
                [0x24263a, 0x151626, 0x494e65, 0x595e77],
                0x5541a0,
                0xdcd2fa,
                [
                    0x252731, 0x9a293c, 0x23633d, 0x80530a, 0x3056a2, 0x82419c, 0x176577, 0x6a6e83,
                    0x55596c, 0xb13047, 0x2a7548, 0x956012, 0x4267b4, 0x944fb1, 0x21768a, 0x797e92,
                ],
            ),
            _ => return None,
        };
        let [outer_bg, bg, panel, surface, header_focused_bg] = surfaces.map(rgb);
        let [text, bright, dim, muted] = text.map(rgb);
        let accent = rgb(accent);
        let ansi16 = ansi.map(rgb);
        Some(Self {
            bg,
            outer_bg,
            surface,
            panel,
            topbar_bg: surface,
            crumb_bg: panel,
            chrome_bg: surface,
            header_bg: surface,
            header_focused_bg,
            drawer_bg: panel,
            line: header_focused_bg,
            pane_border: header_focused_bg,
            focus_border: accent,
            accent,
            tab_accent: accent,
            sel_bg: rgb(selection),
            sel_fg: bright,
            text,
            bright,
            muted,
            line_num: muted,
            dim,
            green: ansi16[10],
            yellow: ansi16[11],
            red: ansi16[9],
            blue: ansi16[12],
            orange: ansi16[3],
            cyan: ansi16[14],
            magenta: ansi16[13],
            ansi16,
        })
    }
}

pub fn parse_hex_color(input: &str) -> Option<Color> {
    let hex = input.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_five_presets_are_distinct() {
        let names = Theme::preset_names();
        assert_eq!(names.len(), 5);
        assert_eq!(Theme::from_preset(names[0]), Some(Theme::default()));
        for (i, name) in names.iter().enumerate() {
            let theme = Theme::from_preset(name).unwrap();
            for previous in &names[..i] {
                assert_ne!(theme, Theme::from_preset(previous).unwrap());
            }
        }
        assert!(Theme::from_preset("Flux-Dark").is_none());
    }

    #[test]
    fn exact_hex_and_override_keys() {
        let color = parse_hex_color("#aBc012").unwrap();
        assert_eq!(color, rgb(0xabc012));
        for invalid in [
            "abc012",
            "#abc",
            "#12345678",
            "#gg0011",
            "#é2345",
            " #123456",
        ] {
            assert_eq!(parse_hex_color(invalid), None);
        }
        let mut theme = Theme::default();
        for key in ["bg", "outer_bg", "drawer_bg", "accent", "ansi_0", "ansi_15"] {
            assert!(theme.apply_override(key, color));
        }
        assert_eq!(
            (
                theme.bg,
                theme.drawer_bg,
                theme.accent,
                theme.ansi16[0],
                theme.ansi16[15]
            ),
            (color, color, color, color, color)
        );
        for key in ["ansi_01", "ansi_16", "ansi_-1", "BG", "unknown"] {
            assert!(!theme.apply_override(key, color));
        }
    }
}
