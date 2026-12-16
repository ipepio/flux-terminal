//! Pintado de la rejilla VT: filas, fondos, selección, decoración,
//! glifos y cursor sobre una superficie recortada.

use cosmic_text::{Attrs, Buffer, Color, FontSystem, SwashCache};
use flux_terminal::{CellColor, CursorShape, SnapshotCell, SnapshotCursor, VisibleSnapshot};

use crate::config::CursorStyleConfig;
use crate::panes;
use crate::selection::SelectionRange;
use crate::theme::Theme;

use super::cell_has_text;
use super::colors::{cell_colors_with, selection_fg};
use super::glyph::{GlyphCache, cell_attrs_with, draw_cell_glyph};
use super::pixels::{clear_surface, fill_rect};
use super::{BAR_THICKNESS, CellMetrics, CursorDraw, cell_edges, cursor_draw};

/// Celdas de ancho que ocupa el fondo de la celda: 0 para espaciadoras de
/// carácter ancho (no se dibujan), 2 para la base de un carácter ancho.
pub fn cell_bg_span(cell: &SnapshotCell) -> usize {
    if cell.wide_spacer {
        0
    } else if cell.wide {
        2
    } else {
        1
    }
}

/// Columnas resaltadas de la selección en una fila, expandiendo el grupo
/// ancho: si media mitad del carácter ancho está seleccionada, se resaltan
/// las dos. El placeholder de wrap ancho (`leading_wide_spacer`) se
/// resalta solo en su propia columna (límite del slice; no se expande a
/// filas vecinas).
pub(super) fn row_highlight_cols(
    range: &SelectionRange,
    row_idx: usize,
    row: &[SnapshotCell],
) -> Vec<bool> {
    let columns = row.len();
    let mut cols = vec![false; columns];
    if columns == 0 || row_idx < range.start.row || row_idx > range.end.row {
        return cols;
    }
    let last = columns - 1;
    let col_start = if row_idx == range.start.row {
        range.start.col.min(last)
    } else {
        0
    };
    let col_end = if row_idx == range.end.row {
        range.end.col.min(last)
    } else {
        last
    };
    for col in col_start..=col_end {
        cols[col] = true;
        let cell = &row[col];
        // Base ancha: resalta su espaciadora (misma fila).
        if cell.wide && !cell.wide_spacer && !cell.leading_wide_spacer && col + 1 < columns {
            cols[col + 1] = true;
        }
        // Espaciadora ancha: resalta su base (misma fila).
        if cell.wide_spacer && col > 0 {
            cols[col - 1] = true;
        }
    }
    cols
}

fn is_highlighted(highlighted: &[bool], col: usize) -> bool {
    highlighted.get(col).copied().unwrap_or(false)
}

/// Estado de pintado de una rejilla recortada; separa cada pase por fila.
struct GridPainter<'a> {
    pixels: &'a mut [u32],
    width: u32,
    height: u32,
    metrics: &'a CellMetrics,
    font_system: &'a mut FontSystem,
    swash_cache: &'a mut SwashCache,
    buffer: &'a mut Buffer,
    theme: &'a Theme,
    font_family: Option<&'a str>,
    cursor_style: CursorStyleConfig,
    clip: Option<panes::PixelRect>,
    origin: (i32, i32),
    glyphs: GlyphCache,
}

impl GridPainter<'_> {
    fn clipped(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<(i32, i32, i32, i32)> {
        match self.clip {
            None => Some((x0, y0, x1, y1)),
            Some(c) => {
                let x0 = x0.max(c.x0);
                let y0 = y0.max(c.y0);
                let x1 = x1.min(c.x1);
                let y1 = y1.min(c.y1);
                if x0 < x1 && y0 < y1 {
                    Some((x0, y0, x1, y1))
                } else {
                    None
                }
            }
        }
    }

    fn cell_rect(&self, col: usize, span: usize, row: usize) -> (i32, i32, i32, i32) {
        let (ox, oy) = self.origin;
        let (x0, y0, x1, y1) = cell_edges(col, span, row, self.metrics);
        (x0 + ox, y0 + oy, x1 + ox, y1 + oy)
    }

    fn fill_clipped(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        if let Some((cx0, cy0, cx1, cy1)) = self.clipped(x0, y0, x1, y1) {
            fill_rect(
                self.pixels,
                self.width,
                self.height,
                cx0,
                cy0,
                cx1,
                cy1,
                color,
            );
        }
    }

    fn paint(mut self, snapshot: &VisibleSnapshot, selection: Option<SelectionRange>) {
        for (row_idx, row) in snapshot.rows.iter().enumerate() {
            let mask = selection
                .filter(|range| (range.start.row..=range.end.row).contains(&row_idx))
                .map(|range| row_highlight_cols(&range, row_idx, row));
            let highlighted = mask.as_deref().unwrap_or(&[]);
            self.paint_backgrounds(row_idx, row, highlighted);
            self.paint_selection(row_idx, highlighted);
            self.paint_content(row_idx, row, highlighted);
        }
        self.paint_cursor(snapshot);
    }

    /// Pase 1: fondo de celda. Las columnas resaltadas se omiten: el
    /// resaltado las pinta encima (un grupo ancho se resalta en sus dos
    /// columnas, así omitir el fondo de la base ancha no deja huecos).
    fn paint_backgrounds(&mut self, row_idx: usize, row: &[SnapshotCell], highlighted: &[bool]) {
        for (col_idx, cell) in row.iter().enumerate() {
            // Espaciadoras de carácter ancho: ni fondo ni glifo, y las
            // columnas posteriores mantienen su posición absoluta.
            let span = super::cell_bg_span(cell);
            if span == 0
                || is_highlighted(highlighted, col_idx)
                || (cell.bg == CellColor::Default && !cell.style.inverse)
            {
                continue;
            }
            let (x0, y0, x1, y1) = self.cell_rect(col_idx, span, row_idx);
            let Some((bx0, by0, bx1, by1)) = self.clipped(x0, y0, x1, y1) else {
                continue;
            };
            let (_, bg) = cell_colors_with(cell, self.theme.text, self.theme.bg, self.theme);
            if bg != self.theme.bg {
                fill_rect(self.pixels, self.width, self.height, bx0, by0, bx1, by1, bg);
            }
        }
    }

    /// Pase 2: resaltado de selección, un rectángulo por columna
    /// resaltada (los grupos anchos quedan cubiertos por sus dos
    /// columnas).
    fn paint_selection(&mut self, row_idx: usize, highlighted: &[bool]) {
        if !highlighted.iter().any(|h| *h) {
            return;
        }
        for (col_idx, &hl) in highlighted.iter().enumerate() {
            if !hl {
                continue;
            }
            let (x0, y0, x1, y1) = self.cell_rect(col_idx, 1, row_idx);
            self.fill_clipped(x0, y0, x1, y1, self.theme.sel_bg);
        }
    }

    /// Pase 3: decoración y glifos sobre fondo/resaltado.
    fn paint_content(&mut self, row_idx: usize, row: &[SnapshotCell], highlighted: &[bool]) {
        for (col_idx, cell) in row.iter().enumerate() {
            let span = super::cell_bg_span(cell);
            if span == 0
                || cell.style.hidden
                || (!cell_has_text(cell)
                    && !cell.style.underline
                    && !cell.style.double_underline
                    && !cell.style.strikeout)
            {
                continue;
            }
            let (x0, y0, x1, y1) = self.cell_rect(col_idx, span, row_idx);
            if let Some(c) = self.clip
                && !c.intersects(x0, y0, x1, y1)
            {
                continue;
            }
            let (fg, _) = cell_colors_with(cell, self.theme.text, self.theme.bg, self.theme);
            // Celda resaltada: fg de contraste del resaltado.
            let fg = if is_highlighted(highlighted, col_idx) {
                selection_fg(cell, self.theme)
            } else {
                fg
            };

            // Decoración: válida también sobre espacios (p. ej. líneas
            // subrayadas de la VT); nunca si `hidden`. Ancho de la base
            // ancha cuando aplica.
            self.paint_decoration(cell, fg, x0, y0, x1, y1);

            if cell_has_text(cell) {
                // Glifos recortados al rectángulo del panel (y a su celda
                // para los anchos): nada de píxeles entre paneles.
                let glyph_clip = if span > 1 {
                    self.clipped(x0, y0, x1, y1)
                } else {
                    self.clip.map(|c| (c.x0, c.y0, c.x1, c.y1))
                };
                let font_family = self.font_family;
                let attrs = cell_attrs_with(cell, fg, font_family);
                self.paint_glyph(cell, &attrs, x0 as f32, y0 as f32, glyph_clip);
            }
        }
    }

    fn paint_decoration(
        &mut self,
        cell: &SnapshotCell,
        fg: Color,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
    ) {
        if cell.style.underline || cell.style.double_underline {
            let bars = if cell.style.double_underline { 2 } else { 1 };
            for bar in 0..bars {
                let bar_y = y1 - 3 - bar * 3;
                self.fill_clipped(x0, bar_y, x1, bar_y + BAR_THICKNESS, fg);
            }
        }
        if cell.style.strikeout {
            let bar_y = (y0 + y1) / 2;
            self.fill_clipped(x0, bar_y, x1, bar_y + BAR_THICKNESS, fg);
        }
    }

    fn paint_glyph(
        &mut self,
        cell: &SnapshotCell,
        attrs: &Attrs<'_>,
        x: f32,
        y: f32,
        clip: Option<(i32, i32, i32, i32)>,
    ) {
        draw_cell_glyph(
            self.buffer,
            self.font_system,
            self.swash_cache,
            &mut self.glyphs,
            cell,
            attrs,
            x,
            y,
            clip,
            self.pixels,
            self.width,
            self.height,
        );
    }

    /// Cursor al final, sobre el contenido. Sobre un carácter ancho cubre
    /// sus 2 celdas.
    fn paint_cursor(&mut self, snapshot: &VisibleSnapshot) {
        let Some(cursor) = &snapshot.cursor else {
            return;
        };
        let cell = snapshot
            .rows
            .get(cursor.row)
            .and_then(|row| row.get(cursor.column));
        let span = cell
            .map(super::cell_bg_span)
            .filter(|s| *s > 0)
            .unwrap_or(1);
        let shape = match (cursor.shape, self.cursor_style) {
            (CursorShape::Block, CursorStyleConfig::Beam) => CursorShape::Beam,
            (CursorShape::Block, CursorStyleConfig::Underline) => CursorShape::Underline,
            (shape, _) => shape,
        };
        let cursor = SnapshotCursor { shape, ..*cursor };
        if let Some(draw) = cursor_draw(&cursor, span, self.metrics, self.width, self.height) {
            let (ox, oy) = self.origin;
            match draw {
                CursorDraw::Block { x, y, w, h } => {
                    let (x, y) = (x + ox, y + oy);
                    self.fill_clipped(x, y, x + w, y + h, self.theme.text);
                    // Glifo de la celda del cursor en el color de contraste
                    // del bloque (theme.bg), también sobre celdas
                    // `inverse`: nunca el mismo color que el bloque. Nunca si
                    // la celda está `hidden`.
                    if let Some(cell) = cell
                        && cell_has_text(cell)
                        && !cell.style.hidden
                        && let Some(gclip) = self.clipped(x, y, x + w, y + h)
                    {
                        let font_family = self.font_family;
                        let attrs = cell_attrs_with(cell, self.theme.bg, font_family);
                        self.paint_glyph(cell, &attrs, x as f32, y as f32, Some(gclip));
                    }
                }
                CursorDraw::Underline { x, y, w } => {
                    let (x, y) = (x + ox, y + oy);
                    self.fill_clipped(x, y, x + w, y + BAR_THICKNESS, self.theme.text);
                }
                CursorDraw::Beam { x, y, h } => {
                    let (x, y) = (x + ox, y + oy);
                    self.fill_clipped(x, y, x + BAR_THICKNESS, y + h, self.theme.text);
                }
                CursorDraw::Hollow { x, y, w, h } => {
                    let (x, y) = (x + ox, y + oy);
                    let t = BAR_THICKNESS;
                    for (rx0, ry0, rx1, ry1) in [
                        (x, y, x + w, y + t),
                        (x, y + h - t, x + w, y + h),
                        (x, y, x + t, y + h),
                        (x + w - t, y, x + w, y + h),
                    ] {
                        self.fill_clipped(rx0, ry0, rx1, ry1, self.theme.text);
                    }
                }
            }
        }
    }
}

/// Pintado completo del snapshot en la superficie: fondos por celda (anchos
/// de 2 celdas recortados a la derecha), glifos por celda (combinantes en
/// la celda base, espaciadoras ignoradas), decoración y cursor.
#[cfg(test)]
/// El clip, cuando existe, es también el origen del grid local del panel.
#[allow(clippy::too_many_arguments)]
pub fn render_snapshot(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    snapshot: &VisibleSnapshot,
    metrics: &CellMetrics,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    buffer: &mut Buffer,
    selection: Option<SelectionRange>,
    clip: Option<panes::PixelRect>,
) {
    render_snapshot_in_rect(
        pixels,
        width,
        height,
        snapshot,
        metrics,
        font_system,
        swash_cache,
        buffer,
        selection,
        clip,
        &Theme::default(),
        None,
        CursorStyleConfig::Block,
    );
}

/// The clip, if set, is also the origin of the terminal grid.
#[allow(clippy::too_many_arguments)]
pub fn render_snapshot_in_rect(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    snapshot: &VisibleSnapshot,
    metrics: &CellMetrics,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    buffer: &mut Buffer,
    selection: Option<SelectionRange>,
    clip: Option<panes::PixelRect>,
    theme: &Theme,
    font_family: Option<&str>,
    cursor_style: CursorStyleConfig,
) {
    // Recorte al rectángulo del panel: celdas, decoraciones, glifos y cursor
    // fuera del recorte se omiten; un recorte ausente pinta la superficie
    // completa (caso de una sola sesión).
    let origin = clip.map_or((0, 0), |c| (c.x0, c.y0));
    if let Some(rect) = clip {
        fill_rect(
            pixels, width, height, rect.x0, rect.y0, rect.x1, rect.y1, theme.bg,
        );
    } else {
        clear_surface(pixels, theme.bg);
    }

    let painter = GridPainter {
        pixels,
        width,
        height,
        metrics,
        font_system,
        swash_cache,
        buffer,
        theme,
        font_family,
        cursor_style,
        clip,
        origin,
        glyphs: GlyphCache::new(),
    };
    painter.paint(snapshot, selection);
}
