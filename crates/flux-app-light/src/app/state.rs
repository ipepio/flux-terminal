//! Estado interno cohesivo de la aplicación. Cada tipo posee su propia
//! política: geometría/vista, tipografía, caché de paneles, selección,
//! nonce de pegado, ratón/rueda y arrastres. Las operaciones de invalidación
//! viven aquí, no repartidas por los manejadores de eventos.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use cosmic_text::{Buffer, FontSystem, Metrics, SwashCache};
use flux_terminal::VisibleSnapshot;
#[cfg(test)]
use flux_terminal::{CoreDimensions, TerminalMode};
use flux_workspace::SessionId;

use crate::clipboard;
use crate::config::AppConfig;
use crate::panes;
use crate::renderer::{self, CellMetrics};
use crate::selection::{Position, Selection, SelectionRange};

/// Geometría inicial de la PTY hasta el primer resize real.
const INITIAL_COLUMNS: usize = 107;
const INITIAL_ROWS: usize = 35;

/// Acumulador de deltas de scroll fraccionarios: los gestos de touchpad
/// llegan en trozos decimales; no se trunca cada gesto a 0, se acumula y
/// solo se despachan líneas enteras.
#[derive(Default)]
struct ScrollAccumulator {
    fraction: f32,
}

impl ScrollAccumulator {
    /// Suma un delta en líneas y devuelve las líneas enteras a despachar
    /// (positivo = hacia el histórico); el resto queda acumulado.
    fn push(&mut self, delta_lines: f32) -> i32 {
        self.fraction += delta_lines;
        let whole = self.fraction.trunc() as i32;
        self.fraction -= whole as f32;
        whole
    }
}

/// Estado de vista/frame: tamaño físico confirmado, escala pendiente de
/// `Resized`, última geometría de rejilla, foco, título y zoom de panel.
pub(super) struct ViewState {
    sized: bool,
    width: u32,
    height: u32,
    title: String,
    focused: bool,
    pending_scale: Option<f64>,
    last_cols: usize,
    last_rows: usize,
    zoomed: bool,
}

impl ViewState {
    pub(super) fn new() -> Self {
        Self {
            sized: false,
            width: 0,
            height: 0,
            title: String::new(),
            focused: false,
            pending_scale: None,
            last_cols: INITIAL_COLUMNS,
            last_rows: INITIAL_ROWS,
            zoomed: false,
        }
    }

    pub(super) fn is_sized(&self) -> bool {
        self.sized
    }

    pub(super) fn width(&self) -> u32 {
        self.width
    }

    pub(super) fn height(&self) -> u32 {
        self.height
    }

    pub(super) fn frame_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// ¿El tamaño físico pedido difiere del último confirmado?
    pub(super) fn needs_frame_size(&self, width: u32, height: u32) -> bool {
        !self.sized || self.width != width || self.height != height
    }

    /// Confirma tamaño y escala juntos: a partir de aquí la superficie ya es
    /// válida para pintar.
    pub(super) fn commit_frame_size(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.sized = true;
    }

    /// Toma la escala pendiente del `Resized` si difiere de la actual.
    pub(super) fn take_pending_scale(&mut self, current: f64) -> Option<f64> {
        self.pending_scale.take().filter(|scale| *scale != current)
    }

    pub(super) fn set_pending_scale(&mut self, scale: f64) {
        self.pending_scale = Some(scale);
    }

    /// Actualiza la geometría de rejilla; devuelve si cambió (y por tanto
    /// hay que invalidar el contenido de todos los paneles activos).
    pub(super) fn grid_changed(&mut self, cols: usize, rows: usize) -> bool {
        if (cols, rows) == (self.last_cols, self.last_rows) {
            return false;
        }
        self.last_cols = cols;
        self.last_rows = rows;
        true
    }

    pub(super) fn zoomed(&self) -> bool {
        self.zoomed
    }

    pub(super) fn set_zoomed(&mut self, zoomed: bool) {
        self.zoomed = zoomed;
    }

    pub(super) fn toggle_zoomed(&mut self) {
        self.zoomed = !self.zoomed;
    }

    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    pub(super) fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    pub(super) fn set_title(&mut self, title: String) {
        self.title = title;
    }
}

/// Estado tipográfico: métricas monoespaciadas medidas con cosmic-text,
/// buffers reutilizables y escala DPI/fuente lógica.
pub(super) struct Typography {
    pub(super) font_system: FontSystem,
    pub(super) swash_cache: SwashCache,
    /// Buffer reutilizable para shaping por celda.
    pub(super) buffer: Buffer,
    /// Métricas monoespaciadas medidas con cosmic-text (escala DPI).
    pub(super) metrics: CellMetrics,
    scale_factor: f64,
    font_size: f32,
}

impl Typography {
    pub(super) fn new(config: &AppConfig) -> Self {
        let mut font_system = FontSystem::new();
        let scale_factor = 1.0;
        let font_size = config.font_size;
        let font_size_px = font_size * scale_factor as f32;
        let metrics = renderer::measure_metrics_with(
            &mut font_system,
            font_size_px,
            config.font_family.as_deref(),
            config.line_height,
        );
        let buffer = Buffer::new(
            &mut font_system,
            Metrics::new(font_size_px, metrics.cell_height.max(1.0)),
        );
        Self {
            font_system,
            swash_cache: SwashCache::new(),
            buffer,
            metrics,
            scale_factor,
            font_size,
        }
    }

    pub(super) fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    pub(super) fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Tamaño de zoom interactivo: se acota al rango permitido y solo
    /// informa de cambio si realmente varía.
    pub(super) fn set_font_size(&mut self, size: f32) -> bool {
        let size = size.clamp(8.0, 32.0);
        if size == self.font_size {
            return false;
        }
        self.font_size = size;
        true
    }

    /// Adopta el tamaño validado de la configuración sin acotar de nuevo.
    pub(super) fn adopt_font_size(&mut self, size: f32) {
        self.font_size = size;
    }

    /// Recalcula métricas y buffer para el nuevo factor de escala DPI;
    /// devuelve si el espacio físico de coordenadas cambió.
    pub(super) fn apply_scale(&mut self, scale_factor: f64, config: &AppConfig) -> bool {
        let changed = (scale_factor - self.scale_factor).abs() > f64::EPSILON;
        self.scale_factor = scale_factor;
        let font_size_px = self.font_size * scale_factor as f32;
        self.metrics =
            if config.font_family.is_none() && config.line_height == renderer::LINE_HEIGHT_RATIO {
                renderer::measure_metrics(&mut self.font_system, font_size_px)
            } else {
                renderer::measure_metrics_with(
                    &mut self.font_system,
                    font_size_px,
                    config.font_family.as_deref(),
                    config.line_height,
                )
            };
        self.buffer = Buffer::new(
            &mut self.font_system,
            Metrics::new(font_size_px, self.metrics.cell_height.max(1.0)),
        );
        changed
    }
}

/// Caché de snapshots solo de la tab activa, sesiones dirty pendientes de
/// un snapshot por frame y última geometría de PTY aplicada por sesión.
pub(super) struct PanelCache {
    snapshots: HashMap<SessionId, VisibleSnapshot>,
    dirty: HashSet<SessionId>,
    pane_geom: HashMap<SessionId, (usize, usize)>,
}

impl PanelCache {
    pub(super) fn new(dirty: impl IntoIterator<Item = SessionId>) -> Self {
        Self {
            snapshots: HashMap::new(),
            dirty: dirty.into_iter().collect(),
            pane_geom: HashMap::new(),
        }
    }

    pub(super) fn mark_dirty(&mut self, sid: SessionId) {
        self.dirty.insert(sid);
    }

    pub(super) fn mark_all_dirty(&mut self, sids: impl IntoIterator<Item = SessionId>) {
        self.dirty.extend(sids);
    }

    pub(super) fn clear_dirty(&mut self, sid: SessionId) {
        self.dirty.remove(&sid);
    }

    /// ¿El panel necesita releer el grid? Un snapshot cacheado solo sirve
    /// mientras la sesión no esté dirty.
    pub(super) fn needs_refresh(&self, sid: SessionId) -> bool {
        !self.snapshots.contains_key(&sid) || self.dirty.contains(&sid)
    }

    pub(super) fn store_snapshot(&mut self, sid: SessionId, snapshot: VisibleSnapshot) {
        self.snapshots.insert(sid, snapshot);
    }

    pub(super) fn snapshot(&self, sid: SessionId) -> Option<&VisibleSnapshot> {
        self.snapshots.get(&sid)
    }

    pub(super) fn extract_selection(
        &self,
        sid: SessionId,
        range: &SelectionRange,
    ) -> Option<String> {
        let snapshot = self.snapshots.get(&sid)?;
        Some(crate::selection::extract_text(&snapshot.rows, range))
    }

    /// Al cambiar de sesión visible se descarta el snapshot cacheado y se
    /// marcan dirty todas las hojas activas (el scrollback de cada PTY no
    /// se toca ni se recrean PTYs).
    pub(super) fn invalidate_all(&mut self, active: impl IntoIterator<Item = SessionId>) {
        self.snapshots.clear();
        self.dirty.clear();
        self.dirty.extend(active);
    }

    /// Poda las sesiones fuera de la tab activa; con zoom las hojas ocultas
    /// conservan su última geometría de PTY.
    pub(super) fn retain_visible(&mut self, keep: &HashSet<SessionId>, zoomed: bool) {
        if !zoomed {
            self.pane_geom.retain(|sid, _| keep.contains(sid));
        }
        self.snapshots.retain(|sid, _| keep.contains(sid));
        self.dirty.retain(|sid| keep.contains(sid));
    }

    pub(super) fn resize_plan(&self, panes: &[panes::Pane]) -> Vec<(SessionId, usize, usize)> {
        panes::resize_plan(panes, &self.pane_geom)
    }

    pub(super) fn record_geometry(&mut self, sid: SessionId, cols: usize, rows: usize) {
        self.pane_geom.insert(sid, (cols, rows));
    }
}

/// Selección visual y texto congelado al soltar: copiar o adjuntar usa el
/// texto exacto aunque la TUI repinte bajo el resaltado.
pub(super) struct SelectionState {
    selection: Option<Selection>,
    click_cursor: Option<flux_terminal::SnapshotCursor>,
    session: Option<SessionId>,
    frozen_text: Option<String>,
}

impl SelectionState {
    fn new() -> Self {
        Self {
            selection: None,
            click_cursor: None,
            session: None,
            frozen_text: None,
        }
    }

    pub(super) fn clear(&mut self) {
        self.selection = None;
        self.click_cursor = None;
        self.session = None;
        self.frozen_text = None;
    }

    /// Invalida la selección si pertenece a la sesión dada; devuelve si la
    /// invalidación ocurrió.
    pub(super) fn invalidate_session(&mut self, sid: SessionId) -> bool {
        if self.session != Some(sid) {
            return false;
        }
        self.clear();
        true
    }

    pub(super) fn start(
        &mut self,
        sid: SessionId,
        pos: Position,
        cursor: Option<flux_terminal::SnapshotCursor>,
    ) {
        self.click_cursor = cursor;
        self.selection = Some(Selection::start_at(pos));
        self.session = Some(sid);
        self.frozen_text = None;
    }

    pub(super) fn session(&self) -> Option<SessionId> {
        self.session
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.selection.is_some_and(|sel| sel.dragging)
    }

    pub(super) fn click_cursor(&self) -> Option<flux_terminal::SnapshotCursor> {
        self.click_cursor
    }

    pub(super) fn cancel_click(&mut self) {
        self.click_cursor = None;
    }

    pub(super) fn extend_to(&mut self, pos: Position) -> bool {
        match self.selection.as_mut() {
            Some(sel) if sel.dragging => {
                if pos != sel.anchor {
                    self.click_cursor = None;
                }
                sel.extend_to(pos);
                true
            }
            _ => false,
        }
    }

    /// Fin del arrastre sin congelar texto (pérdida de foco).
    pub(super) fn end_drag(&mut self) {
        if let Some(sel) = self.selection.as_mut() {
            sel.end_drag();
        }
    }

    /// Fin del arrastre activo; devuelve la sesión (si sigue asociada) y el
    /// rango para congelar el texto en el instante de soltar.
    pub(super) fn finish_drag(&mut self) -> Option<(Option<SessionId>, SelectionRange)> {
        let sel = self.selection.as_mut().filter(|sel| sel.dragging)?;
        sel.end_drag();
        let range = sel.range();
        Some((self.session, range))
    }

    pub(super) fn set_frozen_text(&mut self, text: Option<String>) {
        self.frozen_text = text;
    }

    pub(super) fn frozen_text(&self) -> Option<&str> {
        self.frozen_text.as_deref()
    }

    /// Rango activo para pintar el resaltado del panel dueño de la selección.
    pub(super) fn range_for(&self, sid: SessionId) -> Option<SelectionRange> {
        if self.session != Some(sid) {
            return None;
        }
        self.selection.as_ref().map(Selection::range)
    }

    /// Sesión y rango activos para extraer texto del snapshot.
    pub(super) fn captured_range(&self) -> Option<(SessionId, SelectionRange)> {
        let sid = self.session?;
        let selection = self.selection?;
        Some((sid, selection.range()))
    }

    /// Conserva rango y texto congelado al abrir un modal `agent-ui`
    /// (terminando el arrastre); sin ambos identifica la selección y la
    /// limpia. En la variante sin `agent-ui` siempre limpia.
    pub(super) fn preserve_for_modal(&mut self) {
        #[cfg(feature = "agent-ui")]
        match (self.selection, self.session) {
            (Some(mut sel), Some(sid)) => {
                sel.end_drag();
                self.selection = Some(sel);
                self.session = Some(sid);
            }
            _ => self.clear(),
        }
        #[cfg(not(feature = "agent-ui"))]
        self.clear();
    }
}

/// Nonce del último pedido de pegado: los resultados con nonce viejo se
/// descartan (no se acumulan pegados tardíos).
pub(super) struct PasteNonce {
    value: u64,
}

impl PasteNonce {
    fn new() -> Self {
        Self { value: 0 }
    }

    /// Invalida pegado pendiente e identifica un pedido nuevo.
    pub(super) fn next(&mut self) -> u64 {
        self.value = self.value.wrapping_add(1);
        self.value
    }

    /// Invalida sin pedir: cualquier resultado todavía en camino se
    /// descartará al llegar.
    pub(super) fn invalidate(&mut self) {
        self.value = self.value.wrapping_add(1);
    }

    /// ¿El resultado pegado corresponde al nonce vigente, con la ventana
    /// enfocada y la PTY viva?
    pub(super) fn accepts(&self, nonce: u64, focused: bool) -> bool {
        clipboard::paste_allowed(nonce, self.value, focused, true)
    }
}

/// Estado de scroll/barra: acumulador fraccional de la rueda normal,
/// última geometría de scroll por sesión y barra arrastrada.
struct ScrollState {
    accum: ScrollAccumulator,
    session: Option<SessionId>,
    extent: HashMap<SessionId, (usize, usize)>,
    bar_drag: Option<SessionId>,
}

impl ScrollState {
    fn new() -> Self {
        Self {
            accum: ScrollAccumulator::default(),
            session: None,
            extent: HashMap::new(),
            bar_drag: None,
        }
    }

    fn reset_input(&mut self) {
        self.accum = ScrollAccumulator::default();
        self.session = None;
        self.bar_drag = None;
    }
}

/// Estado del mouse reporting a la VT: botón capturado y última celda para
/// no repetir eventos idénticos, más el acumulador de rueda reportada.
struct ReportState {
    down: Option<(SessionId, u8, Position)>,
    motion_cell: Option<(SessionId, Position)>,
    wheel_accum: ScrollAccumulator,
    wheel_session: Option<SessionId>,
}

impl ReportState {
    fn new() -> Self {
        Self {
            down: None,
            motion_cell: None,
            wheel_accum: ScrollAccumulator::default(),
            wheel_session: None,
        }
    }

    fn reset_input(&mut self) {
        self.down = None;
        self.motion_cell = None;
        self.wheel_accum = ScrollAccumulator::default();
        self.wheel_session = None;
    }
}

/// Entrada de puntero/rueda del terminal: última posición física del
/// puntero, scroll local y mouse reporting SGR/X10.
pub(super) struct MouseState {
    pointer: Option<(f64, f64)>,
    scroll: ScrollState,
    report: ReportState,
}

impl MouseState {
    fn new() -> Self {
        Self {
            pointer: None,
            scroll: ScrollState::new(),
            report: ReportState::new(),
        }
    }

    pub(super) fn pointer(&self) -> Option<(f64, f64)> {
        self.pointer
    }

    pub(super) fn set_pointer(&mut self, pointer: Option<(f64, f64)>) {
        self.pointer = pointer;
    }

    /// Reinicia capturas transitorias (rueda, barra, botón reportado) sin
    /// perder la posición del puntero ni las extensiones de scroll.
    pub(super) fn reset_input(&mut self) {
        self.scroll.reset_input();
        self.report.reset_input();
    }

    /// Acumula un delta de rueda local para `sid`; al cambiar de sesión se
    /// descarta la fracción anterior.
    pub(super) fn wheel_steps(&mut self, sid: SessionId, delta_lines: f32) -> i32 {
        if self.scroll.session != Some(sid) {
            self.scroll.session = Some(sid);
            self.scroll.accum = ScrollAccumulator::default();
        }
        self.scroll.accum.push(delta_lines)
    }

    /// Acumula un delta de rueda que se reportará a la VT de `sid`.
    pub(super) fn report_wheel_steps(&mut self, sid: SessionId, delta_lines: f32) -> i32 {
        if self.report.wheel_session != Some(sid) {
            self.report.wheel_session = Some(sid);
            self.report.wheel_accum = ScrollAccumulator::default();
        }
        self.report.wheel_accum.push(delta_lines)
    }

    pub(super) fn scroll_extent(&self, sid: SessionId) -> Option<(usize, usize)> {
        self.scroll.extent.get(&sid).copied()
    }

    pub(super) fn set_scroll_extent(&mut self, sid: SessionId, extent: (usize, usize)) {
        self.scroll.extent.insert(sid, extent);
    }

    pub(super) fn retain_scroll_extents(&mut self, keep: &HashSet<SessionId>) {
        self.scroll.extent.retain(|sid, _| keep.contains(sid));
    }

    pub(super) fn scrollbar_drag(&self) -> Option<SessionId> {
        self.scroll.bar_drag
    }

    pub(super) fn set_scrollbar_drag(&mut self, sid: Option<SessionId>) {
        self.scroll.bar_drag = sid;
    }

    pub(super) fn report_down(&self) -> Option<(SessionId, u8, Position)> {
        self.report.down
    }

    pub(super) fn clear_report_down(&mut self) {
        self.report.down = None;
    }

    /// Captura un botón presionado sobre una celda válida; falla si ya hay
    /// otro botón capturado.
    pub(super) fn capture_press(&mut self, sid: SessionId, code: u8, cell: Position) -> bool {
        if self.report.down.is_some() {
            return false;
        }
        self.report.down = Some((sid, code, cell));
        self.report.motion_cell = Some((sid, cell));
        true
    }

    pub(super) fn captured_down(&self) -> Option<(SessionId, u8)> {
        self.report.down.map(|(sid, code, _)| (sid, code))
    }

    /// Actualiza la última celda de la captura vigente (el extremo del
    /// arrastre importa incluso sin reportes de movimiento).
    pub(super) fn update_captured_cell(&mut self, cell: Position) {
        if let Some((_, _, last)) = self.report.down.as_mut() {
            *last = cell;
        }
    }

    pub(super) fn report_motion_cell(&self) -> Option<(SessionId, Position)> {
        self.report.motion_cell
    }

    pub(super) fn set_report_motion_cell(&mut self, cell: Option<(SessionId, Position)>) {
        self.report.motion_cell = cell;
    }
}

/// Arrastres activos que invalidan las acciones de puntero: tirador del
/// cajón y divisor de paneles. Sobreviven al reseteo de contexto de entrada
/// (pulsar un divisor captura el arrastre y no lo cancela).
pub(super) struct DragState {
    drawer: bool,
    split: Option<panes::PixelDivider>,
}

impl DragState {
    fn new() -> Self {
        Self {
            drawer: false,
            split: None,
        }
    }

    pub(super) fn dragging_drawer(&self) -> bool {
        self.drawer
    }

    pub(super) fn set_dragging_drawer(&mut self, dragging: bool) {
        self.drawer = dragging;
    }

    pub(super) fn dragging_split(&self) -> Option<panes::PixelDivider> {
        self.split
    }

    pub(super) fn set_dragging_split(&mut self, split: Option<panes::PixelDivider>) {
        self.split = split;
    }

    pub(super) fn clear(&mut self) {
        self.drawer = false;
        self.split = None;
    }
}

/// Ventana y tolerancia del guard contra doble clic accidental en la `×`
/// de una pestaña: solo afecta a aciertos Close repetidos en la misma zona.
const TAB_CLOSE_GUARD: Duration = Duration::from_millis(450);
const TAB_CLOSE_TOLERANCE: i32 = 4;

/// Guard puro de tiempo/posición para el cierre de pestañas: ignora un
/// segundo Close dentro de la ventana y tolerancia; Select, `+` y clics en
/// otra posición no lo consultan.
#[derive(Default)]
pub(super) struct TabCloseGuard {
    last: Option<(Instant, i32, i32)>,
}

impl TabCloseGuard {
    pub(super) fn allows(&mut self, now: Instant, x: i32, y: i32) -> bool {
        if let Some((at, last_x, last_y)) = self.last {
            let close_in_time = now.saturating_duration_since(at) < TAB_CLOSE_GUARD;
            let near_x = (i64::from(x) - i64::from(last_x)).abs() <= i64::from(TAB_CLOSE_TOLERANCE);
            let near_y = (i64::from(y) - i64::from(last_y)).abs() <= i64::from(TAB_CLOSE_TOLERANCE);
            if close_in_time && near_x && near_y {
                return false;
            }
        }
        self.last = Some((now, x, y));
        true
    }
}

/// Contexto de entrada del terminal: preedit IME, selección, nonce de
/// pegado, ratón/rueda y arrastres. `reset_input` es la política explícita
/// de invalidación al cambiar foco, pestaña/panel, tamaño o abrir modales.
pub(super) struct InteractionState {
    ime_preedit: bool,
    pub(super) selection: SelectionState,
    pub(super) paste: PasteNonce,
    pub(super) mouse: MouseState,
    pub(super) drag: DragState,
    pub(super) tab_close: TabCloseGuard,
}

impl InteractionState {
    pub(super) fn new() -> Self {
        Self {
            ime_preedit: false,
            selection: SelectionState::new(),
            paste: PasteNonce::new(),
            mouse: MouseState::new(),
            drag: DragState::new(),
            tab_close: TabCloseGuard::default(),
        }
    }

    pub(super) fn ime_preedit(&self) -> bool {
        self.ime_preedit
    }

    pub(super) fn set_ime_preedit(&mut self, preedit: bool) {
        self.ime_preedit = preedit;
    }

    /// Invalida selección, arrastres transitorios de ratón/rueda, nonce de
    /// pegado y preedit. No toca los arrastres de cajón/divisor.
    pub(super) fn reset_input(&mut self) {
        self.ime_preedit = false;
        self.selection.clear();
        self.mouse.reset_input();
        self.paste.invalidate();
    }

    /// Como `reset_input`, pero con `agent-ui` conserva la selección (sin
    /// arrastre) y el texto congelado para adjuntarlos al compositor; en la
    /// variante sin `agent-ui` la selección se descarta igualmente.
    pub(super) fn reset_input_keeping_selection(&mut self) {
        self.ime_preedit = false;
        self.mouse.reset_input();
        self.paste.invalidate();
        self.selection.preserve_for_modal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flux_workspace::{Direction, Workspace};
    use std::path::PathBuf;

    fn sessions() -> (SessionId, SessionId) {
        let mut ws = Workspace::new();
        ws.create_tab(PathBuf::from("/tmp")).unwrap();
        let first = ws.focused_session().unwrap();
        let second = ws.split_focused(Direction::Horizontal).unwrap();
        (first, second)
    }

    fn session() -> SessionId {
        sessions().0
    }

    fn snapshot() -> VisibleSnapshot {
        VisibleSnapshot {
            dimensions: CoreDimensions::default(),
            scrollback_offset: 0,
            rows: Vec::new(),
            cursor: None,
            mode: TerminalMode::default(),
        }
    }

    fn divider() -> panes::PixelDivider {
        let mut ws = Workspace::new();
        ws.create_tab(PathBuf::from("/tmp")).unwrap();
        ws.split_focused(Direction::Horizontal).unwrap();
        let mut divs = ws.active_tab().unwrap().dividers(100, 50);
        let div = divs.remove(0);
        panes::PixelDivider {
            split_id: div.split_id,
            direction: div.direction,
            hit_rect: panes::PixelRect {
                x0: 0,
                y0: 0,
                x1: 10,
                y1: 10,
            },
            track_start: 0,
            track_end: 10,
        }
    }

    #[test]
    fn scroll_acumula_trozos_fraccionarios() {
        let mut acc = ScrollAccumulator::default();
        assert_eq!(acc.push(0.4), 0);
        assert_eq!(acc.push(0.4), 0);
        assert_eq!(acc.push(0.4), 1); // 1.2 acumuladas => 1 línea, resto 0.2
        assert_eq!(acc.push(0.9), 1); // 1.1 => 1 línea, resto 0.1
        assert_eq!(acc.push(0.9), 1); // 1.0 => 1 línea, resto 0

        // Diez décimos sucesivos: los nueve primeros no despachan; el
        // décimo sí.
        let mut acc2 = ScrollAccumulator::default();
        for i in 0..9 {
            assert_eq!(acc2.push(0.1), 0, "trozo {i}");
        }
        assert_eq!(acc2.push(0.1), 1);

        // Negativo (hacia el final) acumula igual.
        let mut acc3 = ScrollAccumulator::default();
        assert_eq!(acc3.push(-0.6), 0);
        assert_eq!(acc3.push(-0.6), -1);
        assert_eq!(acc3.push(-0.2), 0);
    }

    #[test]
    fn seleccion_invalida_solo_su_sesion_y_conserva_texto_congelado() {
        let (sid, other) = sessions();
        let mut state = SelectionState::new();
        state.start(sid, Position { row: 1, col: 2 }, None);
        state.set_frozen_text(Some(String::from("texto")));
        // Otra sesión no toca la selección ni el texto congelado.
        assert!(!state.invalidate_session(other));
        assert_eq!(state.session(), Some(sid));
        assert_eq!(state.frozen_text(), Some("texto"));
        // La sesión dueña la invalida por completo.
        assert!(state.invalidate_session(sid));
        assert_eq!(state.session(), None);
        assert_eq!(state.frozen_text(), None);
        assert_eq!(state.captured_range(), None);
    }

    #[test]
    fn captura_al_soltar_devuelve_rango_y_congela_texto() {
        let sid = session();
        let mut state = SelectionState::new();
        state.start(
            sid,
            Position { row: 0, col: 1 },
            Some(flux_terminal::SnapshotCursor {
                row: 0,
                column: 8,
                shape: flux_terminal::CursorShape::Beam,
            }),
        );
        assert!(state.click_cursor().is_some());
        assert!(state.is_dragging());
        assert!(state.extend_to(Position { row: 0, col: 4 }));
        assert!(state.click_cursor().is_none());
        let (owner, range) = state.finish_drag().expect("arrastre activo");
        assert_eq!(owner, Some(sid));
        assert_eq!(range.start, Position { row: 0, col: 1 });
        assert_eq!(range.end, Position { row: 0, col: 4 });
        assert!(!state.is_dragging());
        // Un segundo fin de arrastre sin arrastre activo no produce captura.
        assert!(state.finish_drag().is_none());
        // El rango sigue disponible para pintar solo en su sesión.
        assert!(state.range_for(sid).is_some());
    }

    #[test]
    fn nonce_descarta_pegados_tardios_o_sin_foco() {
        let mut nonce = PasteNonce::new();
        let first = nonce.next();
        assert!(nonce.accepts(first, true));
        assert!(!nonce.accepts(first, false));
        nonce.invalidate();
        assert!(!nonce.accepts(first, true));
        let next = nonce.next();
        assert!(nonce.accepts(next, true));
    }

    #[test]
    fn cache_de_paneles_invalida_snapshots_y_poda_sesiones_fuera_de_tab() {
        let sid = session();
        let mut cache = PanelCache::new([sid]);
        assert!(cache.needs_refresh(sid));
        cache.store_snapshot(sid, snapshot());
        cache.clear_dirty(sid);
        assert!(!cache.needs_refresh(sid));
        assert!(cache.snapshot(sid).is_some());
        // Un dirty explícito obliga a releer el grid.
        cache.mark_dirty(sid);
        assert!(cache.needs_refresh(sid));
        // Cambio de visible: se descartan snapshots y la hoja activa queda
        // dirty para el próximo frame.
        cache.invalidate_all([sid]);
        assert!(cache.snapshot(sid).is_none());
        assert!(cache.needs_refresh(sid));
        // Poda de sesiones que ya no están en la tab activa.
        cache.store_snapshot(sid, snapshot());
        cache.clear_dirty(sid);
        cache.retain_visible(&HashSet::new(), false);
        assert!(cache.snapshot(sid).is_none());
    }

    #[test]
    fn reset_input_conserva_arrastre_de_divisor_y_limpia_capturas() {
        let sid = session();
        let mut input = InteractionState::new();
        input.set_ime_preedit(true);
        input
            .selection
            .start(sid, Position { row: 0, col: 0 }, None);
        input.selection.set_frozen_text(Some(String::from("x")));
        input.mouse.set_pointer(Some((10.0, 20.0)));
        input.mouse.set_scroll_extent(sid, (3, 9));
        input.mouse.set_scrollbar_drag(Some(sid));
        input
            .mouse
            .capture_press(sid, 0, Position { row: 0, col: 1 });
        input.drag.set_dragging_drawer(true);
        let div = divider();
        input.drag.set_dragging_split(Some(div));

        input.reset_input();

        // Pulsar el divisor captura el arrastre y el reset no lo cancela.
        assert_eq!(input.drag.dragging_split(), Some(div));
        assert!(input.drag.dragging_drawer());
        assert!(input.mouse.scrollbar_drag().is_none());
        assert!(input.mouse.report_down().is_none());
        assert!(!input.ime_preedit());
        assert_eq!(input.selection.captured_range(), None);
        assert_eq!(input.selection.frozen_text(), None);
        // La extensión de scroll y la posición del puntero no se pierden.
        assert_eq!(input.mouse.scroll_extent(sid), Some((3, 9)));
        assert_eq!(input.mouse.pointer(), Some((10.0, 20.0)));
    }

    #[test]
    fn rueda_acumula_por_sesion_y_reinicia_al_cambiar() {
        let (sid, other) = sessions();
        let mut mouse = MouseState::new();
        assert_eq!(mouse.wheel_steps(sid, 0.5), 0);
        assert_eq!(mouse.wheel_steps(sid, 0.5), 1);
        // Cambiar de sesión descarta la fracción pendiente.
        assert_eq!(mouse.wheel_steps(sid, 0.5), 0);
        assert_eq!(mouse.wheel_steps(other, 0.5), 0);
        assert_eq!(mouse.wheel_steps(other, 0.6), 1);
    }

    #[test]
    fn guard_de_close_ignora_solo_repetido_cercano_y_en_ventana() {
        let base = Instant::now();
        let mut guard = TabCloseGuard::default();
        assert!(guard.allows(base, 100, 20));
        // Mismo punto o dentro de la tolerancia de 4 px antes de 450 ms:
        // se ignora el segundo Close.
        assert!(!guard.allows(base + Duration::from_millis(1), 100, 20));
        assert!(!guard.allows(base + Duration::from_millis(200), 104, 24));
        assert!(!guard.allows(base + Duration::from_millis(449), 96, 16));
        // Pasada la ventana, el mismo punto vuelve a permitirse.
        assert!(guard.allows(base + Duration::from_millis(450), 100, 20));

        // Otra posición fuera de tolerancia no se bloquea.
        let mut guard = TabCloseGuard::default();
        assert!(guard.allows(base, 100, 20));
        assert!(guard.allows(base + Duration::from_millis(10), 105, 20));
        assert!(guard.allows(base + Duration::from_millis(20), 100, 25));
        // Límite exacto de tiempo y de cada eje.
        let mut guard = TabCloseGuard::default();
        assert!(guard.allows(base, 50, 20));
        assert!(!guard.allows(base + Duration::from_millis(449), 54, 24));
        assert!(guard.allows(base + Duration::from_millis(450), 54, 24));
        // Otros aciertos (Select, +) no usan este guard: solo Close lo
        // consulta, y el estado no se reinicia al cambiar de tab/contexto.
        let mut input = InteractionState::new();
        assert!(input.tab_close.allows(base, 10, 10));
        input.reset_input();
        assert!(
            !input
                .tab_close
                .allows(base + Duration::from_millis(50), 10, 10)
        );
    }

    #[test]
    fn vista_detecta_cambio_de_rejilla_y_escala_pendiente() {
        let mut view = ViewState::new();
        assert!(view.needs_frame_size(900, 600));
        view.commit_frame_size(900, 600);
        assert!(!view.needs_frame_size(900, 600));
        assert!(view.grid_changed(80, 24));
        assert!(!view.grid_changed(80, 24));
        assert!(view.grid_changed(90, 24));
        view.set_pending_scale(2.0);
        assert_eq!(view.take_pending_scale(1.0), Some(2.0));
        assert_eq!(view.take_pending_scale(1.0), None);
        view.set_pending_scale(1.0);
        assert_eq!(view.take_pending_scale(1.0), None);
    }
}
