//! Bordes de panel sobre la superficie.

use cosmic_text::Color;

use crate::panes;
use crate::theme::Theme;

#[cfg(test)]
use crate::theme::ACCENT as FOCUS_COLOR;

use super::pixels::fill_rect;

/// Borde exterior de 1 px del panel, incluida su cabecera.
pub fn draw_pane_border(
    surface: &mut [u32],
    width: u32,
    height: u32,
    rect: panes::PixelRect,
    focused: bool,
    theme: &Theme,
) {
    let color = if focused {
        theme.focus_border
    } else {
        theme.pane_border
    };
    draw_border(surface, width, height, rect, color);
}

/// Variante histórica del borde con el color de acento.
#[cfg(test)]
pub fn draw_focus_border(surface: &mut [u32], width: u32, height: u32, rect: panes::PixelRect) {
    draw_border(surface, width, height, rect, FOCUS_COLOR);
}

fn draw_border(surface: &mut [u32], width: u32, height: u32, rect: panes::PixelRect, color: Color) {
    if rect.x1 <= rect.x0 || rect.y1 <= rect.y0 {
        return;
    }
    const T: i32 = 1;
    fill_rect(
        surface,
        width,
        height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y0 + T,
        color,
    );
    fill_rect(
        surface,
        width,
        height,
        rect.x0,
        rect.y1 - T,
        rect.x1,
        rect.y1,
        color,
    );
    fill_rect(
        surface,
        width,
        height,
        rect.x0,
        rect.y0,
        rect.x0 + T,
        rect.y1,
        color,
    );
    fill_rect(
        surface,
        width,
        height,
        rect.x1 - T,
        rect.y0,
        rect.x1,
        rect.y1,
        color,
    );
}
