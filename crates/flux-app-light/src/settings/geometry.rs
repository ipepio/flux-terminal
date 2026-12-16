//! Geometría del modal de ajustes: rect del overlay, bandas internas
//! (cabecera, pestañas, cuerpo, pie) y resolución de clics con la misma
//! cuenta que usa la vista.

use crate::painter::text_width;
use crate::panes::PixelRect;
use crate::renderer::CellMetrics;

use super::model::{Section, SettingsState};

pub(super) const PAD: i32 = 10;
pub(super) const BTN_PAD_X: i32 = 9;
pub(super) const BTN_GAP: i32 = 8;
pub(super) const CARD_RADIUS: i32 = 10;
const MIN_MODAL_WIDTH: u32 = 360;
const MAX_MODAL_WIDTH: u32 = 620;
pub(super) const MAX_ROWS: usize = 14;

/// Métricas verticales de las bandas del modal, compartidas por
/// `overlay_rect`, `layout` y la vista para que la tarjeta mida exactamente
/// `header_h + tabs_h + footer_h + 4 + visible_rows * body_row_h`.
pub(super) fn header_height(row_h: i32) -> i32 {
    row_h + 18
}

pub(super) fn tabs_height(row_h: i32) -> i32 {
    row_h + 10
}

pub(super) fn body_row_height(row_h: i32) -> i32 {
    row_h + 6
}

pub(super) fn footer_height(row_h: i32) -> i32 {
    row_h + 16
}

fn card_height(row_h: i32, visible_rows: i32) -> i32 {
    header_height(row_h)
        + tabs_height(row_h)
        + footer_height(row_h)
        + 4
        + visible_rows * body_row_height(row_h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsHit {
    Close,
    Save,
    Cancel,
    Section(Section),
    Row(usize),
}

pub(super) struct Layout {
    pub(super) inner: PixelRect,
    pub(super) header: PixelRect,
    pub(super) tabs: PixelRect,
    pub(super) body: PixelRect,
    pub(super) footer: PixelRect,
    pub(super) visible_rows: usize,
    pub(super) row_start: usize,
    pub(super) close: PixelRect,
    pub(super) cancel: PixelRect,
    pub(super) save: PixelRect,
}

pub fn overlay_rect(width: u32, height: u32, row_h: i32) -> Option<PixelRect> {
    if width < MIN_MODAL_WIDTH || height < 220 {
        return None;
    }
    let row_h = row_h.max(1);
    let width = width.min(i32::MAX as u32) as i32;
    let height = height.min(i32::MAX as u32) as i32;
    let w = MAX_MODAL_WIDTH
        .min((width - 32).max(0) as u32)
        .max(MIN_MODAL_WIDTH) as i32;
    let body_row_h = body_row_height(row_h).max(1);
    let fixed = header_height(row_h) + tabs_height(row_h) + footer_height(row_h) + 4;
    let available = height.saturating_sub(16);
    let visible_body = ((available - fixed).max(0) / body_row_h).clamp(1, MAX_ROWS as i32);
    let h = card_height(row_h, visible_body);
    let x0 = (width - w) / 2;
    let y0 = ((height - h) / 2).max(8);
    let y1 = (y0 + h).min(height - 8);
    let y1 = if y1 <= y0 { (y0 + 1).min(height) } else { y1 };
    Some(PixelRect {
        x0,
        y0,
        x1: x0 + w,
        y1,
    })
}

pub(super) fn layout(rect: PixelRect, metrics: &CellMetrics, state: &SettingsState) -> Layout {
    let row_h = metrics.cell_height.max(1.0) as i32;
    let body_row_h = body_row_height(row_h).max(1);
    let cell_w = metrics.cell_width.max(1.0);
    let inner = PixelRect {
        x0: rect.x0 + 1,
        y0: rect.y0 + 1,
        x1: rect.x1 - 1,
        y1: rect.y1 - 1,
    };
    let header = PixelRect {
        y1: (inner.y0 + header_height(row_h)).min(inner.y1),
        ..inner
    };
    let tabs = PixelRect {
        y0: (header.y1 + 1).min(inner.y1),
        y1: (header.y1 + 1 + tabs_height(row_h)).min(inner.y1),
        ..inner
    };
    let footer = PixelRect {
        y0: (inner.y1 - footer_height(row_h)).max(tabs.y1),
        ..inner
    };
    let body_y0 = (tabs.y1 + 1).min(footer.y0);
    let body = PixelRect {
        y0: body_y0,
        y1: footer.y0.max(body_y0),
        ..inner
    };
    let visible_rows = ((body.y1 - body.y0) / body_row_h).max(0) as usize;
    let row_start = if visible_rows > 0 && state.row >= visible_rows {
        state.row + 1 - visible_rows
    } else {
        0
    };
    let close_size = row_h.saturating_sub(4).clamp(6, row_h.max(6));
    let close_y0 = header.y0 + ((header.y1 - header.y0) - close_size).max(0) / 2;
    let close = PixelRect {
        x0: inner.x1 - PAD - close_size,
        x1: inner.x1 - PAD,
        y0: close_y0,
        y1: close_y0 + close_size,
    };
    let btn_h = (row_h + 2).max(8);
    let save_w = text_width("Save", cell_w) + 2 * BTN_PAD_X;
    let cancel_w = text_width("Cancel", cell_w) + 2 * BTN_PAD_X;
    let btn_y0 = footer.y0 + ((footer.y1 - footer.y0) - btn_h).max(0) / 2;
    let save = PixelRect {
        x0: inner.x1 - PAD - save_w,
        x1: inner.x1 - PAD,
        y0: btn_y0,
        y1: btn_y0 + btn_h,
    };
    let cancel = PixelRect {
        x1: save.x0 - BTN_GAP,
        x0: save.x0 - BTN_GAP - cancel_w,
        ..save
    };
    Layout {
        inner,
        header,
        tabs,
        body,
        footer,
        visible_rows,
        row_start,
        close,
        cancel,
        save,
    }
}

pub(super) fn section_tab_rect(tabs: PixelRect, index: usize, count: usize) -> PixelRect {
    let width = (tabs.x1 - tabs.x0).max(0);
    let slot = width / count.max(1) as i32;
    PixelRect {
        x0: tabs.x0 + index as i32 * slot,
        x1: tabs.x0 + ((index + 1) as i32 * slot).min(width),
        ..tabs
    }
}

impl SettingsState {
    pub fn hit_test(
        &self,
        rect: PixelRect,
        metrics: &CellMetrics,
        x: i32,
        y: i32,
    ) -> Option<SettingsHit> {
        if !self.open || !rect.contains(x, y) {
            return None;
        }
        let lay = layout(rect, metrics, self);
        if lay.close.contains(x, y) {
            return Some(SettingsHit::Close);
        }
        if lay.save.contains(x, y) {
            return Some(SettingsHit::Save);
        }
        if lay.cancel.contains(x, y) {
            return Some(SettingsHit::Cancel);
        }
        if lay.tabs.contains(x, y) {
            for (index, section) in Section::ALL.iter().enumerate() {
                if section_tab_rect(lay.tabs, index, Section::ALL.len()).contains(x, y) {
                    return Some(SettingsHit::Section(*section));
                }
            }
        }
        let body_row_h = body_row_height(metrics.cell_height.max(1.0) as i32).max(1);
        if lay.body.contains(x, y)
            && lay.visible_rows > 0
            && y < lay.body.y0 + lay.visible_rows as i32 * body_row_h
        {
            let offset = ((y - lay.body.y0) / body_row_h) as usize;
            let row = lay.row_start + offset;
            if row < self.fields().len() {
                return Some(SettingsHit::Row(row));
            }
        }
        None
    }
}
