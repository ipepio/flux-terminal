use cosmic_text::{Buffer, FontSystem, Metrics, SwashCache};

use super::support::*;
use crate::config::AppConfig;
use crate::painter::Painter;
use crate::panes::PixelRect;
use crate::settings::geometry::{
    MAX_ROWS, body_row_height, footer_height, header_height, layout, section_tab_rect, tabs_height,
};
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
    assert_eq!(tall.y1 - tall.y0, expected_card_height(16, MAX_ROWS));
    assert_eq!(tall.x1 - tall.x0, 620);
}

fn expected_card_height(row_h: i32, rows: usize) -> i32 {
    header_height(row_h)
        + tabs_height(row_h)
        + footer_height(row_h)
        + 4
        + rows as i32 * body_row_height(row_h)
}

#[test]
fn overlay_rect_900x600_proporcion_y_shortcuts_completo() {
    let rect = overlay_rect(900, 600, 16).unwrap();
    assert_eq!(rect.x1 - rect.x0, 620);
    let expected = expected_card_height(16, MAX_ROWS);
    assert_eq!(rect.y1 - rect.y0, expected);
    assert_eq!(expected, 404);
    let w = (rect.x1 - rect.x0) as f32;
    let h = (rect.y1 - rect.y0) as f32;
    let ratio = w / h;
    assert!((1.4..=1.55).contains(&ratio), "proporción {ratio}");
    assert!(rect.y0 >= 8);
    assert!(rect.y1 <= 600 - 8);
    // Las 14 filas de Shortcuts caben sin scroll.
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    state.set_section(Section::Shortcuts);
    state.row = 13;
    let m = metrics();
    let lay = layout(rect, &m, &state);
    assert_eq!(lay.visible_rows, MAX_ROWS);
    assert_eq!(lay.row_start, 0);
    assert_eq!(lay.header.y1 - lay.header.y0, header_height(16));
    assert_eq!(lay.tabs.y1 - lay.tabs.y0, tabs_height(16));
    assert_eq!(lay.footer.y1 - lay.footer.y0, footer_height(16));
    assert_eq!(
        lay.body.y1 - lay.body.y0,
        MAX_ROWS as i32 * body_row_height(16)
    );
    // El tope de pantalla recorta filas en lugar de desbordar.
    let small = overlay_rect(360, 220, 16).unwrap();
    assert!(small.y0 >= 8);
    assert!(small.y1 <= 220 - 8);
    assert!(small.y1 > small.y0);
    let lay_small = layout(small, &m, &state);
    assert!(lay_small.visible_rows >= 1 && lay_small.visible_rows < MAX_ROWS);
    assert_eq!(lay_small.row_start, 13 + 1 - lay_small.visible_rows);
}

#[test]
fn hit_test_alineado_con_bandas_altas_y_scroll() {
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    state.set_section(Section::Shortcuts);
    let m = metrics();
    let row_h = body_row_height(16);
    // Ventana tal que Shortcuts necesita scroll.
    let rect = overlay_rect(360, 220, 16).unwrap();
    state.row = 13;
    let lay = layout(rect, &m, &state);
    assert!(lay.visible_rows < state.fields().len());
    assert_eq!(lay.row_start, 13 + 1 - lay.visible_rows);
    // Cabecera: el título no es fila; el centro del cierre sí es Close.
    let header_x = lay.inner.x0 + 40;
    let header_y = (lay.header.y0 + lay.header.y1) / 2;
    assert_eq!(state.hit_test(rect, &m, header_x, header_y), None);
    assert_eq!(
        state.hit_test(
            rect,
            &m,
            (lay.close.x0 + lay.close.x1) / 2,
            (lay.close.y0 + lay.close.y1) / 2
        ),
        Some(SettingsHit::Close)
    );
    // Pestaña centrada en su banda alta.
    let tabs = lay.tabs;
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
    // Cada fila visible se mapea con body_row_h en el centro de su banda.
    for visible in 0..lay.visible_rows {
        let y = lay.body.y0 + visible as i32 * row_h + row_h / 2;
        assert_eq!(
            state.hit_test(rect, &m, lay.body.x0 + 20, y),
            Some(SettingsHit::Row(lay.row_start + visible))
        );
    }
    // Pie: fuera del cuerpo y botones exactos.
    let footer_y = (lay.footer.y0 + lay.footer.y1) / 2;
    assert_eq!(state.hit_test(rect, &m, lay.inner.x0 + 20, footer_y), None);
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
    // Justo bajo el cuerpo no es ninguna fila.
    let below = lay.body.y1 + 2;
    assert_eq!(state.hit_test(rect, &m, lay.body.x0 + 20, below), None);
}

#[test]
fn render_bandas_altas_en_buffer_pequeno_no_panica() {
    let rect = overlay_rect(360, 220, 16).unwrap();
    let mut state = SettingsState::new();
    state.open(&AppConfig::default());
    state.set_section(Section::Shortcuts);
    state.row = 13;
    let m = metrics();
    let mut pixels = vec![0u32; 360 * 220];
    let theme = Theme::default();
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
    let mut painter = Painter {
        theme: &theme,
        pixels: &mut pixels,
        width: 360,
        height: 220,
        metrics: &m,
        font_system: &mut fonts,
        swash_cache: &mut cache,
        buffer: &mut buffer,
    };
    render(&mut painter, rect, &state);
    render(
        &mut painter,
        PixelRect {
            x0: 0,
            y0: 0,
            x1: 1,
            y1: 1,
        },
        &state,
    );
}
