//! Primitivas de pintura compartidas por las vistas, sin dependencia de
//! `drawer` ni `chrome`: color empaquetado, relleno, iconos, texto literal
//! bajo clip y medidas monoespaciadas.
//!
//! Diferencias semánticas que se conservan a propósito:
//! - [`Painter::label`] coloca el texto en la columna `x`, centrado
//!   verticalmente como una fila de una celda y recortado a `rect`.
//! - [`Painter::label_in_rect`] pinta desde la esquina superior izquierda de
//!   `rect`, con la altura completa del rectángulo como fila y clip al rect.
//! - [`text_width`] cuenta escalares Unicode (no bytes); las vistas con otras
//!   estimaciones (p. ej. bytes o textos acotados) mantienen su fórmula local.
//! - [`draw_text`] trunca a [`TEXT_MAX_CHARS`] caracteres antes del shaping y
//!   sanea controles/newlines; el guard del compositor comparte la constante
//!   para no aprobar texto que no se pintaría íntegro.

use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Shaping, SwashCache};

use crate::icons::{self, IconKind};
use crate::panes::PixelRect;
use crate::renderer::{self, CellMetrics};
use crate::theme::Theme;

/// Máximo de caracteres que [`draw_text`] pinta de una cadena.
pub const TEXT_MAX_CHARS: usize = 160;

#[cfg(target_os = "macos")]
/// Mezcla lineal de `fg` sobre `bg` (`alpha` 0..=1). El búfer es opaco, así
/// que esto es la forma de bajar la intensidad de un color de acento.
pub fn blend(fg: Color, bg: Color, alpha: f32) -> Color {
    let alpha = alpha.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (f32::from(a) * alpha + f32::from(b) * (1.0 - alpha)).round() as u8;
    Color::rgb(
        mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()),
        mix(fg.b(), bg.b()),
    )
}

/// `Color` de cosmic-text a píxel opaco `0x00RRGGBB` (como `icons`).
pub fn pack(color: Color) -> u32 {
    ((color.r() as u32) << 16) | ((color.g() as u32) << 8) | color.b() as u32
}

/// Ancho estimado en píxeles de `text` en celdas monoespaciadas, contando
/// escalares Unicode y con un ancho de celda mínimo de 1 px.
pub fn text_width(text: &str, cell_w: f32) -> i32 {
    ((text.chars().count() as f32) * cell_w.max(1.0)).ceil() as i32
}

fn truncate_text(text: &str) -> &str {
    text.char_indices()
        .nth(TEXT_MAX_CHARS)
        .map_or(text, |(limit, _)| &text[..limit])
}

/// Dibuja una línea de texto literal bajo clip (glifos de cosmic-text sobre
/// el canvas compartido); devuelve la `y` de la fila siguiente.
#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    row_h: i32,
    text: &str,
    fg: Color,
    clip: (i32, i32, i32, i32),
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    buffer: &mut Buffer,
) -> i32 {
    let mut attrs = Attrs::new().family(Family::Monospace);
    attrs.color_opt = Some(fg);
    let text = truncate_text(text);
    let label = flux_files::escape_controls(text).replace('\n', "\\x0a");
    buffer.set_text(&label, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(font_system, false);
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical = glyph.physical((x as f32, y as f32 + run.line_y), 1.0);
            swash_cache.with_pixels(font_system, physical.cache_key, fg, |dx, dy, pixel| {
                let px = physical.x + dx;
                let py = physical.y + dy;
                if px < clip.0 || py < clip.1 || px >= clip.2 || py >= clip.3 {
                    return;
                }
                renderer::blend_pixel(pixels, width, height, px, py, pixel);
            });
        }
    }
    y + row_h
}

/// Referencias de pintado compartidas por las vistas; no posee estado de UI.
pub struct Painter<'a> {
    pub theme: &'a Theme,
    pub pixels: &'a mut [u32],
    pub width: u32,
    pub height: u32,
    pub metrics: &'a CellMetrics,
    pub font_system: &'a mut FontSystem,
    pub swash_cache: &'a mut SwashCache,
    pub buffer: &'a mut Buffer,
}

impl Painter<'_> {
    pub fn fill(&mut self, rect: PixelRect, color: Color) {
        renderer::fill_rect(
            self.pixels,
            self.width,
            self.height,
            rect.x0,
            rect.y0,
            rect.x1,
            rect.y1,
            color,
        );
    }

    pub fn label(&mut self, rect: PixelRect, x: i32, text: &str, color: Color) {
        if x >= rect.x1 || rect.y0 >= rect.y1 || text.is_empty() {
            return;
        }
        let row_h = self.metrics.cell_height.max(1.0) as i32;
        let y = rect.y0 + (rect.y1 - rect.y0 - row_h).max(0) / 2;
        draw_text(
            self.pixels,
            self.width,
            self.height,
            x,
            y,
            row_h,
            text,
            color,
            (rect.x0, rect.y0, rect.x1, rect.y1),
            self.font_system,
            self.swash_cache,
            self.buffer,
        );
    }

    /// Texto en la esquina superior izquierda de `rect`, recortado a todo el
    /// rectángulo (semántica de paleta/ajustes/bloques; distinto de
    /// [`Painter::label`], que centra una fila de una celda y toma `x`).
    pub fn label_in_rect(&mut self, rect: PixelRect, text: &str, color: Color) {
        if rect.x1 > rect.x0 && rect.y1 > rect.y0 {
            draw_text(
                self.pixels,
                self.width,
                self.height,
                rect.x0,
                rect.y0,
                rect.y1 - rect.y0,
                text,
                color,
                (rect.x0, rect.y0, rect.x1, rect.y1),
                self.font_system,
                self.swash_cache,
                self.buffer,
            );
        }
    }

    /// Icono centrado en `rect` con el tamaño pedido, recortado a `rect`.
    pub fn icon(&mut self, kind: IconKind, rect: PixelRect, size: i32, color: Color) {
        let x = rect.x0 + (rect.x1 - rect.x0 - size).max(0) / 2;
        let y = rect.y0 + (rect.y1 - rect.y0 - size).max(0) / 2;
        icons::draw_icon(
            self.pixels,
            self.width,
            self.height,
            kind,
            x,
            y,
            size,
            pack(color),
            Some((rect.x0, rect.y0, rect.x1, rect.y1)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::Metrics;

    #[test]
    fn pack_rgb_opaco_sin_alpha() {
        assert_eq!(pack(Color::rgba(0x12, 0x34, 0x56, 0x7f)), 0x0012_3456);
        assert_eq!(pack(Color::rgb(0, 0, 0)), 0);
        assert_eq!(pack(Color::rgb(255, 255, 255)), 0x00ff_ffff);
    }

    #[test]
    fn text_width_cuenta_escalares_y_ancho_minimo() {
        assert_eq!(text_width("abc", 8.0), 24);
        assert_eq!(text_width("éé", 7.5), 15);
        // Dos escalares CJK cuentan dos caracteres (no bytes ni columnas).
        assert_eq!(text_width("世界", 8.0), 16);
        assert_eq!(text_width("", 8.0), 0);
        // El ancho de celda se acota a 1 px como mínimo.
        assert_eq!(text_width("ab", 0.0), 2);
        assert_eq!(text_width("ab", 0.25), 2);
    }

    #[test]
    fn draw_text_trunca_en_la_constante_compartida() {
        let largo = "é".repeat(TEXT_MAX_CHARS + 5);
        assert_eq!(truncate_text(&largo).chars().count(), TEXT_MAX_CHARS);
        assert_eq!(truncate_text("corto"), "corto");
        let exacto = "x".repeat(TEXT_MAX_CHARS);
        assert_eq!(truncate_text(&exacto).len(), TEXT_MAX_CHARS);
    }

    #[test]
    fn fill_icon_y_texto_respetan_clip_y_devuelven_fila() {
        let (width, height) = (32u32, 16u32);
        let mut pixels = vec![0u32; (width * height) as usize];
        let theme = Theme::default();
        let metrics = CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let mut font_system = FontSystem::new();
        let mut swash_cache = SwashCache::new();
        let mut buffer = Buffer::new(&mut font_system, Metrics::new(14.0, 16.0));
        let mut painter = Painter {
            theme: &theme,
            pixels: &mut pixels,
            width,
            height,
            metrics: &metrics,
            font_system: &mut font_system,
            swash_cache: &mut swash_cache,
            buffer: &mut buffer,
        };
        let color = Color::rgb(0x11, 0x22, 0x33);
        painter.fill(
            PixelRect {
                x0: 0,
                y0: 0,
                x1: 8,
                y1: 8,
            },
            color,
        );
        assert_eq!(painter.pixels[0], pack(color));
        assert_eq!(painter.pixels[8], 0);
        let before = painter.pixels.to_vec();
        // Texto con clip estrecho: solo cambia píxeles dentro del clip y
        // devuelve la fila siguiente.
        let clip = (0, 0, 16, 8);
        let next_y = draw_text(
            painter.pixels,
            width,
            height,
            0,
            0,
            16,
            "recortado",
            color,
            clip,
            painter.font_system,
            painter.swash_cache,
            painter.buffer,
        );
        assert_eq!(next_y, 16);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                if x < clip.0 || y < clip.1 || x >= clip.2 || y >= clip.3 {
                    let index = (y as u32 * width + x as u32) as usize;
                    assert_eq!(painter.pixels[index], before[index]);
                }
            }
        }
        // Rect degenerado en label_in_rect: no pinta ni entra en pánico.
        painter.label_in_rect(
            PixelRect {
                x0: 4,
                y0: 4,
                x1: 4,
                y1: 8,
            },
            "x",
            color,
        );
        painter.label_in_rect(
            PixelRect {
                x0: 0,
                y0: 0,
                x1: 8,
                y1: 8,
            },
            "hola",
            color,
        );
    }
}
