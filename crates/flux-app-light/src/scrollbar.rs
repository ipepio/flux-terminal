//! Barra de desplazamiento vertical del viewport de cada panel (geometría
//! pura compartida por pintado, hit-test y arrastre).

use crate::panes::PixelRect;
use crate::renderer::{self, CellMetrics};
use crate::theme::Theme;

/// Ancho visible de la barra dentro del rectángulo del terminal.
pub const WIDTH_PX: i32 = 6;
/// Zona extra de hit-test a la izquierda de la barra.
pub const HIT_EXTRA_PX: i32 = 4;
/// Altura mínima del pulgar para que siga siendo agarrable.
pub const MIN_THUMB_PX: i32 = 24;

fn track_rect(content: PixelRect) -> Option<PixelRect> {
    if content.x1 - content.x0 < 16 || content.y1 - content.y0 < 8 {
        return None;
    }
    Some(PixelRect {
        x0: content.x1 - WIDTH_PX,
        x1: content.x1,
        y0: content.y0 + 2,
        y1: content.y1 - 2,
    })
}

/// Rectángulos `(track, thumb)` del panel, o `None` sin histórico. El pulgar
/// está arriba cuando `offset == history` (histórico más antiguo) y abajo
/// cuando `offset == 0` (final).
pub fn layout(
    content: PixelRect,
    offset: usize,
    history: usize,
    rows: usize,
) -> Option<(PixelRect, PixelRect)> {
    if history == 0 || rows == 0 {
        return None;
    }
    let track = track_rect(content)?;
    let track_h = track.y1 - track.y0;
    let total = (rows as f64 + history as f64).max(1.0);
    let thumb_h = ((track_h as f64 * rows as f64 / total).round() as i32)
        .max(MIN_THUMB_PX)
        .min(track_h);
    let travel = (track_h - thumb_h).max(0);
    let offset = offset.min(history);
    let from_top = (history - offset) as f64 / history as f64;
    let y0 = track.y0 + (travel as f64 * from_top).round() as i32;
    let thumb = PixelRect {
        x0: track.x0,
        x1: track.x1,
        y0: y0.clamp(track.y0, track.y1 - thumb_h),
        y1: y0.clamp(track.y0, track.y1 - thumb_h) + thumb_h,
    };
    Some((track, thumb))
}

/// ¿El puntero puede iniciar arrastre de la barra de este panel?
pub fn hit(content: PixelRect, offset: usize, history: usize, rows: usize, x: i32, y: i32) -> bool {
    let Some((track, _)) = layout(content, offset, history, rows) else {
        return false;
    };
    x >= track.x0 - HIT_EXTRA_PX && x < track.x1 + 2 && y >= track.y0 - 2 && y <= track.y1 + 2
}

/// Offset de scroll correspondiente a una `y` del puntero (centrado en el
/// pulgar si cabe).
pub fn offset_at(
    content: PixelRect,
    offset: usize,
    history: usize,
    rows: usize,
    y: i32,
) -> Option<usize> {
    let (track, thumb) = layout(content, offset, history, rows)?;
    let track_h = track.y1 - track.y0;
    let thumb_h = thumb.y1 - thumb.y0;
    let travel = (track_h - thumb_h).max(0);
    if travel == 0 {
        return Some(history);
    }
    let local = (y - track.y0 - thumb_h / 2).clamp(0, travel) as f64;
    let from_top = local / travel as f64;
    Some(
        (history as f64 * (1.0 - from_top))
            .round()
            .clamp(0.0, history as f64) as usize,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    content: PixelRect,
    metrics: &CellMetrics,
    offset: usize,
    history: usize,
    rows: usize,
    theme: &Theme,
    active: bool,
) {
    let _ = metrics;
    let Some((track, thumb)) = layout(content, offset, history, rows) else {
        return;
    };
    renderer::fill_rect(
        pixels,
        width,
        height,
        track.x0 + 1,
        track.y0,
        track.x1 - 1,
        track.y1,
        theme.line,
    );
    renderer::fill_rect(
        pixels,
        width,
        height,
        thumb.x0 + 1,
        thumb.y0,
        thumb.x1 - 1,
        thumb.y1,
        if active { theme.accent } else { theme.muted },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> PixelRect {
        PixelRect {
            x0: 0,
            y0: 0,
            x1: 400,
            y1: 200,
        }
    }

    #[test]
    fn layout_tracks_offset_and_minimum_thumb() {
        let c = content();
        let (track, top) = layout(c, 100, 100, 25).unwrap();
        let (_, bottom) = layout(c, 0, 100, 25).unwrap();
        assert_eq!(top.y0, track.y0);
        assert_eq!(bottom.y1, track.y1);
        assert!(top.y1 <= bottom.y0);
        assert!(top.y1 - top.y0 >= MIN_THUMB_PX);
        assert!(layout(c, 0, 0, 25).is_none());
        // Mucho histórico: el pulgar no desaparece.
        let (_, tiny) = layout(c, 50, 100_000, 25).unwrap();
        assert_eq!(tiny.y1 - tiny.y0, MIN_THUMB_PX);
    }

    #[test]
    fn offset_at_maps_top_and_bottom_and_clamps() {
        let c = content();
        let (track, _) = layout(c, 50, 80, 25).unwrap();
        assert_eq!(offset_at(c, 50, 80, 25, track.y0 - 100), Some(80));
        assert_eq!(offset_at(c, 50, 80, 25, track.y1 + 100), Some(0));
        let middle = offset_at(c, 50, 80, 25, (track.y0 + track.y1) / 2).unwrap();
        assert!((30..=50).contains(&middle), "middle offset {middle}");
        assert!(offset_at(c, 50, 0, 25, track.y0).is_none());
    }

    #[test]
    fn hit_is_only_near_visible_track_with_history() {
        let c = content();
        let (track, _) = layout(c, 10, 60, 25).unwrap();
        let y = (track.y0 + track.y1) / 2;
        assert!(hit(c, 10, 60, 25, track.x0 - 2, y));
        assert!(hit(c, 10, 60, 25, track.x1 - 1, y));
        assert!(!hit(c, 10, 60, 25, track.x0 - HIT_EXTRA_PX - 1, y));
        assert!(!hit(c, 10, 0, 25, track.x1 - 1, y));
    }
}
