use cosmic_text::{Buffer as TestBuffer, FontSystem as TestFontSystem, Metrics, SwashCache};

use crate::composer::geometry::{Layout, layout};
use crate::composer::{AgentConfig, Composer, Phase, render};
use crate::panes::PixelRect;
use crate::renderer;
use crate::theme::Theme;

pub(super) fn metrics() -> renderer::CellMetrics {
    renderer::CellMetrics {
        cell_width: 10.0,
        cell_height: 20.0,
    }
}

pub(super) fn preview_config() -> AgentConfig {
    AgentConfig {
        endpoint: String::from("http://127.0.0.1:9/chat/completions"),
        model: String::from("m"),
        error: None,
    }
}

/// Pending real de loopback (sin red: sólo se construye, nunca se
/// aprueba en las pruebas).
pub(super) fn loopback_pending(message: &str) -> flux_agent::Pending {
    flux_agent::Provider::new("http://127.0.0.1:9/chat/completions", "m", None)
        .expect("provider loopback")
        .prepare(message.to_string())
        .expect("prepare loopback")
}

/// Centro de un rectángulo (coordenadas enteras).
pub(super) fn center(rect: PixelRect) -> (i32, i32) {
    ((rect.x0 + rect.x1) / 2, (rect.y0 + rect.y1) / 2)
}

/// Geometría de prueba: la misma que usan `render` y `hit_test`.
pub(super) fn test_layout(composer: &Composer, rect: PixelRect) -> Layout {
    layout(rect, &metrics(), composer.phase(), composer.layout_flags())
}

/// Pinta una fase sobre un buffer pequeño y devuelve el framebuffer.
pub(super) fn render_pixels(composer: &Composer, rect: PixelRect) -> Vec<u32> {
    let (width, height) = (320u32, 200u32);
    let mut pixels = vec![0u32; (width * height) as usize];
    let mut fonts = TestFontSystem::new();
    let mut cache = SwashCache::new();
    let mut buffer = TestBuffer::new(&mut fonts, Metrics::new(10.0, 20.0));
    render(
        &mut pixels,
        width,
        height,
        rect,
        composer,
        &metrics(),
        &mut fonts,
        &mut cache,
        &mut buffer,
        &Theme::default(),
    );
    pixels
}

// Simula un envío aprobado sin abrir una conexión.
pub(super) fn simulate_streaming(composer: &mut Composer) -> u64 {
    composer.open(&preview_config());
    assert!(composer.arm(loopback_pending("hola")));
    composer.preview_fits = true;
    let (id, _) = composer.begin_approval().unwrap();
    composer.phase = Phase::Streaming;
    id
}
