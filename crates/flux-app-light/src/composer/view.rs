//! Vista del compositor: tarjeta redondeada estilo `.inputbox.agent`
//! (`Draft`) y `.agent-card` (otras fases), con fondo `header_focused_bg`,
//! borde `focus_border` (acento en `Preview`/`Streaming`), cabecera, cuerpo
//! literal bajo clip, botones clicables y pie. Se pinta con las primitivas
//! compartidas de [`Painter`] y la misma geometría que
//! [`Composer::hit_test`](super::Composer::hit_test).

use cosmic_text::{Buffer, Color, FontSystem, SwashCache};

use crate::icons::{self, IconKind};
use crate::painter::{Painter, draw_text, pack, text_width};
use crate::panes::PixelRect;
use crate::{renderer, theme::Theme};

use super::geometry::{
    BTN_GAP, BTN_PAD_X, BTN_RADIUS, CARD_PAD, CARD_RADIUS, Layout, LayoutFlags, header_icon_size,
    layout,
};
use super::model::{Composer, Outcome, Phase, preview_lines, sanitize_display};

/// Render de la banda inferior: tarjeta redondeada con botones clicables; el
/// texto literal va bajo clip, como el drawer. Construye el [`Painter`]
/// compartido y delega en [`paint`].
#[allow(clippy::too_many_arguments)]
pub fn render(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    rect: PixelRect,
    composer: &Composer,
    metrics: &renderer::CellMetrics,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    let mut painter = Painter {
        theme,
        pixels,
        width,
        height,
        metrics,
        font_system,
        swash_cache,
        buffer,
    };
    paint(&mut painter, rect, composer);
}

/// Clips y alto de fila de la banda: los rellenos e iconos se recortan a la
/// ventana y el texto al rect interior.
#[derive(Clone, Copy)]
struct Canvas {
    clip: (i32, i32, i32, i32),
    text_clip: (i32, i32, i32, i32),
    row_h: i32,
}

/// Pinta una fila de texto literal con el clip interior de la banda (misma
/// primitiva [`draw_text`] del [`Painter`], con el recorte propio del
/// compositor).
fn row_text(painter: &mut Painter<'_>, canvas: &Canvas, x: i32, y: i32, value: &str, color: Color) {
    draw_text(
        painter.pixels,
        painter.width,
        painter.height,
        x,
        y,
        canvas.row_h,
        value,
        color,
        canvas.text_clip,
        painter.font_system,
        painter.swash_cache,
        painter.buffer,
    );
}

/// Pinta la banda completa con la geometría compartida: tarjeta, cabecera,
/// cuerpo, botones y pie, en ese orden.
fn paint(painter: &mut Painter<'_>, rect: PixelRect, composer: &Composer) {
    if rect.x1 <= rect.x0 || rect.y1 <= rect.y0 {
        return;
    }
    let canvas = Canvas {
        clip: (0, 0, painter.width as i32, painter.height as i32),
        text_clip: (rect.x0 + 2, rect.y0 + 2, rect.x1 - 2, rect.y1 - 2),
        row_h: (painter.metrics.cell_height.max(1.0)) as i32,
    };
    let flags = composer.layout_flags();
    let layout = layout(rect, painter.metrics, composer.phase(), flags);
    paint_card(painter, rect, composer.phase(), &canvas);
    if let Some(header) = layout.header {
        paint_header(painter, rect, header, &layout, composer, flags, &canvas);
    }
    if let Some(body) = layout.body {
        paint_body(painter, body, &layout, composer, &canvas);
    }
    paint_buttons(painter, &layout, &canvas);
    if let Some(footer) = layout.footer {
        paint_footer(painter, footer, composer, &canvas);
    }
}

/// Tarjeta redondeada: fondo de cabecera enfocada; borde de foco con acento
/// mientras hay aprobación en curso (Preview/Streaming).
fn paint_card(painter: &mut Painter<'_>, rect: PixelRect, phase: Phase, canvas: &Canvas) {
    let theme = painter.theme;
    let border = match phase {
        Phase::Preview | Phase::Streaming => theme.accent,
        _ => theme.focus_border,
    };
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        CARD_RADIUS,
        pack(theme.header_focused_bg),
        Some(canvas.clip),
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
        pack(border),
        Some(canvas.clip),
    );
}

/// Inicio del texto de cabecera: tras el icono sparkle.
fn header_text_start(header: PixelRect, row_h: i32) -> i32 {
    header.x0 + CARD_PAD + header_icon_size(row_h) + 4
}

/// Cabecera: icono sparkle y contenido según la fase.
fn paint_header(
    painter: &mut Painter<'_>,
    rect: PixelRect,
    header: PixelRect,
    layout: &Layout,
    composer: &Composer,
    flags: LayoutFlags,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    let icon = header_icon_size(canvas.row_h);
    let icon_y = header.y0 + (canvas.row_h - icon).max(0) / 2;
    let x = header.x0 + CARD_PAD;
    icons::draw_icon(
        painter.pixels,
        painter.width,
        painter.height,
        IconKind::Sparkle,
        x,
        icon_y,
        icon,
        pack(theme.accent),
        Some(canvas.clip),
    );
    match composer.phase() {
        Phase::Draft => paint_draft_header(painter, rect, header, layout, flags, canvas),
        Phase::Preview | Phase::Streaming | Phase::Finished => {
            paint_phase_header(painter, header, composer, canvas);
        }
        Phase::Closed => {}
    }
}

/// Cabecera de `Draft`: etiqueta `agent >`, insignia `AGENT`, adjunto
/// clicable y botón de envío.
fn paint_draft_header(
    painter: &mut Painter<'_>,
    rect: PixelRect,
    header: PixelRect,
    layout: &Layout,
    flags: LayoutFlags,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    let cell_w = painter.metrics.cell_width.max(1.0);
    let mut x = header_text_start(header, canvas.row_h);
    row_text(painter, canvas, x, header.y0, "agent >", theme.accent);
    x += text_width("agent >", cell_w) + 6;
    let badge_width = text_width("AGENT", cell_w) + 10;
    if canvas.row_h >= 6 && x + badge_width <= rect.x1 - CARD_PAD {
        icons::stroke_rounded_rect(
            painter.pixels,
            painter.width,
            painter.height,
            x,
            header.y0 + 1,
            x + badge_width,
            header.y1 - 1,
            4,
            1,
            pack(theme.focus_border),
            Some(canvas.clip),
        );
        row_text(painter, canvas, x + 5, header.y0, "AGENT", theme.accent);
    }
    if let Some((attach, label)) = layout.attach {
        row_text(
            painter,
            canvas,
            attach.x0 + BTN_GAP / 2,
            header.y0,
            label,
            if flags.attach_on {
                theme.green
            } else {
                theme.muted
            },
        );
    }
    if let Some(send) = layout.send {
        icons::fill_rounded_rect(
            painter.pixels,
            painter.width,
            painter.height,
            send.x0,
            send.y0,
            send.x1,
            send.y1,
            BTN_RADIUS,
            pack(theme.accent),
            Some(canvas.clip),
        );
        let size = send.x1 - send.x0;
        let glyph = (size * 3 / 5).max(4);
        icons::draw_icon(
            painter.pixels,
            painter.width,
            painter.height,
            IconKind::ArrowUp,
            send.x0 + (size - glyph) / 2,
            send.y0 + (send.y1 - send.y0 - glyph) / 2,
            glyph,
            pack(theme.bg),
            Some(canvas.clip),
        );
    }
}

/// Cabecera de `Preview`/`Streaming`/`Finished`: modelo del preview o de la
/// config explícita y estado de la fase.
fn paint_phase_header(
    painter: &mut Painter<'_>,
    header: PixelRect,
    composer: &Composer,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    let cell_w = painter.metrics.cell_width.max(1.0);
    let mut x = header_text_start(header, canvas.row_h);
    row_text(painter, canvas, x, header.y0, "Agent", theme.bright);
    x += text_width("Agent", cell_w) + 4;
    // Modelo del preview o de la config explícita: nunca se lee env aquí y
    // todo texto pintado se sanea.
    let model = sanitize_display(
        composer
            .preview()
            .map(|preview| preview.model.as_str())
            .or_else(|| composer.config().map(|config| config.model.as_str()))
            .unwrap_or("(sin modelo)"),
    );
    row_text(painter, canvas, x, header.y0, &model, theme.text);
    x += text_width(&model, cell_w) + 6;
    match composer.phase() {
        Phase::Preview => {
            if let Some(preview) = composer.preview() {
                let destination = sanitize_display(&format!("· {}", preview.endpoint));
                row_text(painter, canvas, x, header.y0, &destination, theme.muted);
            }
        }
        Phase::Streaming => row_text(painter, canvas, x, header.y0, "Streaming...", theme.accent),
        Phase::Finished => {
            let (status, color) = match composer.outcome() {
                Some(Outcome::Done) => ("Done", theme.green),
                Some(Outcome::Failed(_)) => ("Error", theme.red),
                Some(Outcome::Cancelled) => ("Cancelled", theme.muted),
                None => ("—", theme.muted),
            };
            row_text(painter, canvas, x, header.y0, status, color);
        }
        Phase::Draft | Phase::Closed => {}
    }
}

/// Cuerpo literal bajo clip: borrador, preview medido o respuesta.
fn paint_body(
    painter: &mut Painter<'_>,
    body: PixelRect,
    layout: &Layout,
    composer: &Composer,
    canvas: &Canvas,
) {
    match composer.phase() {
        Phase::Draft => paint_draft_body(painter, body, layout.body_rows, composer, canvas),
        Phase::Preview => paint_preview_body(painter, body, layout.body_rows, composer, canvas),
        Phase::Streaming | Phase::Finished => {
            paint_reply_body(painter, body, layout.body_rows, composer, canvas);
        }
        Phase::Closed => {}
    }
}

/// Cuerpo de `Draft`: error de config y líneas del borrador con la fila del
/// cursor resaltada.
fn paint_draft_body(
    painter: &mut Painter<'_>,
    body: PixelRect,
    rows: usize,
    composer: &Composer,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    let mut y = body.y0;
    let mut rows = rows;
    if let Some(error) = composer.config_error_display()
        && rows > 0
    {
        row_text(
            painter,
            canvas,
            body.x0,
            y,
            &sanitize_display(&error),
            theme.muted,
        );
        y += canvas.row_h;
        rows -= 1;
    }
    let (cursor_line, _) = composer.draft().cursor_line_col();
    for (index, line) in composer.draft().text().split('\n').enumerate().take(rows) {
        if index == cursor_line {
            painter.fill(
                PixelRect {
                    x0: body.x0,
                    y0: y,
                    x1: body.x1,
                    y1: y + canvas.row_h,
                },
                theme.sel_bg,
            );
        }
        row_text(
            painter,
            canvas,
            body.x0,
            y,
            &sanitize_display(line),
            theme.text,
        );
        y += canvas.row_h;
    }
}

/// Cuerpo de `Preview`: la medición de `preview_fit` (filas y columnas
/// conservadoras CJK) es la misma que pinta `preview_lines`.
fn paint_preview_body(
    painter: &mut Painter<'_>,
    body: PixelRect,
    rows: usize,
    composer: &Composer,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    if let Some(preview) = composer.preview() {
        for (index, line) in preview_lines(preview).into_iter().take(rows).enumerate() {
            row_text(
                painter,
                canvas,
                body.x0,
                body.y0 + index as i32 * canvas.row_h,
                &line,
                if index < 2 { theme.muted } else { theme.text },
            );
        }
    }
}

/// Cuerpo de `Streaming`/`Finished`: últimas filas de la respuesta saneada o
/// el estado final si aún no hay respuesta.
fn paint_reply_body(
    painter: &mut Painter<'_>,
    body: PixelRect,
    rows: usize,
    composer: &Composer,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    let reply = composer.reply_text();
    if !reply.is_empty() {
        let sanitized = sanitize_display(reply);
        let lines: Vec<&str> = sanitized.split('\n').collect();
        let skip = lines.len().saturating_sub(rows);
        for (index, line) in lines.iter().skip(skip).enumerate() {
            row_text(
                painter,
                canvas,
                body.x0,
                body.y0 + index as i32 * canvas.row_h,
                line,
                theme.text,
            );
        }
    } else if composer.phase() == Phase::Finished {
        // Sin respuesta: el estado final también se muestra.
        let line = outcome_text(composer.outcome());
        row_text(
            painter,
            canvas,
            body.x0,
            body.y0,
            &sanitize_display(&line),
            theme.text,
        );
    }
}

/// Fila de botones clicables (primario en acento sólo si está activo).
fn paint_buttons(painter: &mut Painter<'_>, layout: &Layout, canvas: &Canvas) {
    let theme = painter.theme;
    for button in &layout.buttons {
        let background = if button.primary && button.enabled {
            theme.accent
        } else {
            theme.surface
        };
        let foreground = if button.primary && button.enabled {
            theme.bg
        } else if button.enabled {
            theme.text
        } else {
            theme.muted
        };
        icons::fill_rounded_rect(
            painter.pixels,
            painter.width,
            painter.height,
            button.rect.x0,
            button.rect.y0,
            button.rect.x1,
            button.rect.y1,
            BTN_RADIUS,
            pack(background),
            Some(canvas.clip),
        );
        icons::stroke_rounded_rect(
            painter.pixels,
            painter.width,
            painter.height,
            button.rect.x0,
            button.rect.y0,
            button.rect.x1,
            button.rect.y1,
            BTN_RADIUS,
            1,
            pack(theme.line),
            Some(canvas.clip),
        );
        row_text(
            painter,
            canvas,
            button.rect.x0 + BTN_PAD_X,
            button.rect.y0,
            button.label,
            foreground,
        );
    }
}

/// Pie de pista (sólo `Draft` y bandas degeneradas sin botones).
fn paint_footer(
    painter: &mut Painter<'_>,
    footer: PixelRect,
    composer: &Composer,
    canvas: &Canvas,
) {
    let theme = painter.theme;
    let hint = footer_hint(composer);
    if !hint.is_empty() {
        row_text(
            painter,
            canvas,
            footer.x0 + CARD_PAD,
            footer.y0,
            hint,
            theme.muted,
        );
    }
}

/// Texto del estado final (cuerpo o footer).
fn outcome_text(outcome: Option<&Outcome>) -> String {
    match outcome {
        Some(Outcome::Done) => "respuesta completa".to_string(),
        Some(Outcome::Cancelled) => "cancelado".to_string(),
        Some(Outcome::Failed(msg)) => format!("error: {msg}"),
        None => "—".to_string(),
    }
}

/// Pista del pie según la fase: qué hace `Ctrl+Enter`/`Esc` y por qué puede
/// estar deshabilitada la aprobación.
fn footer_hint(composer: &Composer) -> &'static str {
    match composer.phase() {
        Phase::Draft => "Ctrl+Enter: preview · Esc: cerrar",
        Phase::Preview => {
            if composer.approve_enabled() {
                "Ctrl+Enter: aprobar · Esc: editar"
            } else if composer.cancelling.is_some() {
                "cancelando pedido anterior · Esc: editar"
            } else {
                "preview no cabe: aprobar deshabilitado · Esc: editar"
            }
        }
        Phase::Streaming => "Esc: cancelar",
        Phase::Finished => "Esc: cerrar",
        Phase::Closed => "",
    }
}
