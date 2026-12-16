//! Geometría determinista del cajón y resolución de golpes de puntero:
//! layout compartido por el pintado y los clics, anclaje al borde derecho y
//! asa de redimensionado.

use crate::panes::PixelRect;
use crate::renderer;

#[cfg(test)]
use super::DRAWER_WIDTH_PX;
use super::{Drawer, PreviewState, RESIZE_HANDLE_HALF_PX};

const MIN_WIDTH_PX: u32 = 200;
/// Alturas lógicas de las bandas del cajón (escaladas por DPI al pintar).
const HEADER_HEIGHT_LOGICAL: f64 = 34.0;
const PREVIEW_TITLE_HEIGHT_LOGICAL: f64 = 30.0;
const PREVIEW_FOOTER_HEIGHT_LOGICAL: f64 = 24.0;
/// Fracción de la altura del cajón reservada a la lista (el resto al preview).
const LIST_RATIO: f32 = 0.5;
/// Margen interior en píxeles.
pub(super) const PAD: i32 = 8;

/// Punto clicado del cajón: botones de la cabecera, copia del preview o una
/// fila del árbol (índice en el espacio de filas visibles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerHit {
    Search,
    Refresh,
    Close,
    CopyPreview,
    Row(usize),
}

/// Geometría del preview cuando hay pestaña de archivo (chrome completo).
#[derive(Debug, Clone, Copy)]
pub struct PreviewLayout {
    pub title: PixelRect,
    pub path: PixelRect,
    pub code: PixelRect,
    pub footer: PixelRect,
    pub copy_button: PixelRect,
}

/// Geometría determinista del cajón: cabecera (34px lógicos), fila de
/// proyecto, lista de árbol (~50%) y preview (título 30px, breadcrumb,
/// codeview y pie 24px lógicos). La comparten render y clics.
#[derive(Debug, Clone, Copy)]
pub struct DrawerLayout {
    pub header: PixelRect,
    pub project: PixelRect,
    pub list: PixelRect,
    pub row_h: i32,
    pub list_rows: usize,
    /// Botones icono de la cabecera en orden [Search, Refresh, Close].
    pub header_buttons: [PixelRect; 3],
    /// `Some` solo cuando hay preview textual con chrome (nombre pedido).
    pub preview: Option<PreviewLayout>,
}

impl Drawer {
    /// Geometría completa del cajón para render y clics (pura: depende solo
    /// del rectángulo, las métricas, la escala DPI y el estado del modelo).
    pub fn layout(
        &self,
        rect: PixelRect,
        metrics: &renderer::CellMetrics,
        scale_factor: f64,
    ) -> DrawerLayout {
        let row_h = metrics.cell_height.max(1.0) as i32;
        let band = |logical: f64| (logical * scale_factor).round().max(row_h as f64 + 4.0) as i32;
        let header_h = band(HEADER_HEIGHT_LOGICAL);
        let top = rect.y0 + 1;
        let inner_h = (rect.y1 - 1 - top).max(0);
        let header = PixelRect {
            x0: rect.x0,
            y0: top,
            x1: rect.x1,
            y1: top + header_h,
        };
        let project = PixelRect {
            x0: rect.x0,
            y0: header.y1,
            x1: rect.x1,
            y1: header.y1 + row_h,
        };
        let filtering = self.filter_active() || !self.filter().is_empty();
        let filter_h = i32::from(filtering) * row_h;
        let list_h =
            ((inner_h as f32 * LIST_RATIO) as i32 - header_h - row_h - filter_h).max(row_h);
        let list = PixelRect {
            x0: rect.x0 + PAD,
            y0: project.y1 + filter_h,
            x1: rect.x1 - PAD,
            y1: project.y1 + filter_h + list_h,
        };
        let list_rows = (list_h / row_h).max(0) as usize;
        let btn = ((24.0 * scale_factor).round().max(row_h as f64)) as i32;
        let gap = ((4.0 * scale_factor).round().max(2.0)) as i32;
        let right = rect.x1 - PAD;
        let button = |x1: i32| PixelRect {
            x0: x1 - btn,
            y0: header.y0,
            x1,
            y1: header.y1,
        };
        let header_buttons = [
            button(right.saturating_sub(2 * (btn + gap))),
            button(right.saturating_sub(btn + gap)),
            button(right),
        ];
        let preview = (self.preview_name().is_some()
            || matches!(self.preview(), PreviewState::Ready { .. }))
        .then(|| preview_layout(rect, list, row_h, scale_factor));
        DrawerLayout {
            header,
            project,
            list,
            row_h,
            list_rows,
            header_buttons,
            preview,
        }
    }
}

/// Geometría del preview (título, breadcrumb, codeview y pie) dentro del
/// espacio restante bajo la lista; todo acotado al rectángulo del cajón.
fn preview_layout(
    rect: PixelRect,
    list: PixelRect,
    row_h: i32,
    scale_factor: f64,
) -> PreviewLayout {
    let band = |logical: f64| (logical * scale_factor).round().max(row_h as f64 + 4.0) as i32;
    let prev_top = list.y1;
    let avail = (rect.y1 - 1 - prev_top).max(0);
    let title_h = band(PREVIEW_TITLE_HEIGHT_LOGICAL).min(avail);
    let footer_h = band(PREVIEW_FOOTER_HEIGHT_LOGICAL).min(avail.saturating_sub(title_h));
    let path_h = row_h.min(avail.saturating_sub(title_h + footer_h));
    let title = PixelRect {
        x0: rect.x0,
        y0: prev_top,
        x1: rect.x1,
        y1: prev_top + title_h,
    };
    let path = PixelRect {
        x0: rect.x0,
        y0: title.y1,
        x1: rect.x1,
        y1: title.y1 + path_h,
    };
    let footer = PixelRect {
        x0: rect.x0,
        y0: rect.y1 - 1 - footer_h,
        x1: rect.x1,
        y1: rect.y1 - 1,
    };
    let code = PixelRect {
        x0: rect.x0,
        y0: path.y1,
        x1: rect.x1,
        y1: footer.y0,
    };
    let btn = ((24.0 * scale_factor).round().max(row_h as f64)) as i32;
    let copy_button = PixelRect {
        x0: rect.x1 - PAD - btn,
        y0: title.y0,
        x1: rect.x1 - PAD,
        y1: title.y1,
    };
    PreviewLayout {
        title,
        path,
        code,
        footer,
        copy_button,
    }
}

/// Golpe de ratón sobre el cajón: botones de cabecera, copia del preview o
/// fila del árbol bajo el puntero. `None` en cualquier otra posición.
pub fn hit_at(layout: &DrawerLayout, drawer: &Drawer, x: i32, y: i32) -> Option<DrawerHit> {
    const BUTTONS: [DrawerHit; 3] = [DrawerHit::Search, DrawerHit::Refresh, DrawerHit::Close];
    for (index, rect) in layout.header_buttons.iter().enumerate() {
        if rect.contains(x, y) {
            return Some(BUTTONS[index]);
        }
    }
    if let Some(preview) = layout.preview
        && preview.copy_button.contains(x, y)
    {
        return Some(DrawerHit::CopyPreview);
    }
    let list = layout.list;
    if y >= list.y0 && y < list.y1 && x >= list.x0.saturating_sub(2) {
        let row = drawer.scroll() as i32 + (y - list.y0) / layout.row_h.max(1);
        if row >= 0 && (row as usize) < drawer.visible_count() {
            return Some(DrawerHit::Row(row as usize));
        }
    }
    None
}

/// Ancho que el puntero asigna al cajón al arrastrar el asa.
pub(super) fn pointer_width(workspace_width: u32, pointer_x: i32) -> u32 {
    (i64::from(workspace_width) - i64::from(pointer_x)).clamp(
        i64::from(MIN_WIDTH_PX),
        i64::from(max_width(workspace_width).max(MIN_WIDTH_PX)),
    ) as u32
}

/// Rectángulo del cajón y ancho del terminal restante: el layout del terminal
/// coincide con el ancho restante y el cajón nunca se superpone.
#[cfg(test)]
pub fn drawer_rect(width: u32, height: u32, open: bool) -> (Option<PixelRect>, u32) {
    drawer_rect_in(
        PixelRect {
            x0: 0,
            y0: 0,
            x1: width as i32,
            y1: height as i32,
        },
        open,
    )
}

/// Geometría predeterminada histórica (hasta la mitad del área).
#[cfg(test)]
pub fn drawer_rect_in(workspace: PixelRect, open: bool) -> (Option<PixelRect>, u32) {
    let half = (workspace.x1 - workspace.x0).max(0) as u32 / 2;
    drawer_rect_in_width(workspace, open, DRAWER_WIDTH_PX.min(half))
}

fn max_width(width: u32) -> u32 {
    (u64::from(width) * 60 / 100) as u32
}

/// Ancla el cajón al borde derecho del área entre ambas barras.
pub fn drawer_rect_in_width(
    workspace: PixelRect,
    open: bool,
    width_px: u32,
) -> (Option<PixelRect>, u32) {
    let width = (workspace.x1 - workspace.x0).max(0) as u32;
    if !open || width == 0 || workspace.y1 <= workspace.y0 {
        return (None, width);
    }
    // En ventanas muy pequeñas, el 60% prevalece sobre el mínimo de arrastre.
    let w = width_px.min(max_width(width));
    let rect = PixelRect {
        x0: workspace.x1 - w as i32,
        ..workspace
    };
    (Some(rect), width - w)
}

pub fn resize_handle_contains(rect: PixelRect, x: i32, y: i32) -> bool {
    x >= rect.x0.saturating_sub(RESIZE_HANDLE_HALF_PX)
        && x <= rect.x0.saturating_add(RESIZE_HANDLE_HALF_PX)
        && y >= rect.y0
        && y < rect.y1
}
