//! Resolución de colores ANSI/truecolor y de los colores de una celda.

use cosmic_text::Color;
use flux_terminal::{CellColor, SnapshotCell};

use crate::theme::Theme;

/// Aproximación de `dim`: alfa del 50 %.
pub const DIM_ALPHA: u8 = 0x80;
/// Niveles del cubo de color 6x6x6 (16..231).
const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// Color de un índice ANSI de 256 (16..231 cubo, 232..255 rampa gris).
#[cfg(test)]
pub fn ansi_indexed_color(index: u8) -> Color {
    ansi_indexed_color_with(index, &Theme::default())
}

pub fn ansi_indexed_color_with(index: u8, theme: &Theme) -> Color {
    match index {
        0..=15 => theme.ansi16[index as usize],
        16..=231 => {
            let i = (index - 16) as usize;
            Color::rgb(
                CUBE_LEVELS[i / 36],
                CUBE_LEVELS[(i / 6) % 6],
                CUBE_LEVELS[i % 6],
            )
        }
        _ => {
            // 232..=255: rampa de 24 pasos entre 8 y 238.
            let v = 8 + (index - 232) * 10;
            Color::rgb(v, v, v)
        }
    }
}

/// Resuelve un [`CellColor`] contra un color por defecto.
#[cfg(test)]
pub fn resolve_color(color: CellColor, default: Color) -> Color {
    resolve_color_with(color, default, &Theme::default())
}

pub fn resolve_color_with(color: CellColor, default: Color, theme: &Theme) -> Color {
    match color {
        CellColor::Default => default,
        CellColor::Indexed(idx) => ansi_indexed_color_with(idx, theme),
        CellColor::Rgb(r, g, b) => Color::rgb(r, g, b),
    }
}

/// (fg, bg) de una celda con `inverse` aplicado (intercambio).
#[cfg(test)]
pub fn cell_colors(cell: &SnapshotCell, default_fg: Color, default_bg: Color) -> (Color, Color) {
    cell_colors_with(cell, default_fg, default_bg, &Theme::default())
}

pub(super) fn cell_colors_with(
    cell: &SnapshotCell,
    default_fg: Color,
    default_bg: Color,
    theme: &Theme,
) -> (Color, Color) {
    let fg = super::resolve_color_with(cell.fg, default_fg, theme);
    let bg = super::resolve_color_with(cell.bg, default_bg, theme);
    if cell.style.inverse {
        (bg, fg)
    } else {
        (fg, bg)
    }
}

/// Color de fg de una celda resaltada: los colores explícitos se
/// conservan; `Default` e `inverse` usan el color de contraste del
/// resaltado.
pub(super) fn selection_fg(cell: &SnapshotCell, theme: &Theme) -> Color {
    if cell.style.inverse {
        return theme.sel_fg;
    }
    match cell.fg {
        CellColor::Default => theme.sel_fg,
        CellColor::Indexed(idx) => super::ansi_indexed_color_with(idx, theme),
        CellColor::Rgb(r, g, b) => Color::rgb(r, g, b),
    }
}

pub(super) fn packed(color: Color) -> u32 {
    ((color.r() as u32) << 16) | ((color.g() as u32) << 8) | color.b() as u32
}
