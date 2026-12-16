//! Vista de metadata OSC no confiable: solo pinta texto, sin acciones ni E/S.
//! Visor modal de tarjetas: backdrop oscurecido (~45 %, como la paleta),
//! tarjeta redondeada y mini-tarjetas por bloque con botón Close clicable.

use std::time::Duration;

use cosmic_text::Color;
use flux_terminal::{CommandBlock, ShellSnapshot};

use crate::{
    icons::{self, IconKind},
    painter::{Painter, pack, text_width},
    panes::PixelRect,
    renderer,
};

const MAX_ROWS: i32 = 12;
const FRAME_PX: i32 = 3; // Dos bordes y el separador.
const PAD: i32 = 8;
/// Radio de las esquinas de la tarjeta modal redondeada (como la paleta).
const CARD_RADIUS: i32 = 10;
/// Alpha sutil de negro para el backdrop del modal (~45 %, como palette.rs).
const BACKDROP_ALPHA: u8 = 115;

#[derive(Default)]
pub struct BlocksOverlay {
    open: bool,
    scroll: usize,
}

impl BlocksOverlay {
    pub fn open(&mut self) {
        *self = Self {
            open: true,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn toggle(&mut self) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn scroll_up(&mut self) {
        self.scroll = self.scroll.saturating_sub(1);
    }

    pub fn scroll_down(&mut self, total: usize, visible: usize) {
        self.scroll = self
            .scroll
            .saturating_add(1)
            .min(max_scroll(total, visible));
    }
}

fn max_scroll(total: usize, visible: usize) -> usize {
    if visible == 0 {
        0
    } else {
        total.saturating_sub(visible)
    }
}

pub fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs == 0 {
        format!("{}ms", d.as_millis())
    } else if secs < 60 {
        format!("{:.1}s", d.as_secs_f64())
    } else {
        format!("{}m{}s", secs / 60, secs % 60)
    }
}

pub fn overlay_rect(width: u32, height: u32, row_h: i32) -> Option<PixelRect> {
    if width < 200 || height < 120 {
        return None;
    }
    let width = width.min(i32::MAX as u32) as i32;
    let height = height.min(i32::MAX as u32) as i32;
    let row_h = row_h.max(1);
    let rows = MAX_ROWS.min((height - 16 - FRAME_PX) / row_h);
    if rows < 4 {
        return None;
    }
    let w = 600.min(width - 32);
    let h = rows * row_h + FRAME_PX;
    let x0 = (width - w) / 2;
    let y0 = (height - h) / 2;
    Some(PixelRect {
        x0,
        y0,
        x1: x0 + w,
        y1: y0 + h,
    })
}

pub(crate) fn visible_rows(rect: PixelRect, row_h: i32) -> usize {
    let rows = (rect.y1 - rect.y0 - FRAME_PX) / row_h.max(1);
    (rows.min(MAX_ROWS) - 2).max(0) as usize
}

/// Rect del botón Close de la cabecera (compartido por render y hit_close).
fn close_rect(rect: PixelRect, metrics: &renderer::CellMetrics) -> PixelRect {
    let row_h = (metrics.cell_height.max(1.0)) as i32;
    let size = row_h.saturating_sub(4).clamp(6, row_h.max(6));
    let x1 = rect.x1 - PAD;
    let x0 = x1 - size;
    let y0 = rect.y0 + 1 + (row_h - size).max(0) / 2;
    PixelRect {
        x0,
        y0,
        x1,
        y1: y0 + size,
    }
}

/// Hit-testing puro: ¿el clic cae en el botón Close de la cabecera?
/// (mismo rectángulo que pinta `render`).
pub fn hit_close(rect: PixelRect, metrics: &renderer::CellMetrics, x: i32, y: i32) -> bool {
    close_rect(rect, metrics).contains(x, y)
}

/// Fondo atenuado y tarjeta modal del visor.
pub fn render(
    painter: &mut Painter<'_>,
    rect: PixelRect,
    overlay: &BlocksOverlay,
    enabled: bool,
    snapshot: Option<&ShellSnapshot>,
) {
    // Backdrop: negro sutil (~45 %) sobre el framebuffer visible (igual que
    // la paleta de comandos).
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
    if rect.x1 - rect.x0 < 3 || rect.y1 - rect.y0 < 3 {
        return;
    }
    paint_card(painter, rect);
    let row_h = painter.metrics.cell_height.max(1.0) as i32;
    paint_header(painter, rect, row_h);
    let rows = visible_rows(rect, row_h);
    if rows == 0 {
        return;
    }
    let header_y1 = rect.y0 + 1 + row_h;
    let content = PixelRect {
        x0: rect.x0 + PAD,
        x1: rect.x1 - PAD,
        y0: header_y1 + 1,
        // La última fila es el pie de pista.
        y1: rect.y1 - 1 - row_h,
    };
    let recent = snapshot
        .filter(|_| enabled)
        .map_or(&[][..], |snap| snap.recent.as_slice());
    paint_rows(painter, content, row_h, rows, overlay, recent, enabled);
    paint_footer(painter, rect, row_h);
}

fn paint_card(painter: &mut Painter<'_>, rect: PixelRect) {
    let theme = painter.theme;
    let clip = Some((0, 0, painter.width as i32, painter.height as i32));
    // Tarjeta modal redondeada: superficie y borde de foco.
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

fn paint_header(painter: &mut Painter<'_>, rect: PixelRect, row_h: i32) {
    let theme = painter.theme;
    let clip = Some((0, 0, painter.width as i32, painter.height as i32));
    // Cabecera: icono Terminal + título + botón Close clicable.
    let header = PixelRect {
        y1: rect.y0 + 1 + row_h,
        ..rect
    };
    let icon_size = row_h.saturating_sub(4).clamp(6, row_h.max(6));
    let icon_y = header.y0 + 1 + (row_h - icon_size).max(0) / 2;
    icons::draw_icon(
        painter.pixels,
        painter.width,
        painter.height,
        IconKind::Terminal,
        header.x0 + PAD,
        icon_y,
        icon_size,
        pack(theme.bright),
        clip,
    );
    let close = close_rect(rect, painter.metrics);
    painter.label_in_rect(
        PixelRect {
            x0: header.x0 + PAD + icon_size + PAD,
            x1: close.x0 - PAD,
            ..header
        },
        "Command Blocks (OSC 133 · untrusted)",
        theme.bright,
    );
    icons::draw_icon(
        painter.pixels,
        painter.width,
        painter.height,
        IconKind::Close,
        close.x0,
        close.y0,
        close.x1 - close.x0,
        pack(theme.muted),
        clip,
    );
    // Separador de la cabecera.
    painter.fill(
        PixelRect {
            y0: header.y1,
            y1: header.y1 + 1,
            ..rect
        },
        theme.line,
    );
}

fn paint_rows(
    painter: &mut Painter<'_>,
    content: PixelRect,
    row_h: i32,
    rows: usize,
    overlay: &BlocksOverlay,
    recent: &[CommandBlock],
    enabled: bool,
) {
    let theme = painter.theme;
    let row = |index: usize| PixelRect {
        y0: content.y0 + index as i32 * row_h,
        y1: content.y0 + (index as i32 + 1) * row_h,
        ..content
    };
    if !enabled {
        painter.label_in_rect(
            row(0),
            "Shell integration off · launch with FLUX_SHELL_INTEGRATION=1",
            theme.muted,
        );
        if rows > 1 {
            painter.label_in_rect(row(1), "source contrib/flux.{bash,zsh,fish}", theme.muted);
        }
        return;
    }
    if recent.is_empty() {
        painter.label_in_rect(row(0), "(no OSC 133 blocks recorded yet)", theme.muted);
        return;
    }
    let start = overlay.scroll().min(max_scroll(recent.len(), rows));
    for (offset, (index, block)) in recent
        .iter()
        .enumerate()
        .rev()
        .skip(start)
        .take(rows)
        .enumerate()
    {
        paint_block_row(painter, row(offset), index, block);
    }
}

fn paint_block_row(painter: &mut Painter<'_>, band: PixelRect, index: usize, block: &CommandBlock) {
    let theme = painter.theme;
    let clip = Some((0, 0, painter.width as i32, painter.height as i32));
    // Mini-tarjeta con borde: solo metadata OSC no confiable.
    let card = PixelRect {
        x0: band.x0,
        y0: band.y0 + 1,
        x1: band.x1,
        y1: band.y1 - 1,
    };
    icons::stroke_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        card.x0,
        card.y0,
        card.x1,
        card.y1,
        4,
        1,
        pack(theme.line),
        clip,
    );
    let (mark, status, color) = match block.exit_code {
        Some(0) => ("✓".to_string(), "exit 0".to_string(), theme.green),
        Some(code) => ("×".to_string(), format!("exit {code}"), theme.red),
        None => ("?".to_string(), "exit ?".to_string(), theme.yellow),
    };
    let fields: Vec<(String, Color)> = vec![
        (mark, color),
        (format!("#{}", index + 1), theme.bright),
        (status, theme.text),
        (format_duration(block.elapsed), theme.text),
    ];
    let mut x = card.x0 + 6;
    for (text, color) in &fields {
        let width = text_width(text, painter.metrics.cell_width);
        if x + width + 6 > card.x1 {
            break;
        }
        painter.label_in_rect(
            PixelRect {
                x0: x,
                x1: x + width + 6,
                ..card
            },
            text,
            *color,
        );
        x += width + 6;
    }
    if let Some(path) = &block.cwd {
        // Metadata no confiable: se muestra como texto literal.
        painter.label_in_rect(
            PixelRect {
                x0: x,
                x1: card.x1,
                ..card
            },
            &format!("osc: {}", path.to_string_lossy()),
            theme.muted,
        );
    }
}

fn paint_footer(painter: &mut Painter<'_>, rect: PixelRect, row_h: i32) {
    let theme = painter.theme;
    painter.label_in_rect(
        PixelRect {
            y0: rect.y1 - 1 - row_h,
            y1: rect.y1 - 1,
            ..rect
        },
        "Wheel · Up/Down: scroll · Esc: close",
        theme.muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use cosmic_text::{Buffer, FontSystem, Metrics, SwashCache};
    use flux_terminal::CommandBlock;

    #[test]
    fn duration_units_and_boundaries() {
        for (ms, expected) in [
            (0, "0ms"),
            (999, "999ms"),
            (1000, "1.0s"),
            (2345, "2.3s"),
            (59_900, "59.9s"),
            (60_000, "1m0s"),
            (123_900, "2m3s"),
        ] {
            assert_eq!(format_duration(Duration::from_millis(ms)), expected);
        }
    }

    #[test]
    fn scrolling_is_bounded_and_reset_on_close() {
        let mut overlay = BlocksOverlay::default();
        assert!(!overlay.is_open());
        overlay.toggle();
        assert!(overlay.is_open());
        overlay.scroll_up();
        overlay.scroll_down(1, 2);
        assert_eq!(overlay.scroll(), 0);
        for _ in 0..10 {
            overlay.scroll_down(5, 2);
        }
        assert_eq!(overlay.scroll(), 3);
        overlay.scroll_up();
        assert_eq!(overlay.scroll(), 2);
        overlay.scroll_down(5, 0);
        assert_eq!(overlay.scroll(), 0);
        overlay.scroll_down(5, 2);
        overlay.toggle();
        assert!(!overlay.is_open());
        assert_eq!(overlay.scroll(), 0);
    }

    #[test]
    fn rect_is_centered_and_fits_whole_rows() {
        assert_eq!(overlay_rect(199, 300, 16), None);
        assert_eq!(overlay_rect(600, 119, 16), None);
        assert_eq!(overlay_rect(600, 300, i32::MAX), None);
        let full = overlay_rect(900, 601, 16).unwrap();
        assert_eq!(
            full,
            PixelRect {
                x0: 150,
                x1: 750,
                y0: 203,
                y1: 398
            }
        );
        assert_eq!(visible_rows(full, 16), 10);
        let compact = overlay_rect(200, 120, 16).unwrap();
        assert_eq!(compact.x1 - compact.x0, 168);
        assert_eq!(visible_rows(compact, 16), 4);
        assert!(compact.y1 <= 120 - 8);
    }

    #[test]
    fn hit_close_only_on_the_close_button() {
        let metrics = renderer::CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let rect = overlay_rect(640, 240, 16).unwrap();
        let close = close_rect(rect, &metrics);
        // Dentro del botón: true.
        assert!(hit_close(
            rect,
            &metrics,
            (close.x0 + close.x1) / 2,
            (close.y0 + close.y1) / 2
        ));
        // Dentro de la tarjeta pero fuera del botón: false.
        assert!(!hit_close(
            rect,
            &metrics,
            rect.x0 + 10,
            (rect.y0 + rect.y1) / 2
        ));
        assert!(!hit_close(
            rect,
            &metrics,
            (rect.x0 + rect.x1) / 2,
            rect.y1 - 8
        ));
        // Fuera del rect: false.
        assert!(!hit_close(rect, &metrics, 0, 0));
        assert!(!hit_close(rect, &metrics, rect.x1 + 1, rect.y0));
        assert!(!hit_close(rect, &metrics, rect.x0 - 1, rect.y1 - 1));
        // Rects degenerados: sin pánicos, false.
        let tiny = PixelRect {
            x0: 0,
            y0: 0,
            x1: 2,
            y1: 2,
        };
        assert!(!hit_close(tiny, &metrics, 1, 1));
        let inverted = PixelRect {
            x0: 10,
            y0: 10,
            x1: 4,
            y1: 4,
        };
        assert!(!hit_close(inverted, &metrics, 5, 5));
    }

    #[test]
    fn renders_backdrop_card_and_mini_cards() {
        let (width, height) = (640, 240);
        let rect = overlay_rect(width, height, 16).unwrap();
        let base = 0x303030u32;
        let mut pixels = vec![base; (width * height) as usize];
        let mut fonts = FontSystem::new();
        let mut cache = SwashCache::new();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
        let mut painter = Painter {
            theme: &crate::theme::Theme::default(),
            pixels: &mut pixels,
            width,
            height,
            metrics: &renderer::CellMetrics {
                cell_width: 8.0,
                cell_height: 16.0,
            },
            font_system: &mut fonts,
            swash_cache: &mut cache,
            buffer: &mut buffer,
        };
        let rgb = |color: Color| u32::from_be_bytes([0, color.r(), color.g(), color.b()]);
        let index = |x: i32, y: i32| (y * width as i32 + x) as usize;
        let inv = 255 - BACKDROP_ALPHA as u32;
        let dimmed = |packed: u32| -> u32 {
            let r = ((packed >> 16) & 0xFF) * inv / 255;
            let g = ((packed >> 8) & 0xFF) * inv / 255;
            let b = (packed & 0xFF) * inv / 255;
            (r << 16) | (g << 8) | b
        };
        let mut overlay = BlocksOverlay::default();
        overlay.open();
        let empty = ShellSnapshot::default();
        let populated = ShellSnapshot {
            at_prompt: true,
            recent: [Some(0), Some(42), None]
                .into_iter()
                .map(|exit_code| CommandBlock {
                    exit_code,
                    cwd: Some("/fixture/osc\x1b\n\u{202e}".into()),
                    elapsed: Duration::from_secs(2),
                })
                .collect(),
            ..ShellSnapshot::default()
        };
        // Todos los estados pintan en buffers pequeños sin pánicos.
        for (enabled, snapshot) in [
            (false, Some(&populated)),
            (true, None),
            (true, Some(&empty)),
            (true, Some(&populated)),
        ] {
            painter.pixels.fill(base);
            render(&mut painter, rect, &overlay, enabled, snapshot);
            let pixel = |x: i32, y: i32| painter.pixels[index(x, y)];
            // Backdrop oscurecido ~45 % negro fuera de la tarjeta.
            assert_eq!(pixel(2, 2), dimmed(base));
            assert_eq!(pixel(rect.x0 - 1, rect.y0), dimmed(base));
            // Tarjeta redondeada: borde de foco en el borde izquierdo y
            // esquina recortada (el backdrop se ve a través).
            let mid_y = (rect.y0 + rect.y1) / 2;
            assert_eq!(pixel(rect.x0, mid_y), rgb(theme::FOCUS_BORDER));
            assert_eq!(pixel(rect.x0, rect.y0), dimmed(base));
            // Superficie interior en la cabecera (lejos de iconos y texto).
            assert_eq!(pixel(rect.x1 - 40, rect.y0 + 8), rgb(theme::SURFACE));
            // Separador bajo la cabecera.
            assert_eq!(pixel(rect.x0 + 100, rect.y0 + 17), rgb(theme::LINE));
            // Mini-tarjeta con borde `line`: borde derecho de la primera
            // fila de contenido (lejos del texto de las celdas).
            if enabled && snapshot.is_some_and(|snap| !snap.recent.is_empty()) {
                assert_eq!(pixel(rect.x1 - 9, rect.y0 + 26), rgb(theme::LINE));
            }
        }
    }
}
