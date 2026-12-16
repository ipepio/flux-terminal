//! Métricas monoespaciadas, geometría de rejilla y del cursor.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};
use flux_terminal::{CursorShape, SnapshotCursor};

/// Tamaño de fuente lógico base; el físico escala con el factor DPI.
pub const FONT_SIZE_LOGICAL: f32 = 14.0;
/// Ratio de altura de línea sobre el tamaño de fuente.
pub const LINE_HEIGHT_RATIO: f32 = 1.2;
/// Grosor de barras de cursor/decoración en píxeles.
pub const BAR_THICKNESS: i32 = 2;

/// Métricas monoespaciadas medidas con cosmic-text (sin hardcode).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMetrics {
    pub cell_width: f32,
    pub cell_height: f32,
}

/// Mide el avance monoespaciado con cosmic-text sobre una muestra ASCII y
/// deriva la altura de celda del tamaño de fuente. Si la medición falla
/// (0), usa un avance aproximado de `0.6 * font_size`.
pub fn measure_metrics(font_system: &mut FontSystem, font_size_px: f32) -> CellMetrics {
    measure_metrics_with(font_system, font_size_px, None, LINE_HEIGHT_RATIO)
}

pub(super) fn family(name: Option<&str>) -> Family<'_> {
    match name {
        None | Some("" | "Monospace" | "monospace") => Family::Monospace,
        Some(name) => Family::Name(name),
    }
}

pub fn measure_metrics_with(
    font_system: &mut FontSystem,
    font_size_px: f32,
    font_family: Option<&str>,
    line_height_ratio: f32,
) -> CellMetrics {
    let cell_height = font_size_px * line_height_ratio;
    let mut buffer = Buffer::new(font_system, Metrics::new(font_size_px, cell_height));
    buffer.set_text(
        "0123456789",
        &Attrs::new().family(family(font_family)),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font_system, false);
    let mut advance = 0.0f32;
    for run in buffer.layout_runs() {
        advance = run.line_w;
    }
    let cell_width = if advance > 0.0 {
        advance / 10.0
    } else {
        font_size_px * 0.6
    };
    CellMetrics {
        cell_width,
        cell_height,
    }
}

/// Geometría de la terminal (cols/rows) desde el tamaño físico y las
/// métricas medidas; acotada como `CoreDimensions` (mínimo 2x1).
pub fn grid_geometry(width: u32, height: u32, metrics: &CellMetrics) -> (usize, usize) {
    let cols = ((width as f32) / metrics.cell_width).floor().max(2.0) as usize;
    let rows = ((height as f32) / metrics.cell_height).floor().max(1.0) as usize;
    (cols, rows)
}

/// Tamaño físico desde el lógico y el factor de escala DPI.
///
/// Helper puro de conversión; el flujo de winit entrega tamaños físicos
/// (`inner_size`/`Resized`), por lo que solo lo consumen las pruebas de
/// dimensiones DPI.
#[cfg(test)]
pub fn physical_size(logical_width: f64, logical_height: f64, scale_factor: f64) -> (u32, u32) {
    (
        (logical_width * scale_factor).round().max(0.0) as u32,
        (logical_height * scale_factor).round().max(0.0) as u32,
    )
}

/// Bordes enteros `(x0, y0, x1, y1)` de una celda: `floor` en ambos
/// extremos de cada eje para evitar huecos con anchos/alturas fraccionarios.
pub fn cell_edges(
    column: usize,
    span: usize,
    row: usize,
    metrics: &CellMetrics,
) -> (i32, i32, i32, i32) {
    let x0 = (column as f32 * metrics.cell_width).floor() as i32;
    let x1 = ((column + span) as f32 * metrics.cell_width).floor() as i32;
    let y0 = (row as f32 * metrics.cell_height).floor() as i32;
    let y1 = ((row + 1) as f32 * metrics.cell_height).floor() as i32;
    (x0, y0, x1, y1)
}

/// Dibujo del cursor (geometría pura; oculto si queda fuera o `Hidden`).
/// `span` son las celdas que cubre (2 sobre un carácter ancho).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorDraw {
    Block { x: i32, y: i32, w: i32, h: i32 },
    Underline { x: i32, y: i32, w: i32 },
    Beam { x: i32, y: i32, h: i32 },
    Hollow { x: i32, y: i32, w: i32, h: i32 },
}

/// Geometría del cursor en píxeles físicos; `None` si está oculto o fuera.
pub fn cursor_draw(
    cursor: &SnapshotCursor,
    span: usize,
    metrics: &CellMetrics,
    width: u32,
    height: u32,
) -> Option<CursorDraw> {
    let (x, y, x1, y1) = cell_edges(cursor.column, span.max(1), cursor.row, metrics);
    let h = y1 - y;
    let w = x1 - x;
    if w <= 0 || h <= 0 || x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return None;
    }
    match cursor.shape {
        CursorShape::Hidden => None,
        CursorShape::Block => Some(CursorDraw::Block { x, y, w, h }),
        CursorShape::Underline => Some(CursorDraw::Underline {
            x,
            y: y1 - BAR_THICKNESS,
            w,
        }),
        CursorShape::Beam => Some(CursorDraw::Beam { x, y, h }),
        CursorShape::HollowBlock => Some(CursorDraw::Hollow { x, y, w, h }),
    }
}
