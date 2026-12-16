use super::support::*;
use crate::composer::model::Outcome;
use crate::composer::{Composer, Phase};
use crate::painter::pack;
use crate::panes::PixelRect;
use crate::theme::Theme;

#[test]
fn render_cuatro_fases_en_buffer_pequeno_sin_panicos() {
    let config = preview_config();
    let theme = Theme::default();
    let card_bg = pack(theme.header_focused_bg);

    // Draft con selección y adjunto encendido.
    let mut draft = Composer::new();
    draft.open_with_selection(&config, Some("texto seleccionado".into()));
    draft.draft_mut().insert_str("hola");
    draft.draft_mut().insert_newline();
    draft.draft_mut().insert_str("mundo");
    assert!(draft.toggle_attachment());
    let rect = Composer::composer_rect(320, 200, Phase::Draft, 20).expect("banda");
    let pixels = render_pixels(&draft, rect);
    assert!(pixels.contains(&card_bg), "fondo de tarjeta pintado");
    // Borde de foco en Draft (no acento).
    let mid_y = (rect.y0 + rect.y1) / 2;
    assert_eq!(
        pixels[(mid_y * 320 + rect.x0) as usize],
        pack(theme.focus_border)
    );

    // Draft con error de config y sin selección.
    let mut broken = Composer::new();
    broken.open(&config);
    *broken.config_error_mut() = Some("error de config".into());
    let pixels = render_pixels(
        &broken,
        Composer::composer_rect(320, 200, Phase::Draft, 20).expect("banda"),
    );
    assert!(pixels.contains(&card_bg));

    // Preview medido y sin medir.
    let mut preview = Composer::new();
    preview.open(&config);
    assert!(preview.arm(loopback_pending("hola\nmundo")));
    let rect = Composer::composer_rect(320, 200, Phase::Preview, 20).expect("banda");
    let pixels = render_pixels(&preview, rect);
    assert!(pixels.contains(&card_bg));
    // Borde acento en Preview (aprobación en curso).
    assert_eq!(pixels[(mid_y * 320 + rect.x0) as usize], pack(theme.accent));
    preview.update_viewport(Some(rect), &metrics());
    let _pixels = render_pixels(&preview, rect);

    // Streaming con respuesta incremental y Finished Done/Error.
    preview.phase = Phase::Streaming;
    preview.reply = "stream parcial".into();
    let pixels = render_pixels(&preview, rect);
    assert!(pixels.contains(&card_bg));
    assert_eq!(pixels[(mid_y * 320 + rect.x0) as usize], pack(theme.accent));
    preview.phase = Phase::Finished;
    preview.outcome = Some(Outcome::Done);
    assert!(render_pixels(&preview, rect).contains(&card_bg));
    preview.outcome = Some(Outcome::Failed("fallo".into()));
    preview.reply.clear();
    assert!(render_pixels(&preview, rect).contains(&card_bg));

    // Rects degenerados: sin pánicos.
    let tiny = PixelRect {
        x0: 0,
        y0: 0,
        x1: 8,
        y1: 9,
    };
    let _pixels = render_pixels(&preview, tiny);
    let empty = PixelRect {
        x0: 5,
        y0: 5,
        x1: 5,
        y1: 5,
    };
    let _pixels = render_pixels(&preview, empty);
    let inverted = PixelRect {
        x0: 10,
        y0: 10,
        x1: 4,
        y1: 4,
    };
    let _pixels = render_pixels(&preview, inverted);
}
