//! Texto de celda, atributos y caché de shaping por panel.

use cosmic_text::{
    Attrs, Buffer, Color, FontSystem, LayoutGlyph, Shaping, Style, SwashCache, Weight,
};
use flux_terminal::SnapshotCell;

use super::DIM_ALPHA;
use super::metrics::family;
use super::pixels::blend_pixel;

/// Texto de una celda: carácter base + combinantes en la misma celda.
pub fn cell_text(cell: &SnapshotCell) -> String {
    let mut text = String::with_capacity(1 + cell.combining.as_deref().map_or(0, <[_]>::len));
    text.push(cell.base);
    if let Some(combining) = &cell.combining {
        text.extend(combining.iter().copied());
    }
    text
}

/// ¿La celda lleva texto dibujable (base no espacio o combinantes)? Evita
/// construir `cell_text` y alocar para cada espacio vacío.
pub fn cell_has_text(cell: &SnapshotCell) -> bool {
    cell.base != ' ' || cell.combining.is_some()
}

/// Attrs de cosmic-text para una celda: color (con aproximación `dim`),
/// peso `bold` y estilo `italic`.
pub(super) fn cell_attrs_with<'a>(
    cell: &SnapshotCell,
    fg: Color,
    font_family: Option<&'a str>,
) -> Attrs<'a> {
    let mut attrs = Attrs::new().family(family(font_family));
    let fg = if cell.style.dim {
        Color::rgba(fg.r(), fg.g(), fg.b(), DIM_ALPHA)
    } else {
        fg
    };
    attrs.color_opt = Some(fg);
    if cell.style.bold {
        attrs.weight = Weight::BOLD;
    }
    if cell.style.italic {
        attrs.style = Style::Italic;
    }
    attrs
}

/// Solo durante el pintado de un panel: familia, tamaño y DPI son constantes.
/// Máximo 94 caracteres ASCII × 4 estilos. Ni texto de líneas ni bitmaps.
/// Se guarda la geometría, no el color ni la posición final del glifo.
pub(super) type GlyphCache = std::collections::HashMap<(char, bool, bool), (LayoutGlyph, f32)>;

/// Posición y recorte se calculan de nuevo incluso si se reutiliza el shaping.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_cell_glyph(
    buffer: &mut Buffer,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    cache: &mut GlyphCache,
    cell: &SnapshotCell,
    attrs: &Attrs<'_>,
    x: f32,
    y: f32,
    clip: Option<(i32, i32, i32, i32)>,
    pixels: &mut [u32],
    width: u32,
    height: u32,
) {
    let key = (cell.base, cell.style.bold, cell.style.italic);
    let cacheable = cell.base.is_ascii_graphic() && cell.combining.is_none() && !cell.wide;
    let base = attrs.color_opt.expect("cell attributes supply a color");
    let mut paint = |fonts: &mut FontSystem, glyph: &LayoutGlyph, line_y: f32, color| {
        let physical = glyph.physical((x, y + line_y), 1.0);
        swash_cache.with_pixels(fonts, physical.cache_key, color, |dx, dy, pixel| {
            let px = physical.x + dx;
            let py = physical.y + dy;
            if let Some((cx0, cy0, cx1, cy1)) = clip
                && (px < cx0 || py < cy0 || px >= cx1 || py >= cy1)
            {
                return;
            }
            blend_pixel(pixels, width, height, px, py, pixel);
        });
    };
    if cacheable && let Some((glyph, line_y)) = cache.get(&key) {
        paint(font_system, glyph, *line_y, base);
        return;
    }
    let mut utf8 = [0; 4];
    let combined;
    let text = if cell.combining.is_some() {
        combined = cell_text(cell);
        combined.as_str()
    } else {
        cell.base.encode_utf8(&mut utf8)
    };
    buffer.set_text(text, attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(font_system, false);
    let mut runs = buffer.layout_runs();
    let Some(first) = runs.next() else { return };
    let mut rest = runs.peekable();
    if cacheable
        && let [glyph] = first.glyphs
        && rest.peek().is_none()
    {
        let mut shape = glyph.clone();
        shape.color_opt = None;
        cache.insert(key, (shape, first.line_y));
    }
    for run in std::iter::once(first).chain(rest) {
        for glyph in run.glyphs {
            paint(
                font_system,
                glyph,
                run.line_y,
                glyph.color_opt.unwrap_or(base),
            );
        }
    }
}
