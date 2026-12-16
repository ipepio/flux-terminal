//! Geometría de la banda del compositor y resolución de clics: la misma
//! cuenta la comparten `view::render` y [`Composer::hit_test`], de modo que
//! cada botón pintado resuelve al mismo `ComposerHit`.

use crate::painter::text_width;
use crate::panes::PixelRect;
use crate::renderer;

use super::model::{Composer, Phase};

/// Radio de las esquinas de la tarjeta del compositor (`.agent-card`).
pub(super) const CARD_RADIUS: i32 = 8;
/// Radio de los botones de acción (`.agent-actions button`).
pub(super) const BTN_RADIUS: i32 = 5;
/// Relleno horizontal interno de los botones (concepto: 8 px).
pub(super) const BTN_PAD_X: i32 = 8;
/// Separación entre botones e insignias (concepto: 7 px).
pub(super) const BTN_GAP: i32 = 7;
/// Relleno interno de la tarjeta (contenido respecto del borde).
pub(super) const CARD_PAD: i32 = 6;

/// Acciones clicables de la banda del compositor (hit-testing puro: mismos
/// rectángulos que pinta `render`). Ninguna acción añade capacidad nueva:
/// equivalen a los atajos de teclado existentes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComposerHit {
    /// Adjunto de selección (sólo `Draft` con selección disponible).
    ToggleAttach,
    /// Armar el preview desde `Draft` (botón acento con `ArrowUp`).
    ArmPreview,
    /// Aprobar el preview medido (sólo si `preview_fit`, como `Ctrl+Enter`).
    Approve,
    /// Volver a `Draft` (Preview) o cancelar (Streaming): igual que `Esc`.
    BackOrCancel,
    /// Copiar la respuesta literal (sólo `Finished` con respuesta no vacía).
    CopyReply,
    /// Volver a `Draft` con borrador nuevo (botón `New`).
    ResetDraft,
    /// Cerrar el compositor.
    Close,
}

/// Estado que condiciona la geometría interactiva (misma cuenta en render y
/// hit_test).
#[derive(Clone, Copy)]
pub(super) struct LayoutFlags {
    pub(super) has_selection: bool,
    pub(super) attach_on: bool,
    pub(super) approve_enabled: bool,
    pub(super) copy_available: bool,
}

/// Botón clicable de la fila de acciones.
#[derive(Clone, Copy)]
pub(super) struct Button {
    pub(super) hit: ComposerHit,
    pub(super) rect: PixelRect,
    pub(super) label: &'static str,
    pub(super) primary: bool,
    pub(super) enabled: bool,
}

/// Geometría compartida entre `render` y `Composer::hit_test`.
#[derive(Default)]
pub(super) struct Layout {
    pub(super) header: Option<PixelRect>,
    pub(super) body: Option<PixelRect>,
    pub(super) body_rows: usize,
    pub(super) footer: Option<PixelRect>,
    /// Botón de envío (`Preview`, `ArrowUp`) de la cabecera en `Draft`.
    pub(super) send: Option<PixelRect>,
    /// Indicador de adjunto clicable `(rect, etiqueta)` en `Draft`.
    pub(super) attach: Option<(PixelRect, &'static str)>,
    pub(super) buttons: Vec<Button>,
}

/// Tamaño del icono de cabecera (sparkle), acotado a la fila.
pub(super) fn header_icon_size(row_h: i32) -> i32 {
    row_h.saturating_sub(6).max(6)
}

/// Bandas verticales de la tarjeta: filas de cuerpo y altura reservada a pie
/// y a la fila de botones.
#[derive(Clone, Copy)]
struct Bands {
    body_rows: i32,
    footer_h: i32,
    buttons_h: i32,
}

/// Reparto de filas: las fases con acciones (`Preview`/`Streaming`/`Finished`)
/// usan la última fila para los botones y conservan `total - 2` filas de
/// cuerpo, de modo que el preview medido por `update_viewport` (que descuenta
/// exactamente header + pie) cabe siempre completo. El pie de pista es sólo
/// para `Draft`; las bandas degeneradas caen al pie como salida segura.
fn bands(phase: Phase, total_rows: i32, row_h: i32) -> Bands {
    let has_buttons =
        matches!(phase, Phase::Preview | Phase::Streaming | Phase::Finished) && total_rows >= 4;
    let has_footer = !has_buttons && total_rows >= 2;
    let footer_h = if has_footer { row_h } else { 0 };
    let buttons_h = if has_buttons { row_h } else { 0 };
    let body_rows = (total_rows - 1 - i32::from(has_footer) - i32::from(has_buttons)).max(0);
    Bands {
        body_rows,
        footer_h,
        buttons_h,
    }
}

/// Acciones de la fila de botones por fase: `(etiqueta, acción, primario,
/// habilitado)` en orden de izquierda a derecha.
fn action_specs(phase: Phase, flags: LayoutFlags) -> Vec<(&'static str, ComposerHit, bool, bool)> {
    let mut specs: Vec<(&'static str, ComposerHit, bool, bool)> = Vec::new();
    match phase {
        Phase::Preview => {
            specs.push((
                "Approve & Send",
                ComposerHit::Approve,
                true,
                flags.approve_enabled,
            ));
            specs.push(("Back", ComposerHit::BackOrCancel, false, true));
        }
        Phase::Streaming => specs.push(("Cancel", ComposerHit::BackOrCancel, false, true)),
        Phase::Finished => {
            if flags.copy_available {
                specs.push(("Copy", ComposerHit::CopyReply, false, true));
            }
            specs.push(("New", ComposerHit::ResetDraft, false, true));
            specs.push(("Close", ComposerHit::Close, false, true));
        }
        Phase::Draft | Phase::Closed => {}
    }
    specs
}

/// Coloca los botones de acción en la última fila; si un botón no cabe se
/// omiten éste y los siguientes.
fn place_buttons(
    band: PixelRect,
    specs: &[(&'static str, ComposerHit, bool, bool)],
    cell_w: f32,
    limit_x1: i32,
) -> Vec<Button> {
    let mut buttons = Vec::new();
    let mut bx = band.x0 + CARD_PAD;
    for &(label, hit, primary, enabled) in specs {
        let width = text_width(label, cell_w) + 2 * BTN_PAD_X;
        if bx + width > limit_x1 {
            break; // Sin hueco para este botón (ni para los siguientes).
        }
        buttons.push(Button {
            hit,
            rect: PixelRect {
                x0: bx,
                y0: band.y0,
                x1: bx + width,
                y1: band.y1,
            },
            label,
            primary,
            enabled,
        });
        bx += width + BTN_GAP;
    }
    buttons
}

/// Cabecera de `Draft`: botón de envío (acento, `ArrowUp`) a la derecha y,
/// si hay selección disponible, el indicador de adjunto clicable a su
/// izquierda (derecha de la insignia AGENT).
fn draft_controls(
    rect: PixelRect,
    header: PixelRect,
    row_h: i32,
    cell_w: f32,
    flags: LayoutFlags,
) -> (Option<PixelRect>, Option<(PixelRect, &'static str)>) {
    let size = row_h.saturating_sub(4).clamp(6, row_h.max(6));
    let send_x1 = rect.x1 - CARD_PAD;
    let send_x0 = send_x1 - size;
    let send_y0 = header.y0 + (row_h - size).max(0) / 2;
    let send = PixelRect {
        x0: send_x0,
        y0: send_y0,
        x1: send_x1,
        y1: send_y0 + size,
    };
    if !flags.has_selection {
        return (Some(send), None);
    }
    let label = if flags.attach_on { "sel ON" } else { "+sel" };
    let width = text_width(label, cell_w) + BTN_GAP;
    let attach_x1 = send_x0 - BTN_GAP;
    let attach_x0 = attach_x1 - width;
    // Debe quedar a la derecha de la insignia AGENT (misma cuenta que pinta
    // la cabecera).
    let badge_end = rect.x0
        + CARD_PAD
        + header_icon_size(row_h)
        + 4
        + text_width("agent >", cell_w)
        + 6
        + text_width("AGENT", cell_w)
        + 10
        + BTN_GAP;
    let attach = (attach_x0 >= badge_end && attach_x0 >= rect.x0).then_some((
        PixelRect {
            x0: attach_x0,
            y0: header.y0,
            x1: attach_x1,
            y1: header.y1,
        },
        label,
    ));
    (Some(send), attach)
}

/// Geometría pura de la banda: cabecera, cuerpo, fila de botones y pie.
pub(super) fn layout(
    rect: PixelRect,
    metrics: &renderer::CellMetrics,
    phase: Phase,
    flags: LayoutFlags,
) -> Layout {
    let row_h = (metrics.cell_height.max(1.0)) as i32;
    let mut out = Layout::default();
    if rect.x1 <= rect.x0 || rect.y1 <= rect.y0 {
        return out;
    }
    let total_rows = ((rect.y1 - rect.y0) / row_h).max(0);
    if total_rows == 0 {
        return out;
    }
    let header = PixelRect {
        x0: rect.x0,
        y0: rect.y0,
        x1: rect.x1,
        y1: rect.y0 + row_h,
    };
    out.header = Some(header);
    let cell_w = metrics.cell_width.max(1.0);
    let split = bands(phase, total_rows, row_h);
    out.body_rows = split.body_rows as usize;
    out.body = (split.body_rows > 0).then_some(PixelRect {
        x0: rect.x0 + CARD_PAD,
        y0: rect.y0 + row_h,
        x1: rect.x1 - CARD_PAD,
        y1: rect.y1 - split.footer_h - split.buttons_h,
    });
    if split.footer_h > 0 {
        out.footer = Some(PixelRect {
            x0: rect.x0,
            y0: rect.y1 - row_h,
            x1: rect.x1,
            y1: rect.y1,
        });
    }
    // Fila de botones de acción (última fila, sólo con hueco suficiente).
    if split.buttons_h > 0 {
        let band = PixelRect {
            x0: rect.x0,
            y0: rect.y1 - row_h,
            x1: rect.x1,
            y1: rect.y1,
        };
        let specs = action_specs(phase, flags);
        out.buttons = place_buttons(band, &specs, cell_w, rect.x1 - CARD_PAD);
    }
    if phase == Phase::Draft {
        let (send, attach) = draft_controls(rect, header, row_h, cell_w, flags);
        out.send = send;
        out.attach = attach;
    }
    out
}

/// Banda inferior del compositor, contenida en el área útil.
pub fn composer_rect_in(workspace: PixelRect, phase: Phase, row_h: i32) -> Option<PixelRect> {
    let rows = match phase {
        Phase::Closed => return None,
        Phase::Draft => 6,
        // Finished conserva la banda de Streaming para mostrar la respuesta.
        Phase::Preview | Phase::Streaming | Phase::Finished => 8,
    };
    if row_h <= 0 || workspace.x1 <= workspace.x0 {
        return None;
    }
    let band = row_h.saturating_mul(rows).min(workspace.y1 - workspace.y0);
    (band / row_h >= 3).then_some(PixelRect {
        y0: workspace.y1 - band,
        ..workspace
    })
}

impl Composer {
    /// Flags de geometría derivados del estado actual (compartidos por
    /// `render` y `hit_test`).
    pub(super) fn layout_flags(&self) -> LayoutFlags {
        LayoutFlags {
            has_selection: self.has_available_selection(),
            attach_on: self.attachment_enabled(),
            approve_enabled: self.approve_enabled(),
            copy_available: self.reply_for_copy().is_some(),
        }
    }

    /// Hit-testing puro de la banda: devuelve la acción del botón activo bajo
    /// `(x, y)` (misma geometría y mismos guards que `render`); `None` fuera
    /// del rect o sobre un control deshabilitado (p. ej. `Approve` sin
    /// `preview_fit`).
    pub fn hit_test(
        &self,
        rect: PixelRect,
        metrics: &renderer::CellMetrics,
        x: i32,
        y: i32,
    ) -> Option<ComposerHit> {
        if !rect.contains(x, y) {
            return None;
        }
        let layout = layout(rect, metrics, self.phase, self.layout_flags());
        if let Some((attach, _)) = layout.attach
            && attach.contains(x, y)
        {
            return Some(ComposerHit::ToggleAttach);
        }
        if let Some(send) = layout.send
            && send.contains(x, y)
        {
            return Some(ComposerHit::ArmPreview);
        }
        layout
            .buttons
            .iter()
            .find(|button| button.enabled && button.rect.contains(x, y))
            .map(|button| button.hit)
    }

    #[cfg(test)]
    pub fn composer_rect(width: u32, height: u32, phase: Phase, row_h: i32) -> Option<PixelRect> {
        composer_rect_in(
            PixelRect {
                x0: 0,
                y0: 0,
                x1: width as i32,
                y1: height as i32,
            },
            phase,
            row_h,
        )
    }
}
