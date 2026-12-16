use cosmic_text::{Buffer, FontSystem, Metrics, SwashCache};

use super::support::*;
use crate::config::AppConfig;
use crate::painter::Painter;
use crate::panes::PixelRect;
use crate::settings::geometry::{MAX_ROWS, layout, section_tab_rect};
use crate::settings::model::Section;
use crate::settings::{SettingsHit, SettingsState, overlay_rect, render};
use crate::theme::Theme;

#[test]
fn hit_test_and_render_small_buffers() {
    let rect = overlay_rect(900, 600, 16).unwrap();
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    let m = metrics();
    assert_eq!(state.hit_test(rect, &m, rect.x0 - 1, rect.y0), None);
    // Botón Save y Cancel en el pie.
    let lay = layout(rect, &m, &state);
    assert_eq!(
        state.hit_test(
            rect,
            &m,
            (lay.save.x0 + lay.save.x1) / 2,
            (lay.save.y0 + lay.save.y1) / 2
        ),
        Some(SettingsHit::Save)
    );
    assert_eq!(
        state.hit_test(
            rect,
            &m,
            (lay.cancel.x0 + lay.cancel.x1) / 2,
            (lay.cancel.y0 + lay.cancel.y1) / 2
        ),
        Some(SettingsHit::Cancel)
    );
    // Primera fila del cuerpo.
    assert_eq!(
        state.hit_test(rect, &m, lay.body.x0 + 20, lay.body.y0 + 8),
        Some(SettingsHit::Row(0))
    );
    // Click en fila activa un control y clic en pestaña cambia sección.
    assert!(state.click_row(0));
    let tabs = layout(rect, &m, &state).tabs;
    let second = section_tab_rect(tabs, 1, Section::ALL.len());
    assert_eq!(
        state.hit_test(
            rect,
            &m,
            (second.x0 + second.x1) / 2,
            (second.y0 + second.y1) / 2
        ),
        Some(SettingsHit::Section(Section::Terminal))
    );
    assert!(state.set_section(Section::Terminal));
    // Render sobre un buffer pequeño no debe fallar.
    let mut pixels = vec![0u32; 320 * 240];
    let theme = Theme::default();
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
    let mut painter = Painter {
        theme: &theme,
        pixels: &mut pixels,
        width: 320,
        height: 240,
        metrics: &m,
        font_system: &mut fonts,
        swash_cache: &mut cache,
        buffer: &mut buffer,
    };
    let small = PixelRect {
        x0: 0,
        y0: 0,
        x1: 320,
        y1: 240,
    };
    render(&mut painter, small, &state);
    let tiny = PixelRect {
        x0: 0,
        y0: 0,
        x1: 2,
        y1: 2,
    };
    render(&mut painter, tiny, &state);
}

#[test]
fn overlay_rect_limites_minimos_y_tope() {
    assert!(overlay_rect(359, 300, 16).is_none());
    assert!(overlay_rect(800, 219, 16).is_none());
    let min = overlay_rect(360, 220, 16).expect("mínimo exacto");
    assert_eq!((min.x0, min.x1), (0, 360));
    assert!(min.y0 >= 8);
    assert!(min.y1 <= 220 - 8);
    assert!(min.y1 > min.y0);
    let tall = overlay_rect(1000, 2000, 16).expect("alto");
    assert_eq!(tall.y1 - tall.y0, (MAX_ROWS as i32 + 4) * 16 + 4);
}
