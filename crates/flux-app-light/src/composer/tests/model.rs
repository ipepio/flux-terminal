use super::support::*;
use crate::composer::model::{
    MAX_ATTACHMENT_BYTES, Outcome, REPLY_CAP, append_capped, preview_lines, sanitize_display,
};
use crate::composer::{AgentConfig, Composer, Phase};
use crate::panes::PixelRect;

#[test]
fn base_v1_y_url_completa_muestran_el_mismo_destino_antes_de_aprobar() {
    let mut config = preview_config();
    for suffix in [
        "/v1",
        "/v1/",
        "/v1/chat/completions",
        "/v1/chat/completions/",
    ] {
        config.endpoint = format!("http://127.0.0.1:9/api{suffix}");
        let pending = config.provider().unwrap().prepare("hola".into()).unwrap();
        assert_eq!(
            pending.endpoint(),
            "http://127.0.0.1:9/api/v1/chat/completions"
        );
        let mut composer = Composer::new();
        composer.open(&config);
        composer.arm(pending);
        assert_eq!(
            composer.preview.as_ref().unwrap().endpoint,
            "http://127.0.0.1:9/api/v1/chat/completions"
        );
        assert!(!composer.approve_enabled());
    }
    for endpoint in [
        "http://example.invalid/v1",
        "https://example.invalid/v1?x=1",
        "https://example.invalid/v1#x",
        "https://example.invalid/other",
    ] {
        config.endpoint = endpoint.into();
        assert!(config.provider().is_err());
    }
}

/// La aprobación depende del ajuste medido real del viewport (filas y
/// columnas) y de un pending real.
#[test]
fn approve_enabled_depende_del_viewport_medido() {
    let mut composer = Composer::new();
    composer.open(&preview_config());
    composer.arm(loopback_pending("hola"));

    // Tras armado: aún sin medir => deshabilitado.
    assert!(!composer.approve_enabled(), "arm sin update_viewport");

    // rect None => deshabilitado.
    composer.update_viewport(None, &metrics());
    assert!(!composer.approve_enabled(), "rect None");

    // Viewport suficiente (10 filas, 79 columnas; preview de 3 líneas).
    let ok = PixelRect {
        x0: 0,
        y0: 0,
        x1: 800,
        y1: 200,
    };
    composer.update_viewport(Some(ok), &metrics());
    assert!(composer.approve_enabled(), "preview que cabe");

    // invalidate_layout: deshabilitado hasta volver a medir.
    composer.invalidate_layout();
    assert!(!composer.approve_enabled(), "tras invalidate_layout");
    composer.update_viewport(Some(ok), &metrics());
    assert!(composer.approve_enabled());

    // Filas insuficientes: 9 líneas de preview en 6 filas útiles.
    let mut composer = Composer::new();
    composer.open(&preview_config());
    composer.arm(loopback_pending("a\nb\nc\nd\ne\nf\ng"));
    let short = PixelRect {
        x0: 0,
        y0: 0,
        x1: 800,
        y1: 160,
    };
    composer.update_viewport(Some(short), &metrics());
    assert!(!composer.approve_enabled(), "mensaje excede filas");

    // Columnas insuficientes: una línea más ancha que el rect.
    let mut composer = Composer::new();
    composer.open(&preview_config());
    composer.arm(loopback_pending(&"x".repeat(100)));
    composer.update_viewport(Some(ok), &metrics());
    assert!(!composer.approve_enabled(), "mensaje excede columnas");

    // El endpoint también puede exceder las columnas.
    let mut composer = Composer::new();
    composer.open(&preview_config());
    composer.arm(loopback_pending("hola"));
    let narrow_cols = PixelRect {
        x0: 0,
        y0: 0,
        x1: 400,
        y1: 200,
    };
    composer.update_viewport(Some(narrow_cols), &metrics());
    assert!(!composer.approve_enabled(), "endpoint excede columnas");

    // Sin columnas disponibles.
    let mut composer = Composer::new();
    composer.open(&preview_config());
    composer.arm(loopback_pending("hola"));
    let narrow = PixelRect {
        x0: 0,
        y0: 0,
        x1: 8,
        y1: 200,
    };
    composer.update_viewport(Some(narrow), &metrics());
    assert!(!composer.approve_enabled(), "sin columnas disponibles");
}

#[test]
fn seleccion_solo_se_adjunta_con_consentimiento_en_draft() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open_with_selection(&config, Some("texto seleccionado".into()));
    composer.draft_mut().insert_str("hola");
    assert!(composer.has_available_selection());
    assert!(!composer.attachment_enabled());
    assert_eq!(composer.effective_message(), "hola");
    assert!(composer.toggle_attachment());
    assert_eq!(
        composer.effective_message(),
        "hola\n\n[selection]\ntexto seleccionado"
    );
    assert!(composer.toggle_attachment());
    assert_eq!(composer.effective_message(), "hola");
    assert!(composer.toggle_attachment());
    assert!(composer.arm(loopback_pending(&composer.effective_message())));
    assert!(!composer.toggle_attachment());
    assert!(composer.attachment_enabled());
    let preview = composer.preview().unwrap();
    assert_eq!(preview.message, composer.effective_message());
    assert_eq!(
        &preview_lines(preview)[2..],
        ["hola", "", "[selection]", "texto seleccionado"]
    );
    assert!(
        composer.begin_approval().is_none(),
        "aún no se ha medido el preview"
    );
    let rect = PixelRect {
        x0: 0,
        y0: 0,
        x1: 800,
        y1: 160,
    };
    composer.update_viewport(Some(rect), &metrics());
    assert!(composer.approve_enabled());
    let (_, pending) = composer.begin_approval().unwrap();
    assert_eq!(pending.message(), composer.effective_message());
    assert!(
        composer.begin_approval().is_none(),
        "no se puede aprobar dos veces"
    );
    composer.open_with_selection(&config, Some("otra selección".into()));
    assert!(!composer.attachment_enabled());
    composer.open(&config);
    assert!(!composer.toggle_attachment());
}

#[test]
fn seleccion_saneada_acotada_y_no_aprobable_si_no_cabe() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open_with_selection(&config, Some("hola\u{001b}\u{202e}\t".into()));
    assert!(composer.toggle_attachment());
    assert_eq!(
        composer.effective_message(),
        "\n\n[selection]\nhola\\u{1b}\\u{202e}\\x09"
    );
    composer.open_with_selection(
        &config,
        Some(format!("a{}", "é".repeat(MAX_ATTACHMENT_BYTES))),
    );
    assert!(composer.toggle_attachment());
    assert_eq!(
        composer.available_selection.as_ref().unwrap().len(),
        MAX_ATTACHMENT_BYTES - 1
    );
    assert!(composer.arm(loopback_pending(&composer.effective_message())));
    let wide = PixelRect {
        x0: 0,
        y0: 0,
        x1: 8000,
        y1: 200,
    };
    composer.update_viewport(Some(wide), &metrics());
    assert!(
        !composer.approve_enabled(),
        "draw_text truncaría el adjunto"
    );
}

#[test]
fn eventos_tardios_no_afectan_sesion_nueva() {
    let mut composer = Composer::new();
    let viejo = simulate_streaming(&mut composer);
    assert_eq!(viejo, 1, "los ids empiezan en 1");
    let nuevo = simulate_streaming(&mut composer);
    assert!(nuevo > viejo, "ids monótonicos");
    let job = composer.active_job.unwrap();
    assert!(!composer.drain_text(viejo), "id viejo ignorado");
    assert!(!composer.finish(viejo), "id viejo ignorado");
    assert_eq!(composer.reply_text(), "");
    assert!(composer.outcome().is_none());
    assert_eq!(composer.phase, Phase::Streaming);
    composer.close();
    assert!(composer.active_job.is_none());
    assert_eq!(
        composer.queue.state(job),
        Some(flux_agent::queue::JobState::Cancelled)
    );

    simulate_streaming(&mut composer);
    assert!(composer.escape());
    assert_eq!(composer.phase, Phase::Finished);
    assert!(composer.running.is_none());
    assert!(composer.active_job.is_none());
}

/// La respuesta nunca rebasa `REPLY_CAP`: los chunks se recortan en
/// frontera UTF-8 y la respuesta sigue disponible en `Finished`.
#[test]
fn respuesta_acotada_y_visible_en_finished() {
    // Tope exacto: cabe entero; después no queda espacio.
    let mut reply = String::new();
    assert!(append_capped(&mut reply, &"a".repeat(REPLY_CAP)));
    assert_eq!(reply.len(), REPLY_CAP);
    assert!(!append_capped(&mut reply, "b"));

    // Un char de 2 bytes que rebasaría el tope se descarta entero.
    let mut reply = "x".repeat(REPLY_CAP - 1);
    assert!(!append_capped(&mut reply, "é"));
    assert_eq!(reply.len(), REPLY_CAP - 1);

    // Recorte parcial en frontera UTF-8 válida (3 bytes de espacio,
    // chars de 2 bytes): se recorta entero, no a mitad de char.
    let mut reply = "x".repeat(REPLY_CAP - 3);
    assert!(append_capped(&mut reply, "éé"));
    assert_eq!(reply.len(), REPLY_CAP - 1);
    assert!(reply.ends_with('é'));
    assert!(
        !append_capped(&mut reply, "éé"),
        "queda 1 byte: sin frontera"
    );

    // La respuesta queda acotada y visible en `Phase::Finished`.
    let mut composer = Composer::new();
    let id = simulate_streaming(&mut composer);
    composer.reply = "x".repeat(REPLY_CAP);
    assert_eq!(composer.reply_text().len(), REPLY_CAP);
    assert!(composer.escape());
    assert_eq!(composer.phase, Phase::Finished);
    assert_eq!(composer.reply_text().len(), REPLY_CAP);
    assert!(
        composer
            .outcome()
            .is_some_and(|o| matches!(o, Outcome::Cancelled))
    );
    assert!(!composer.drain_text(id), "cancelado: el id ya no es activo");
}

#[test]
fn escape_y_foco_invalidan() {
    let mut composer = Composer::new();
    composer.open(&AgentConfig::from_env());
    assert_eq!(composer.phase, Phase::Draft);
    assert!(composer.escape());
    assert_eq!(composer.phase, Phase::Closed);
    // Preview → Draft al perder foco (aprobación invalidada).
    composer.open(&AgentConfig::from_env());
    composer.arm(loopback_pending("hola"));
    composer.preview_fits = true;
    assert!(composer.approve_enabled());
    assert!(composer.focus_loss());
    assert_eq!(composer.phase, Phase::Draft);
    assert!(composer.preview.is_none());
    // Streaming → Finished cancelado.
    composer.open(&AgentConfig::from_env());
    composer.phase = Phase::Streaming;
    assert!(composer.escape());
    assert_eq!(composer.phase, Phase::Finished);
    assert!(
        composer
            .outcome()
            .is_some_and(|o| matches!(o, Outcome::Cancelled))
    );
    assert!(composer.escape());
    assert_eq!(composer.phase, Phase::Closed);
}

#[test]
fn resultado_definitivo_solo_una_vez() {
    let mut composer = Composer::new();
    let id = simulate_streaming(&mut composer);
    assert!(!composer.finish(id), "sin Running no hay resultado");
    assert!(!composer.drain_text(id), "sin Running no drena");
    // Fuera de Streaming el id no importa.
    composer.phase = Phase::Draft;
    assert!(!composer.finish(1));
    assert!(!composer.drain_text(1));
}

#[test]
fn sanitize_escapa_controles_y_bidi() {
    let out = sanitize_display("a\u{001b}b\u{202e}c\td\n");
    assert!(out.contains("\\u{1b}"));
    assert!(out.contains("\\u{202e}"));
    assert!(out.contains('\t') && out.contains('\n'));
    assert!(!out.contains('\u{001b}'));
}

#[test]
fn reply_for_copy_solo_en_finished_saneado_y_acotado() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open(&config);
    assert!(composer.reply_for_copy().is_none(), "Draft");
    assert!(composer.arm(loopback_pending("hola")));
    assert!(composer.reply_for_copy().is_none(), "Preview");
    composer.preview_fits = true;
    let (_id, _pending) = composer.begin_approval().unwrap();
    composer.phase = Phase::Streaming;
    composer.reply = "parcial".into();
    assert!(composer.reply_for_copy().is_none(), "Streaming");

    composer.phase = Phase::Finished;
    composer.outcome = Some(Outcome::Done);
    // Saneado: los controles se escapan, nunca se copian crudos.
    composer.reply = "a\u{001b}b".into();
    assert_eq!(composer.reply_for_copy().as_deref(), Some("a\\u{1b}b"));
    // Sin respuesta: None.
    composer.reply.clear();
    assert!(composer.reply_for_copy().is_none());
    // Acotado a REPLY_CAP en frontera UTF-8.
    composer.reply = "x".repeat(REPLY_CAP);
    let copy = composer.reply_for_copy().expect("con respuesta");
    assert_eq!(copy.len(), REPLY_CAP);
    composer.reply = format!("{}é", "x".repeat(REPLY_CAP - 1));
    let copy = composer.reply_for_copy().expect("con respuesta");
    assert!(copy.len() <= REPLY_CAP);
    // Fuera de Finished: None de nuevo.
    composer.phase = Phase::Draft;
    assert!(composer.reply_for_copy().is_none());
}

#[test]
fn reset_draft_vuelve_a_draft_solo_desde_finished() {
    let mut composer = Composer::new();
    let config = preview_config();
    composer.open(&config);
    assert!(!composer.reset_draft(), "Draft no resetea");
    composer.draft_mut().insert_str("borrador viejo");
    composer.reply = "vieja".into();
    composer.outcome = Some(Outcome::Done);
    composer.phase = Phase::Finished;
    assert!(composer.reset_draft());
    assert_eq!(composer.phase, Phase::Draft);
    assert_eq!(composer.draft().text(), "");
    assert_eq!(composer.reply_text(), "");
    assert!(composer.outcome().is_none());
    assert!(composer.config().is_some(), "config conservada");
    // Desde otras fases: false.
    composer.phase = Phase::Streaming;
    assert!(!composer.reset_draft());
    composer.phase = Phase::Preview;
    assert!(!composer.reset_draft());
}

#[test]
fn escape_en_preview_conserva_borrador_y_focus_loss_fuera_de_modal() {
    let mut composer = Composer::new();
    composer.open(&preview_config());
    assert!(!composer.focus_loss());
    assert!(composer.draft_mut().insert_str("borrador"));
    assert!(composer.arm(loopback_pending("hola")));
    assert_eq!(composer.phase(), Phase::Preview);
    assert!(composer.escape());
    assert_eq!(composer.phase(), Phase::Draft);
    assert!(composer.preview().is_none());
    assert!(composer.pending.is_none());
    assert_eq!(composer.draft().text(), "borrador");
    assert!(!composer.focus_loss());
    assert!(composer.escape());
    assert_eq!(composer.phase(), Phase::Closed);
    assert!(!composer.escape());
}

#[test]
fn update_viewport_cuenta_ancho_doble_y_columnas_exactas() {
    let metrics = metrics();
    // 44 columnas útiles (endpoint ocupa 9 + 35) y 8 filas.
    let rect = PixelRect {
        x0: 0,
        y0: 0,
        x1: 448,
        y1: 160,
    };
    let mut ascii = Composer::new();
    ascii.open(&preview_config());
    assert!(ascii.arm(loopback_pending(&"x".repeat(44))));
    ascii.update_viewport(Some(rect), &metrics);
    assert!(ascii.approve_enabled());

    let mut cjk = Composer::new();
    cjk.open(&preview_config());
    assert!(cjk.arm(loopback_pending(&"界".repeat(22))));
    cjk.update_viewport(Some(rect), &metrics);
    assert!(cjk.approve_enabled());

    let mut too_wide = Composer::new();
    too_wide.open(&preview_config());
    assert!(too_wide.arm(loopback_pending(&"界".repeat(23))));
    too_wide.update_viewport(Some(rect), &metrics);
    assert!(!too_wide.approve_enabled());

    let mut too_many_cols = Composer::new();
    too_many_cols.open(&preview_config());
    assert!(too_many_cols.arm(loopback_pending(&"x".repeat(45))));
    too_many_cols.update_viewport(Some(rect), &metrics);
    assert!(!too_many_cols.approve_enabled());
}
