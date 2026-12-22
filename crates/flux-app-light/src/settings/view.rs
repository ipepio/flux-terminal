//! Vista del modal de ajustes: fondo atenuado, tarjeta, cabecera con cierre,
//! pestañas de sección, filas del cuerpo y pie con error/pista y botones
//! Cancel/Save. Se pinta con las primitivas compartidas de [`Painter`] y la
//! geometría de [`super::geometry`].

use cosmic_text::Color;

use crate::icons::{self, IconKind};
use crate::painter::{Painter, pack};
use crate::panes::PixelRect;
use crate::renderer;

use super::geometry::{
    BTN_PAD_X, CARD_RADIUS, Layout, PAD, body_row_height, layout, section_tab_rect,
};
use super::model::{Section, SettingsState};
use crate::theme::Theme;

const BACKDROP_ALPHA: u8 = 115;
/// Radio de los botones del pie (Cancel/Save).
const BTN_RADIUS: i32 = 5;

pub fn render(painter: &mut Painter<'_>, rect: PixelRect, state: &SettingsState) {
    paint_backdrop(painter);
    if rect.x1 - rect.x0 < 3 || rect.y1 - rect.y0 < 3 {
        return;
    }
    paint_card(painter, rect);
    let lay = layout(rect, painter.metrics, state);
    let row_h = painter.metrics.cell_height.max(1.0) as i32;
    paint_header(painter, &lay, row_h);
    paint_tabs(painter, &lay, state, row_h);
    paint_rows(painter, &lay, state, row_h);
    paint_footer(painter, &lay, state);
}

/// Fondo atenuado que tapa la interfaz subyacente.
fn paint_backdrop(painter: &mut Painter<'_>) {
    renderer::dim_rect(
        painter.pixels,
        painter.width,
        painter.height,
        0,
        0,
        painter.width as i32,
        painter.height as i32,
        BACKDROP_ALPHA,
    );
}

/// Clip de la ventana (los iconos lo pasan explícitamente).
fn window_clip(painter: &Painter<'_>) -> Option<(i32, i32, i32, i32)> {
    Some((0, 0, painter.width as i32, painter.height as i32))
}

/// Tarjeta redondeada del modal.
fn paint_card(painter: &mut Painter<'_>, rect: PixelRect) {
    let theme = painter.theme;
    let clip = window_clip(painter);
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        CARD_RADIUS,
        pack(theme.surface),
        clip,
    );
    icons::stroke_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        CARD_RADIUS,
        1,
        pack(theme.focus_border),
        clip,
    );
}

/// Cabecera: icono, título, botón de cierre y separador.
fn paint_header(painter: &mut Painter<'_>, lay: &Layout, row_h: i32) {
    let theme = painter.theme;
    let clip = window_clip(painter);
    let icon_size = row_h.saturating_sub(6).max(6);
    icons::draw_icon(
        painter.pixels,
        painter.width,
        painter.height,
        IconKind::Settings,
        lay.inner.x0 + PAD,
        lay.header.y0 + ((lay.header.y1 - lay.header.y0) - icon_size).max(0) / 2,
        icon_size,
        pack(theme.accent),
        clip,
    );
    let text_x = lay.inner.x0 + PAD + icon_size + PAD;
    painter.label(
        PixelRect {
            x0: text_x,
            x1: lay.close.x0 - PAD,
            ..lay.header
        },
        text_x,
        "Settings",
        theme.bright,
    );
    icons::draw_icon(
        painter.pixels,
        painter.width,
        painter.height,
        IconKind::Close,
        lay.close.x0,
        lay.close.y0,
        lay.close.x1 - lay.close.x0,
        pack(theme.muted),
        clip,
    );
    painter.fill(
        PixelRect {
            y0: lay.header.y1,
            y1: lay.header.y1 + 1,
            ..lay.inner
        },
        theme.line,
    );
}

/// Pestañas de sección: la activa resalta fondo, subrayado e icono.
fn paint_tabs(painter: &mut Painter<'_>, lay: &Layout, state: &SettingsState, row_h: i32) {
    let theme = painter.theme;
    let icon = row_h.saturating_sub(6).max(6);
    for (index, section) in Section::ALL.iter().enumerate() {
        let tab = section_tab_rect(lay.tabs, index, Section::ALL.len());
        let selected = *section == state.section();
        if selected {
            painter.fill(tab, theme.sel_bg);
            painter.fill(
                PixelRect {
                    y0: tab.y1 - 2,
                    y1: tab.y1,
                    ..tab
                },
                theme.accent,
            );
        }
        icons::draw_icon(
            painter.pixels,
            painter.width,
            painter.height,
            section.icon(),
            tab.x0 + 8,
            tab.y0 + ((tab.y1 - tab.y0) - icon).max(0) / 2,
            icon,
            pack(if selected { theme.accent } else { theme.muted }),
            Some((tab.x0, tab.y0, tab.x1, tab.y1)),
        );
        let tab_text_x = tab.x0 + 8 + icon + 6;
        painter.label(
            PixelRect {
                x0: tab_text_x,
                x1: tab.x1 - 4,
                ..tab
            },
            tab_text_x,
            section.title(),
            if selected { theme.sel_fg } else { theme.text },
        );
    }
    painter.fill(
        PixelRect {
            y0: lay.tabs.y1,
            y1: lay.tabs.y1 + 1,
            ..lay.inner
        },
        theme.line,
    );
}

/// Filas del cuerpo, con ventana para mantener visible la fila activa.
fn paint_rows(painter: &mut Painter<'_>, lay: &Layout, state: &SettingsState, row_h: i32) {
    let theme = painter.theme;
    let fields = state.fields();
    if lay.visible_rows == 0 {
        return;
    }
    let editing = state.editing();
    let capturing = state.capturing();
    let body_row_h = body_row_height(row_h);
    for visible in 0..lay.visible_rows {
        let row_index = lay.row_start + visible;
        if row_index >= fields.len() {
            break;
        }
        let field = fields[row_index];
        let y0 = lay.body.y0 + visible as i32 * body_row_h;
        let band = PixelRect {
            x0: lay.body.x0,
            x1: lay.body.x1,
            y0,
            y1: y0 + body_row_h,
        };
        let selected = row_index == state.row;
        if selected {
            painter.fill(band, theme.sel_bg);
        }
        let label_w = ((band.x1 - band.x0) * 42 / 100).max(80);
        let label_rect = PixelRect {
            x0: band.x0 + PAD,
            x1: (band.x0 + label_w).min(band.x1 - PAD),
            ..band
        };
        painter.label(
            label_rect,
            label_rect.x0,
            field.label(),
            if selected { theme.sel_fg } else { theme.text },
        );
        let value_rect = PixelRect {
            x0: label_rect.x1 + 4,
            x1: band.x1 - PAD,
            ..band
        };
        let is_active_field = editing == Some(field)
            || field
                .binding_key()
                .is_some_and(|key| capturing == Some(key));
        let value_color = if is_active_field {
            theme.accent
        } else if selected {
            theme.sel_fg
        } else {
            theme.bright
        };
        painter.label(
            value_rect,
            value_rect.x0,
            &state.display_value(field),
            value_color,
        );
    }
}

/// Pie: separador, error o pista a la izquierda y botones Cancel/Save.
fn paint_footer(painter: &mut Painter<'_>, lay: &Layout, state: &SettingsState) {
    let theme = painter.theme;
    painter.fill(
        PixelRect {
            y0: lay.footer.y0,
            y1: lay.footer.y0 + 1,
            ..lay.inner
        },
        theme.line,
    );
    let text_right = lay.cancel.x0 - PAD;
    let (hint, hint_color) = footer_hint(state, theme);
    let hint_x = lay.inner.x0 + PAD;
    painter.label(
        PixelRect {
            x0: hint_x,
            x1: text_right.max(hint_x),
            ..lay.footer
        },
        hint_x,
        &hint,
        hint_color,
    );
    let clip = window_clip(painter);
    paint_action_button(
        painter,
        lay.cancel,
        "Cancel",
        theme.crumb_bg,
        Some(theme.line),
        theme.text,
        clip,
    );
    paint_action_button(
        painter,
        lay.save,
        "Save",
        theme.accent,
        None,
        theme.bg,
        clip,
    );
}

/// Botón del pie: relleno, borde opcional y etiqueta centrada en el relleno
/// horizontal.
fn paint_action_button(
    painter: &mut Painter<'_>,
    rect: PixelRect,
    label: &str,
    background: Color,
    border: Option<Color>,
    foreground: Color,
    clip: Option<(i32, i32, i32, i32)>,
) {
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        BTN_RADIUS,
        pack(background),
        clip,
    );
    if let Some(border) = border {
        icons::stroke_rounded_rect(
            painter.pixels,
            painter.width,
            painter.height,
            rect.x0,
            rect.y0,
            rect.x1,
            rect.y1,
            BTN_RADIUS,
            1,
            pack(border),
            clip,
        );
    }
    painter.label(
        PixelRect {
            x0: rect.x0 + BTN_PAD_X,
            x1: rect.x1 - BTN_PAD_X,
            ..rect
        },
        rect.x0 + BTN_PAD_X,
        label,
        foreground,
    );
}

/// Mensaje del pie: error, disponibilidad del agente o pista de teclas.
fn footer_hint(state: &SettingsState, theme: &Theme) -> (String, Color) {
    if let Some(error) = state.error() {
        (error.to_string(), theme.red)
    } else if state.section() == Section::Agent {
        if cfg!(feature = "agent-ui") {
            (
                format!(
                    "{} · /v1 or /chat/completions · no token",
                    state.draft().keybindings.agent
                ),
                theme.muted,
            )
        } else {
            (
                "Agent unavailable · build with --features agent-ui".into(),
                theme.accent,
            )
        }
    } else {
        (
            "↑↓ select · ←→ change · Enter edit · applies live · Ctrl+S save · Esc cancel"
                .to_string(),
            theme.muted,
        )
    }
}
