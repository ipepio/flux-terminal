//! Geometría del chrome: layout de bandas, rectángulos y hit-testing.

use std::time::Instant;

use crate::config::UiConfig;
use crate::panes::PixelRect;
use crate::renderer::CellMetrics;

use super::{
    CRUMBBAR_HEIGHT_LOGICAL, PANE_HEADER_BTN, PANE_HEADER_HEIGHT_LOGICAL, STATUSBAR_HEIGHT_LOGICAL,
    TABBAR_HEIGHT_LOGICAL, TOAST_DURATION, TOAST_MAX_CHARS,
};

const MAX_TAB_WIDTH: i32 = 200;
/// Paleta y ajustes en la tabbar; cajón en la statusbar.
const TOOL_WIDTH: i32 = 32;
/// Botón redondeado de herramienta (lupa, engranaje) dentro de su área.
const TOOL_BTN: i32 = 28;
pub(super) const TOOL_RADIUS: i32 = 7;
/// Área reservada del botón `+` justo tras la última pestaña.
const NEW_TAB_WIDTH: i32 = 28;
/// Zona del botón `×` al cierre de cada pestaña.
pub(super) const CLOSE_WIDTH: i32 = 22;
/// Una pestaña comprimida debe poder seleccionarse sin riesgo de cerrarla.
pub(super) const MIN_CLOSE_SLOT: i32 = 26 + CLOSE_WIDTH;

/// macOS integra la barra de título en el contenido (fullsize content view +
/// titlebar transparente), así que los botones de ventana flotan sobre esta
/// chrome: la tabbar reserva su hueco a la izquierda.
#[cfg(target_os = "macos")]
const TRAFFIC_LIGHTS_INSET_LOGICAL: f64 = 78.0;
#[cfg(target_os = "macos")]
const TITLEBAR_HEIGHT_LOGICAL: f64 = 28.0;

const TOAST_HEIGHT: i32 = 30;
const TOAST_PAD_X: i32 = 14;
const TOAST_MARGIN: i32 = 10;

/// Bandas del chrome en píxeles físicos. `workspace` es el área central
/// entre la última banda superior (crumbbar/tabbar) y la statusbar;
/// `pane_header_h` es la altura lógica reservada dentro de cada panel.
#[derive(Debug, PartialEq, Eq)]
pub struct ChromeLayout {
    pub tabbar: Option<PixelRect>,
    /// macOS sin tabbar: banda superior del alto de la barra de título para
    /// que los botones de ventana no pisen el terminal.
    pub titlebar: Option<PixelRect>,
    pub crumbbar: Option<PixelRect>,
    pub statusbar: Option<PixelRect>,
    pub workspace: PixelRect,
    pub pane_header_h: i32,
}

/// Compatibility entry point: use all chrome bands.
#[cfg(test)]
pub fn compute_layout(
    width: u32,
    height: u32,
    scale_factor: f64,
    metrics: &CellMetrics,
) -> ChromeLayout {
    compute_layout_with(width, height, scale_factor, metrics, &UiConfig::default())
}

pub fn compute_layout_with(
    width: u32,
    height: u32,
    scale_factor: f64,
    metrics: &CellMetrics,
    ui: &UiConfig,
) -> ChromeLayout {
    let (width, height) = (
        width.min(i32::MAX as u32) as i32,
        height.min(i32::MAX as u32) as i32,
    );
    let frame = PixelRect {
        x0: 0,
        y0: 0,
        x1: width,
        y1: height,
    };
    let row_h = f64::from(metrics.cell_height.max(1.0).floor());
    let band = |logical: f64| (logical * scale_factor).round().max(row_h + 4.0) as i32;
    // Botones de ventana y alto mínimo de la barra de título (0 fuera de macOS).
    #[cfg(target_os = "macos")]
    let (traffic_inset, titlebar_h) = (
        (TRAFFIC_LIGHTS_INSET_LOGICAL * scale_factor).round() as i32,
        band(TITLEBAR_HEIGHT_LOGICAL),
    );
    #[cfg(not(target_os = "macos"))]
    let (traffic_inset, titlebar_h) = (0, 0);
    let tabbar_h = if ui.show_tabbar {
        band(TABBAR_HEIGHT_LOGICAL).max(titlebar_h)
    } else {
        0
    };
    // Sin tabbar, la franja de botones conserva su propia banda.
    let titlebar_band_h = if tabbar_h == 0 { titlebar_h } else { 0 };
    let top_y1 = tabbar_h.max(titlebar_band_h);
    // Si se oculta la barra inferior, la ruta conserva su propia fila.
    let crumbbar_h = if ui.show_crumbbar && !(ui.compact && ui.show_statusbar) {
        band(CRUMBBAR_HEIGHT_LOGICAL)
    } else {
        0
    };
    let statusbar_h = if ui.show_statusbar {
        band(STATUSBAR_HEIGHT_LOGICAL)
    } else {
        0
    };
    let pane_h = if ui.show_pane_headers {
        band(PANE_HEADER_HEIGHT_LOGICAL)
    } else {
        0
    };
    // Colapso total si no quedan al menos 4 filas útiles de terminal.
    let min_height = f64::from(top_y1 + crumbbar_h + statusbar_h) + 4.0 * row_h;
    if width == 0 || height == 0 || f64::from(height) < min_height {
        return ChromeLayout {
            tabbar: None,
            titlebar: None,
            crumbbar: None,
            statusbar: None,
            workspace: frame,
            pane_header_h: 0,
        };
    }

    let crumbbar_y0 = top_y1;
    let crumbbar_y1 = crumbbar_y0 + crumbbar_h;
    ChromeLayout {
        // El fondo de la tabbar se pinta desde x=0: el hueco de los botones
        // queda del mismo color de chrome.
        tabbar: (tabbar_h > 0).then_some(PixelRect {
            x0: frame.x0 + traffic_inset,
            y1: tabbar_h,
            ..frame
        }),
        titlebar: (titlebar_band_h > 0).then_some(PixelRect {
            y1: titlebar_band_h,
            ..frame
        }),
        crumbbar: (crumbbar_h > 0).then_some(PixelRect {
            y0: crumbbar_y0,
            y1: crumbbar_y1,
            ..frame
        }),
        statusbar: (statusbar_h > 0).then_some(PixelRect {
            y0: height - statusbar_h,
            ..frame
        }),
        workspace: PixelRect {
            y0: crumbbar_y1,
            y1: height - statusbar_h,
            ..frame
        },
        pane_header_h: pane_h,
    }
}

fn tab_width(bar: PixelRect, count: usize) -> Option<i32> {
    if count == 0 {
        return None;
    }
    let width = (bar.x1 - bar.x0).max(0);
    let available = width.saturating_sub(NEW_TAB_WIDTH).max(0) as usize;
    let slot = available.checked_div(count)?.min(MAX_TAB_WIDTH as usize) as i32;
    (slot > 0 && bar.y1 > bar.y0).then_some(slot)
}

fn tool_button_rect(slot: PixelRect) -> PixelRect {
    let slot_w = (slot.x1 - slot.x0).max(1);
    let slot_h = (slot.y1 - slot.y0).max(1);
    let w = TOOL_BTN.min(slot_w);
    let h = TOOL_BTN.min(slot_h);
    let x0 = slot.x0 + (slot_w - w) / 2;
    let y0 = slot.y0 + (slot_h - h) / 2;
    PixelRect {
        x0,
        y0,
        x1: x0 + w,
        y1: y0 + h,
    }
}

pub fn tab_rect(bar: PixelRect, index: usize, count: usize) -> Option<PixelRect> {
    if index >= count {
        return None;
    }
    let slot = tab_width(bar, count)?;
    let offset = i32::try_from(index).ok()?.checked_mul(slot)?;
    let x0 = bar.x0.checked_add(offset)?;
    let x1 = x0.checked_add(slot)?;
    (bar.y1 > bar.y0 && x1 > x0).then_some(PixelRect { x0, x1, ..bar })
}

/// Zona de cierre de una pestaña; `None` en pestañas estrechas
/// para que no exista una `×` peligrosa (misma geometría que el pintado).
pub(super) fn tab_close_rect(tab: PixelRect) -> Option<PixelRect> {
    ((tab.x1 - tab.x0) >= MIN_CLOSE_SLOT).then(|| PixelRect {
        x0: tab.x1 - CLOSE_WIDTH,
        ..tab
    })
}

pub(super) fn new_tab_rect(bar: PixelRect, count: usize) -> Option<PixelRect> {
    let x0 = if count == 0 {
        bar.x0
    } else {
        tab_rect(bar, count - 1, count)?.x1
    };
    if bar.x1.saturating_sub(x0) < NEW_TAB_WIDTH {
        return None;
    }
    Some(PixelRect {
        x0,
        x1: x0 + NEW_TAB_WIDTH,
        ..bar
    })
}

/// Las herramientas se ocultan juntas si no caben una pestaña y `+`.
pub(super) fn tabbar_zones(bar: PixelRect, tools: bool) -> (PixelRect, Option<[PixelRect; 2]>) {
    if !tools || bar.x1 - bar.x0 < 2 * TOOL_WIDTH + MIN_CLOSE_SLOT + NEW_TAB_WIDTH {
        return (bar, None);
    }
    let settings = PixelRect {
        x0: bar.x1 - TOOL_WIDTH,
        ..bar
    };
    let palette = PixelRect {
        x0: settings.x0 - TOOL_WIDTH,
        x1: settings.x0,
        ..bar
    };
    let tabs_area = PixelRect {
        x1: palette.x0,
        ..bar
    };
    (
        tabs_area,
        Some([tool_button_rect(palette), tool_button_rect(settings)]),
    )
}

pub fn drawer_button(bar: PixelRect) -> Option<PixelRect> {
    (bar.x1 - bar.x0 >= TOOL_WIDTH).then(|| PixelRect {
        x0: bar.x1 - TOOL_WIDTH,
        ..bar
    })
}

/// Aciertos de la tabbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabHit {
    Select(usize),
    Close(usize),
    NewTab,
    CommandPalette,
    Settings,
    Background,
}

impl ChromeLayout {
    /// Los controles tienen prioridad sobre la zona de arrastre. El fondo
    /// incluye la franja bajo los botones nativos si AppKit nos entrega el clic.
    pub fn top_hit(&self, count: usize, x: i32, y: i32, tools: bool) -> Option<TabHit> {
        let bar = self.tabbar.or(self.titlebar)?;
        let band = PixelRect { x0: 0, ..bar };
        if !band.contains(x, y) {
            return None;
        }
        self.tabbar
            .and_then(|tabs| tabbar_hit(tabs, count, x, y, tools))
            .or(Some(TabHit::Background))
    }
}

pub fn tabbar_hit(bar: PixelRect, count: usize, x: i32, y: i32, tools: bool) -> Option<TabHit> {
    if !bar.contains(x, y) {
        return None;
    }
    let (bar, buttons) = tabbar_zones(bar, tools);
    if let Some([palette, settings]) = buttons {
        if palette.contains(x, y) {
            return Some(TabHit::CommandPalette);
        }
        if settings.contains(x, y) {
            return Some(TabHit::Settings);
        }
    }
    if new_tab_rect(bar, count).is_some_and(|rect| rect.contains(x, y)) {
        return Some(TabHit::NewTab);
    }
    for index in 0..count {
        let Some(rect) = tab_rect(bar, index, count) else {
            break;
        };
        if rect.contains(x, y) {
            if tab_close_rect(rect).is_some_and(|close| close.contains(x, y)) {
                return Some(TabHit::Close(index));
            }
            return Some(TabHit::Select(index));
        }
    }
    None
}

/// Aciertos de la cabecera de panel: los tres botones icono derechos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneHeaderHit {
    SplitRight,
    SplitDown,
    ClosePane,
}

pub fn pane_header_hit(rect: PixelRect, x: i32, y: i32) -> Option<PaneHeaderHit> {
    if !rect.contains(x, y) || rect.x1 - rect.x0 < 3 * PANE_HEADER_BTN {
        return None;
    }
    let buttons_x0 = rect.x1 - 3 * PANE_HEADER_BTN;
    if x < buttons_x0 {
        return None;
    }
    Some(match (x - buttons_x0) / PANE_HEADER_BTN {
        0 => PaneHeaderHit::SplitRight,
        1 => PaneHeaderHit::SplitDown,
        _ => PaneHeaderHit::ClosePane,
    })
}

/// Toast flotante con expiración automática (sin polling: el event loop usa
/// `ControlFlow::WaitUntil(expires_at)`).
#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub expires_at: Instant,
}

impl Toast {
    /// Texto saneado (sin controles, acotado) con caducidad automática.
    pub fn new(message: &str) -> Self {
        let message = message
            .chars()
            .filter(|ch| !ch.is_control())
            .take(TOAST_MAX_CHARS)
            .collect();
        Self {
            message,
            expires_at: Instant::now() + TOAST_DURATION,
        }
    }

    pub fn active(&self, now: Instant) -> bool {
        now < self.expires_at
    }
}

/// Píldora centrada sobre `bottom` (borde superior de la statusbar o fondo
/// del workspace cuando no hay statusbar).
pub fn toast_rect(
    frame_width: i32,
    frame_height: i32,
    bottom: i32,
    text_width: i32,
) -> Option<PixelRect> {
    let max_width = frame_width.saturating_sub(2 * TOAST_MARGIN);
    if frame_width <= 0 || frame_height <= 0 || max_width < 48 {
        return None;
    }
    let width = (text_width.saturating_add(2 * TOAST_PAD_X)).clamp(48, max_width);
    let x0 = (frame_width - width) / 2;
    let y1 = (bottom - TOAST_MARGIN).min(frame_height);
    let y0 = y1 - TOAST_HEIGHT;
    if y0 < 0 {
        return None;
    }
    Some(PixelRect {
        x0,
        y0,
        x1: x0 + width,
        y1,
    })
}
