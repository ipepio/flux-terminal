//! Modelo puro del compositor: fases, borrador, adjunto explícito, preview
//! medido, aprobación y respuesta. La UI es la única dueña de
//! `flux_agent::Running`; aquí no hay hilos, timers ni red.

use flux_agent::queue::{InferenceQueue, JobId};

use crate::painter::TEXT_MAX_CHARS;
use crate::panes::PixelRect;
use crate::renderer;

use super::draft::Draft;

/// Tope de bytes del adjunto de selección.
pub const MAX_ATTACHMENT_BYTES: usize = 512;
/// Tope de la respuesta mostrada (coincide con la cota del cliente).
pub const REPLY_CAP: usize = 128 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Closed,
    Draft,
    Preview,
    Streaming,
    Finished,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,
    Cancelled,
    Failed(String),
}

/// Config explícita por env; la UI nunca lee tokens (las PTYs heredan env).
#[derive(Clone)]
pub struct AgentConfig {
    pub endpoint: String,
    pub model: String,
    pub error: Option<String>,
}

impl AgentConfig {
    /// Config explícita presente (la UI nunca lee tokens).
    pub fn is_configured(&self) -> bool {
        !self.endpoint.is_empty() && !self.model.is_empty()
    }

    /// Acepta una base OpenAI /v1 además del endpoint completo. El proveedor
    /// valida la URL resultante y el preview muestra ese mismo destino.
    pub fn provider(&self) -> Result<flux_agent::Provider, flux_agent::Error> {
        let endpoint = self.endpoint.strip_suffix('/').unwrap_or(&self.endpoint);
        if endpoint.ends_with("/v1") {
            flux_agent::Provider::new(&format!("{endpoint}/chat/completions"), &self.model, None)
        } else {
            flux_agent::Provider::new(endpoint, &self.model, None)
        }
    }

    #[cfg(test)]
    pub fn from_env() -> Self {
        Self::from_env_with_defaults(None, None)
    }

    pub fn from_env_with_defaults(
        default_endpoint: Option<&str>,
        default_model: Option<&str>,
    ) -> Self {
        let config = Self {
            endpoint: std::env::var("FLUX_AGENT_ENDPOINT")
                .unwrap_or_else(|_| default_endpoint.unwrap_or_default().into()),
            model: std::env::var("FLUX_AGENT_MODEL")
                .unwrap_or_else(|_| default_model.unwrap_or_default().into()),
            error: None,
        };
        let error = if !config.is_configured() {
            Some(String::from(
                "Configura el endpoint y el modelo en Ajustes → Agent",
            ))
        } else {
            None
        };
        Self { error, ..config }
    }
}

/// Preview literal: destino canónico, modelo y texto exacto.
pub struct PreviewInfo {
    pub endpoint: String,
    pub model: String,
    pub message: String,
}

/// Líneas literales saneadas del preview: destino, modelo y cada línea del
/// texto exacto del mensaje.
pub fn preview_lines(preview: &PreviewInfo) -> Vec<String> {
    let mut lines = vec![
        format!("Destino: {}", sanitize_display(&preview.endpoint)),
        format!("Modelo: {}", sanitize_display(&preview.model)),
    ];
    lines.extend(
        sanitize_display(&preview.message)
            .split('\n')
            .map(str::to_owned),
    );
    lines
}

/// Modelo puro del compositor: fases, preview medido y respuesta.
pub struct Composer {
    pub(super) phase: Phase,
    config: Option<AgentConfig>,
    draft: Draft,
    pub(super) available_selection: Option<String>,
    attach_selection: bool,
    pub(super) pending: Option<flux_agent::Pending>,
    pub(super) preview: Option<PreviewInfo>,
    pub(super) running: Option<flux_agent::Running>,
    pub(super) reply: String,
    pub(super) outcome: Option<Outcome>,
    pub(super) queue: InferenceQueue,
    session_id: u64,
    pub(super) active_job: Option<JobId>,
    // Cancelar es asíncrono: se bloquean envíos hasta que termine el worker
    // anterior, incluso si se reabre el compositor.
    pub(super) cancelling: Option<(JobId, flux_agent::Running)>,
    /// El preview medido cabe en el viewport (filas y columnas): la
    /// aprobación depende sólo de esta medición.
    pub(super) preview_fits: bool,
    config_error: Option<String>,
}

impl Composer {
    pub fn new() -> Self {
        Self {
            phase: Phase::Closed,
            config: None,
            draft: Draft::new(),
            available_selection: None,
            attach_selection: false,
            pending: None,
            preview: None,
            running: None,
            reply: String::new(),
            outcome: None,
            queue: InferenceQueue::default(),
            session_id: 0,
            active_job: None,
            cancelling: None,
            preview_fits: false,
            config_error: None,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    #[cfg(test)]
    pub fn open(&mut self, config: &AgentConfig) -> bool {
        self.open_with_selection(config, None)
    }

    pub fn open_with_selection(&mut self, config: &AgentConfig, selection: Option<String>) -> bool {
        self.close();
        self.session_id = self.session_id.saturating_add(1);
        self.phase = Phase::Draft;
        self.config = Some(config.clone());
        self.draft = Draft::new();
        self.available_selection = selection.and_then(|text| {
            // El saneado no reduce bytes: limitar también la entrada evita
            // ampliar selecciones largas que de todas formas se recortarían.
            // Guardar tabs como texto visible hace coincidir envío y preview.
            let end = text.floor_char_boundary(MAX_ATTACHMENT_BYTES);
            let mut text = sanitize_display(&text[..end]).replace('\t', "\\x09");
            let end = text.floor_char_boundary(MAX_ATTACHMENT_BYTES);
            text.truncate(end);
            (!text.is_empty()).then_some(text)
        });
        self.reply.clear();
        self.outcome = None;
        self.config_error = config.error.clone();
        true
    }

    pub fn toggle_attachment(&mut self) -> bool {
        if self.phase != Phase::Draft || !self.has_available_selection() {
            return false;
        }
        self.attach_selection = !self.attach_selection;
        true
    }

    pub fn attachment_enabled(&self) -> bool {
        self.attach_selection
    }

    pub fn has_available_selection(&self) -> bool {
        self.available_selection.is_some()
    }

    pub fn effective_message(&self) -> String {
        let draft = self.draft.text();
        match &self.available_selection {
            Some(selection) if self.attach_selection => {
                format!("{draft}\n\n[selection]\n{selection}")
            }
            _ => draft.to_owned(),
        }
    }

    pub fn close(&mut self) {
        self.cancel_active();
        self.clear_preview();
        self.available_selection = None;
        self.attach_selection = false;
        self.phase = Phase::Closed;
    }

    fn clear_preview(&mut self) {
        self.pending = None;
        self.preview = None;
        self.preview_fits = false;
    }

    fn cancel_active(&mut self) {
        if let Some(id) = self.active_job.take() {
            let _ = self.queue.cancel(id);
            if let Some(mut running) = self.running.take() {
                running.cancel();
                if running.take_result().is_none() {
                    self.cancelling = Some((id, running));
                }
            }
        }
    }

    /// `Esc`: cancela/cierra según la fase.
    pub fn escape(&mut self) -> bool {
        match self.phase {
            Phase::Closed => false,
            Phase::Draft => {
                self.close();
                true
            }
            Phase::Preview => {
                self.cancel_active();
                self.clear_preview();
                self.phase = Phase::Draft;
                true
            }
            Phase::Streaming => {
                self.cancel_active();
                self.outcome = Some(Outcome::Cancelled);
                self.phase = Phase::Finished;
                true
            }
            Phase::Finished => {
                self.close();
                true
            }
        }
    }

    /// Perder foco invalida la aprobación en curso (y cancela lo enviado).
    pub fn focus_loss(&mut self) -> bool {
        match self.phase {
            Phase::Preview | Phase::Streaming => self.escape(),
            _ => false,
        }
    }

    /// Geometría invalidada (resize/DPI): se reinicia el ajuste medido; la
    /// aprobación queda deshabilitada hasta que `update_viewport` vuelva a
    /// medir.
    pub fn invalidate_layout(&mut self) {
        self.preview_fits = false;
    }

    /// Mide el viewport real: la aprobación sólo se habilita si el preview
    /// literal completo (filas y columnas) cabe en el rect del compositor.
    pub fn update_viewport(&mut self, rect: Option<PixelRect>, metrics: &renderer::CellMetrics) {
        let Some(rect) = rect else {
            self.preview_fits = false;
            return;
        };
        if self.phase != Phase::Preview {
            self.preview_fits = false;
            return;
        }
        let Some(preview) = self.preview.as_ref() else {
            self.preview_fits = false;
            return;
        };
        let lines = preview_lines(preview);
        let row_h = (metrics.cell_height.max(1.0)) as i32;
        let avail_rows = (((rect.y1 - rect.y0) / row_h).max(0) as usize).saturating_sub(2);
        let avail_cols = (((rect.x1 - rect.x0 - 8).max(0)) as f32 / metrics.cell_width.max(1.0))
            .floor() as usize;
        // Cuenta conservadora de columnas: los caracteres no ASCII (p. ej.
        // CJK de ancho doble) cuentan como 2 columnas para no desbordar ni
        // truncar el preview aprobado.
        let display_cols =
            |line: &str| -> usize { line.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum() };
        self.preview_fits = avail_rows >= lines.len()
            && avail_cols > 0
            && lines.iter().all(|line| {
                line.chars().count() <= TEXT_MAX_CHARS
                    && display_cols(&flux_files::escape_controls(line)) <= avail_cols
            });
    }

    /// Armado: reserva un trabajo, sin iniciar ninguna petición al proveedor.
    pub fn arm(&mut self, pending: flux_agent::Pending) -> bool {
        if self.phase != Phase::Draft || self.active_job.is_some() {
            return false;
        }
        let Ok(id) = self.queue.enqueue(self.session_id) else {
            return false;
        };
        if self.queue.start_next() != Some(id) || self.queue.mark_awaiting_approval(id).is_err() {
            let _ = self.queue.cancel(id);
            return false;
        }
        self.active_job = Some(id);
        self.preview = Some(PreviewInfo {
            endpoint: pending.endpoint().to_string(),
            model: pending.model().to_string(),
            message: pending.message().to_string(),
        });
        self.pending = Some(pending);
        self.preview_fits = false;
        self.phase = Phase::Preview;
        true
    }

    /// Aprobar sólo si el preview medido cabe en el viewport y hay un
    /// pending real.
    pub fn approve_enabled(&self) -> bool {
        self.phase == Phase::Preview
            && self.pending.is_some()
            && self.preview_fits
            && self.cancelling.is_none()
    }

    /// Transición única que entrega el `Pending` para iniciar la petición.
    pub fn begin_approval(&mut self) -> Option<(u64, flux_agent::Pending)> {
        if !self.approve_enabled() {
            return None;
        }
        let id = self.active_job?;
        self.queue.resume_approved(id).ok()?;
        self.pending.take().map(|pending| (id.as_u64(), pending))
    }

    pub fn start_streaming(&mut self, running: flux_agent::Running) {
        self.running = Some(running);
        self.reply.clear();
        self.outcome = None;
        self.phase = Phase::Streaming;
    }

    /// Falló la aprobación (p. ej. el worker no arrancó): volver a `Draft`
    /// para no quedar atascado en `Preview` sin `pending`.
    pub fn fail_approval(&mut self, error: String) {
        if let Some(id) = self.active_job.take() {
            let _ = self.queue.finish(id, false);
        }
        self.clear_preview();
        self.config_error = Some(error);
        self.phase = Phase::Draft;
    }

    pub fn config_error_mut(&mut self) -> &mut Option<String> {
        &mut self.config_error
    }

    pub(super) fn config_error_display(&self) -> Option<String> {
        self.config_error.clone()
    }

    pub fn config(&self) -> Option<&AgentConfig> {
        self.config.as_ref()
    }

    /// Drena texto ya enviado (despertar `AgentNotify::Text`) del pedido
    /// dado; los eventos tardíos de otros pedidos se ignoran.
    pub fn drain_text(&mut self, id: u64) -> bool {
        if self.phase != Phase::Streaming || self.active_job.map(JobId::as_u64) != Some(id) {
            return false;
        }
        let Some(running) = &mut self.running else {
            return false;
        };
        let mut changed = false;
        while let Some(chunk) = running.try_recv_text() {
            changed |= append_capped(&mut self.reply, &chunk);
            if self.reply.len() >= REPLY_CAP {
                break;
            }
        }
        changed
    }

    /// Resultado definitivo, tomado una sola vez: primero drena texto
    /// pendiente; sólo pasa a `Finished` si el resultado ya llegó.
    pub fn finish(&mut self, id: u64) -> bool {
        if let Some((cancelled, running)) = &mut self.cancelling
            && cancelled.as_u64() == id
        {
            if running.take_result().is_none() {
                return false;
            }
            self.cancelling = None;
            return true; // Puede habilitar aprobar un preview nuevo.
        }
        let Some(job) = self.active_job else {
            return false;
        };
        if self.phase != Phase::Streaming || job.as_u64() != id {
            return false;
        }
        self.drain_text(id);
        let Some(running) = &mut self.running else {
            return false;
        };
        let Some(result) = running.take_result() else {
            return false;
        };
        if result == Err(flux_agent::Error::Cancelled) {
            let _ = self.queue.cancel(job);
        } else {
            let _ = self.queue.finish(job, result.is_ok());
        }
        self.outcome = Some(match result {
            Ok(()) => Outcome::Done,
            Err(flux_agent::Error::Cancelled) => Outcome::Cancelled,
            Err(err) => Outcome::Failed(err.to_string()),
        });
        self.running = None;
        self.active_job = None;
        self.phase = Phase::Finished;
        true
    }

    pub fn reply_text(&self) -> &str {
        &self.reply
    }

    pub fn outcome(&self) -> Option<&Outcome> {
        self.outcome.as_ref()
    }

    pub fn preview(&self) -> Option<&PreviewInfo> {
        self.preview.as_ref()
    }

    pub fn draft(&self) -> &Draft {
        &self.draft
    }

    pub fn draft_mut(&mut self) -> &mut Draft {
        &mut self.draft
    }

    /// Texto literal para copiar (botón `Copy`): sólo en `Finished`, saneado
    /// y acotado a `REPLY_CAP` en una frontera UTF-8 válida.
    pub fn reply_for_copy(&self) -> Option<String> {
        if self.phase != Phase::Finished {
            return None;
        }
        let sanitized = sanitize_display(&self.reply);
        let mut end = sanitized.len().min(REPLY_CAP);
        while end > 0 && !sanitized.is_char_boundary(end) {
            end -= 1;
        }
        let text = &sanitized[..end];
        (!text.is_empty()).then(|| text.to_string())
    }

    /// Botón `New` desde `Finished`: vuelve a `Draft` con un borrador nuevo,
    /// conservando la config explícita (la selección disponible se descarta
    /// al cerrar). Ids monótonos intactos: los eventos tardíos de la
    /// sesión anterior siguen ignorados.
    pub fn reset_draft(&mut self) -> bool {
        if self.phase != Phase::Finished {
            return false;
        }
        self.close();
        let Some(config) = self.config.clone() else {
            return false;
        };
        let config_error = config.error.clone();
        self.session_id = self.session_id.saturating_add(1);
        self.phase = Phase::Draft;
        self.config = Some(config);
        self.draft = Draft::new();
        self.reply.clear();
        self.outcome = None;
        self.config_error = config_error;
        true
    }
}

/// Anexa `chunk` a `reply` sin superar jamás `REPLY_CAP` bytes: si el chunk
/// rebasa el espacio restante, se recorta en una frontera UTF-8 válida.
/// Devuelve si algo se anexó.
pub(super) fn append_capped(reply: &mut String, chunk: &str) -> bool {
    let room = REPLY_CAP.saturating_sub(reply.len());
    let mut end = chunk.len().min(room);
    while end > 0 && !chunk.is_char_boundary(end) {
        end -= 1;
    }
    if end == 0 {
        return false;
    }
    reply.push_str(&chunk[..end]);
    true
}

/// Escapa controles y bidi para que la respuesta nunca ejecute la terminal.
pub fn sanitize_display(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(
                c,
                '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
        {
            out.push_str(&c.escape_unicode().to_string());
        } else {
            out.push(c);
        }
    }
    out
}
