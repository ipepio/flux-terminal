use super::support::*;
use crate::composer::geometry::layout;
use crate::composer::model::{Outcome, preview_lines};
use crate::composer::{Composer, ComposerHit, Phase, composer_rect_in};
use crate::panes::PixelRect;

#[test]
fn rect_bandas_por_fase() {
    assert!(Composer::composer_rect(800, 600, Phase::Closed, 16).is_none());
    let rect = Composer::composer_rect(800, 600, Phase::Draft, 16).expect("banda");
    assert_eq!(rect.y1 - rect.y0, 6 * 16);
    let rect = Composer::composer_rect(800, 600, Phase::Preview, 16).expect("banda");
    assert_eq!(rect.y1 - rect.y0, 8 * 16);
    // Finished conserva la respuesta visible: misma banda que Streaming.
    let rect = Composer::composer_rect(800, 600, Phase::Finished, 16).expect("banda");
    assert_eq!(rect.y1 - rect.y0, 8 * 16);
    let rect = Composer::composer_rect(800, 60, Phase::Preview, 16).expect("banda recortada");
    assert_eq!(rect.y1 - rect.y0, 60);
}

#[test]
fn hit_test_draft_adjunto_y_envio() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open_with_selection(&config, Some("selección".into()));
    let rect = Composer::composer_rect(800, 600, Phase::Draft, 20).expect("banda");
    let metrics = metrics();
    let lay = test_layout(&composer, rect);

    // Botón de envío (acento, ArrowUp) a la derecha de la cabecera.
    let send = lay.send.expect("botón de envío");
    assert_eq!(
        composer.hit_test(rect, &metrics, center(send).0, center(send).1),
        Some(ComposerHit::ArmPreview)
    );
    // Indicador de adjunto clicable (selección disponible, apagado).
    let (attach, label) = lay.attach.expect("indicador de adjunto");
    assert_eq!(label, "+sel");
    assert_eq!(
        composer.hit_test(rect, &metrics, center(attach).0, center(attach).1),
        Some(ComposerHit::ToggleAttach)
    );
    // El adjunto encendido muestra `sel ON` y sigue clicable.
    assert!(composer.toggle_attachment());
    let lay = test_layout(&composer, rect);
    let (attach, label) = lay.attach.expect("adjunto encendido");
    assert_eq!(label, "sel ON");
    assert_eq!(
        composer.hit_test(rect, &metrics, center(attach).0, center(attach).1),
        Some(ComposerHit::ToggleAttach)
    );

    // Cuerpo y zonas sin control: None dentro de la banda.
    assert!(
        composer
            .hit_test(rect, &metrics, rect.x0 + 10, rect.y0 + 40)
            .is_none()
    );
    // Fuera del rect: None.
    assert!(
        composer
            .hit_test(rect, &metrics, rect.x1 + 1, rect.y0)
            .is_none()
    );
    assert!(
        composer
            .hit_test(rect, &metrics, rect.x0, rect.y1)
            .is_none()
    );
    assert!(
        composer
            .hit_test(rect, &metrics, rect.x0 - 1, rect.y1 - 1)
            .is_none()
    );

    // Sin selección disponible no hay indicador clicable.
    let mut plain = Composer::new();
    plain.open(&config);
    let lay = test_layout(&plain, rect);
    assert!(lay.attach.is_none());
    assert!(
        plain
            .hit_test(rect, &metrics, center(attach).0, center(attach).1)
            .is_none()
    );
}

#[test]
fn hit_test_preview_aprobacion_segun_medicion() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open(&config);
    assert!(composer.arm(loopback_pending("hola")));
    let rect = Composer::composer_rect(800, 600, Phase::Preview, 20).expect("banda");
    let metrics = metrics();
    let lay = test_layout(&composer, rect);

    // `Approve` sin medir: deshabilitado (mismo guard que Ctrl+Enter).
    assert!(!composer.approve_enabled());
    let approve = lay
        .buttons
        .iter()
        .find(|button| button.hit == ComposerHit::Approve)
        .expect("approve");
    assert!(!approve.enabled);
    let (ax, ay) = center(approve.rect);
    assert_eq!(composer.hit_test(rect, &metrics, ax, ay), None);

    // `Back` siempre activo en Preview (igual que Esc).
    let back = lay
        .buttons
        .iter()
        .find(|button| button.hit == ComposerHit::BackOrCancel)
        .expect("back");
    assert_eq!(
        composer.hit_test(rect, &metrics, center(back.rect).0, center(back.rect).1),
        Some(ComposerHit::BackOrCancel)
    );

    // Con la medición que cabe: Approve activo.
    composer.update_viewport(
        Some(PixelRect {
            x0: 0,
            y0: 0,
            x1: 800,
            y1: 200,
        }),
        &metrics,
    );
    assert!(composer.approve_enabled());
    assert_eq!(
        composer.hit_test(rect, &metrics, ax, ay),
        Some(ComposerHit::Approve)
    );

    // Resize/foco: la invalidación vuelve a deshabilitar el botón.
    composer.invalidate_layout();
    assert_eq!(composer.hit_test(rect, &metrics, ax, ay), None);
    composer.update_viewport(
        Some(PixelRect {
            x0: 0,
            y0: 0,
            x1: 800,
            y1: 200,
        }),
        &metrics,
    );
    // Preview no cabe: Approve deshabilitado también por columnas.
    let mut narrow = Composer::new();
    narrow.open(&config);
    assert!(narrow.arm(loopback_pending(&"x".repeat(100))));
    let narrow_rect = Composer::composer_rect(800, 600, Phase::Preview, 20).expect("banda");
    narrow.update_viewport(
        Some(PixelRect {
            x0: 0,
            y0: 0,
            x1: 400,
            y1: 200,
        }),
        &metrics,
    );
    let lay = test_layout(&narrow, narrow_rect);
    let approve = lay
        .buttons
        .iter()
        .find(|button| button.hit == ComposerHit::Approve)
        .expect("approve");
    assert!(!approve.enabled);
    let (nx, ny) = center(approve.rect);
    assert_eq!(narrow.hit_test(narrow_rect, &metrics, nx, ny), None);
}

#[test]
fn hit_test_streaming_y_finished() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open(&config);
    assert!(composer.arm(loopback_pending("hola")));
    composer.preview_fits = true;
    let (_id, _pending) = composer.begin_approval().unwrap();
    composer.phase = Phase::Streaming;
    let rect = Composer::composer_rect(800, 600, Phase::Streaming, 20).expect("banda");
    let metrics = metrics();
    let lay = test_layout(&composer, rect);
    // Cancel activo (igual que Esc); sin otros botones.
    let cancel = lay
        .buttons
        .iter()
        .find(|button| button.hit == ComposerHit::BackOrCancel)
        .expect("cancel");
    assert_eq!(cancel.label, "Cancel");
    assert_eq!(
        composer.hit_test(rect, &metrics, center(cancel.rect).0, center(cancel.rect).1),
        Some(ComposerHit::BackOrCancel)
    );

    // Finished con respuesta: Copy/New/Close clicables.
    composer.phase = Phase::Finished;
    composer.outcome = Some(Outcome::Done);
    composer.reply = "respuesta literal".into();
    let lay = test_layout(&composer, rect);
    for hit in [
        ComposerHit::CopyReply,
        ComposerHit::ResetDraft,
        ComposerHit::Close,
    ] {
        let button = lay.buttons.iter().find(|b| b.hit == hit).expect("botón");
        assert_eq!(
            composer.hit_test(rect, &metrics, center(button.rect).0, center(button.rect).1),
            Some(hit)
        );
    }
    // Fuera del rect: None.
    assert!(
        composer
            .hit_test(rect, &metrics, rect.x1 + 1, rect.y1 - 1)
            .is_none()
    );

    // Finished sin respuesta: no existe botón Copy.
    composer.reply.clear();
    let lay = test_layout(&composer, rect);
    assert!(
        lay.buttons
            .iter()
            .all(|button| button.hit != ComposerHit::CopyReply)
    );
    assert_eq!(lay.buttons.len(), 2); // New + Close.
}

/// El cuerpo de Preview muestra siempre completo el preview medido:
/// `update_viewport` descuenta 2 filas y la fila de botones ocupa la
/// última, así que el cuerpo conserva `total - 2` filas.
#[test]
fn preview_medido_cabe_siempre_en_el_cuerpo() {
    let metrics = metrics();
    let rect = Composer::composer_rect(800, 600, Phase::Preview, 20).expect("banda");
    let total_rows = ((rect.y1 - rect.y0) / metrics.cell_height as i32) as usize;
    let mut composer = Composer::new();
    composer.open(&preview_config());
    // Mensaje de 4 líneas: preview_lines = 6 = avail_rows medido.
    assert!(composer.arm(loopback_pending("a\nb\nc\nd")));
    composer.update_viewport(Some(rect), &metrics);
    assert!(composer.approve_enabled());
    let lay = layout(rect, &metrics, composer.phase(), composer.layout_flags());
    assert!(lay.body_rows >= preview_lines(composer.preview().unwrap()).len());
    assert_eq!(lay.body_rows, total_rows - 2);
    // La fila de botones es la última (no hay pie en Preview).
    let buttons = lay.buttons.first().expect("fila de botones");
    assert_eq!(buttons.rect.y1, rect.y1);
    assert!(lay.footer.is_none());
}

#[test]
fn rect_banda_exige_tres_filas_y_ancho_positivo() {
    let ws = |h| PixelRect {
        x0: 0,
        y0: 0,
        x1: 100,
        y1: h,
    };
    assert_eq!(
        composer_rect_in(ws(60), Phase::Draft, 20),
        Some(PixelRect {
            x0: 0,
            y0: 0,
            x1: 100,
            y1: 60
        })
    );
    assert!(composer_rect_in(ws(59), Phase::Draft, 20).is_none());
    assert!(composer_rect_in(ws(60), Phase::Preview, 20).is_some());
    assert!(composer_rect_in(ws(59), Phase::Preview, 20).is_none());
    assert!(composer_rect_in(ws(60), Phase::Closed, 20).is_none());
    assert!(composer_rect_in(ws(60), Phase::Draft, 0).is_none());
    let zero_width = PixelRect {
        x0: 50,
        y0: 0,
        x1: 50,
        y1: 60,
    };
    assert!(composer_rect_in(zero_width, Phase::Draft, 20).is_none());
}
