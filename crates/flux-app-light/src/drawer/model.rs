//! Modelo puro del cajón: foco, generación de raíz, árbol perezoso, cursor,
//! scroll, filtro y preview. Todo el I/O vive en el worker; aquí solo se
//! encolan pedidos acotados y se aceptan resultados vigentes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use flux_files::GitState;
use flux_files::watch::WatchEvents;
use flux_files::{ContentKind, Entry, EntryKind};

use super::geometry::pointer_width;
use super::{Cmd, CmdSink, DRAWER_WIDTH_PX, Outcome};

mod tree;

pub(super) const MAX_FILTER_CHARS: usize = 64;
/// Caché acotada de directorios cargados bajo la raíz (incluida la raíz).
pub(super) const MAX_CACHED_DIRS: usize = 64;
/// Cota de archivos regulares que la búsqueda unificada de la paleta
/// reporta desde la caché de directorios.
pub const MAX_FILE_ITEMS: usize = 32;
/// Profundidad máxima del árbol: una fila puede tener depth ≤ 8; un
/// directorio en depth 8 no se expande.
pub(super) const MAX_TREE_DEPTH: usize = 8;

/// Estado de foco del cajón: cerrado, abierto sin foco (terminal enfocado) o
/// explícitamente enfocado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Closed,
    Open,
    Focused,
}

/// Estado del preview del cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewState {
    Idle,
    Loading,
    Binary,
    Symlink,
    /// Entrada de tipo no reconocido (fifo, socket, dispositivo o `d_type`
    /// desconocido sin resolver): no se previewa ni se abre.
    Unknown,
    Error(String),
    Ready {
        lines: Vec<String>,
        truncated: bool,
    },
}

/// Una fila del árbol visible: profundidad (la raíz es depth 0 y no se lista;
/// sus hijas son depth 1), ruta relativa a la raíz, clase y expansión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub rel_path: PathBuf,
    pub kind: EntryKind,
    pub expanded: bool,
}

impl Row {
    /// Nombre visible de la entrada (último componente de la ruta).
    pub fn name(&self) -> &OsStr {
        self.rel_path
            .file_name()
            .unwrap_or(self.rel_path.as_os_str())
    }
}

/// Modelo puro del cajón: foco, generación de raíz, árbol, cursor, scroll y
/// preview. Todo el I/O vive en el worker; aquí solo se encolan pedidos y se
/// aceptan resultados.
#[derive(Debug)]
pub struct Drawer {
    pub(super) focus: Focus,
    width_px: u32,
    filter_active: bool,
    filter: String,
    listing_revision: u64,
    generation: u64,
    root_path: Option<PathBuf>,
    pub(super) root_open: bool,
    root_requested: bool,
    /// Caché acotada de directorios cargados (raíz = ruta vacía).
    pub(super) cache: BTreeMap<PathBuf, Vec<Entry>>,
    /// Directorios expandidos (la raíz siempre está expandida y no se lista).
    pub(super) expanded: BTreeSet<PathBuf>,
    /// Filas derivadas del árbol en orden DFS determinista.
    pub(super) rows: Vec<Row>,
    truncated: bool,
    pub(super) cursor: usize,
    scroll: usize,
    pub(super) list_rows: usize,
    preview_scroll: usize,
    pub(super) preview: PreviewState,
    pub(super) preview_path: Option<PathBuf>,
    pub(super) preview_name: Option<String>,
    /// Estado Git pasivo de la raíz fijada (indicador, sin status/diff).
    git: GitState,
    pub(super) watch_id: Option<u64>,
    watch_failed: bool,
    next_id: u64,
    /// Escaneos lazy pendientes: id de pedido → directorio.
    pub(super) pending_scans: BTreeMap<u64, PathBuf>,
    pub(super) pending_preview: Option<u64>,
    pub(super) outbox: VecDeque<Cmd>,
}
impl Default for Drawer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drawer {
    pub fn new() -> Self {
        Self {
            focus: Focus::Closed,
            width_px: DRAWER_WIDTH_PX,
            filter_active: false,
            filter: String::new(),
            listing_revision: 0,
            generation: 0,
            root_path: None,
            root_open: false,
            root_requested: false,
            cache: BTreeMap::new(),
            expanded: BTreeSet::new(),
            rows: Vec::new(),
            truncated: false,
            cursor: 0,
            scroll: 0,
            list_rows: 1,
            preview_scroll: 0,
            preview: PreviewState::Idle,
            preview_path: None,
            preview_name: None,
            git: GitState::Absent,
            watch_id: None,
            watch_failed: false,
            next_id: 1,
            pending_scans: BTreeMap::new(),
            pending_preview: None,
            outbox: VecDeque::new(),
        }
    }

    pub fn focus_state(&self) -> Focus {
        self.focus
    }

    pub fn open(&self) -> bool {
        self.focus != Focus::Closed
    }

    pub fn width_px(&self) -> u32 {
        self.width_px
    }

    pub fn configure(&mut self, open: bool, width: u32) {
        self.width_px = width;
        match (self.focus, open) {
            (Focus::Closed, true) => {
                // Opening from configuration must not steal terminal focus.
                self.focus = Focus::Open;
                self.ensure_root();
            }
            (Focus::Open | Focus::Focused, false) => self.close(),
            _ => {}
        }
    }

    fn close(&mut self) {
        self.focus = Focus::Closed;
        self.invalidate_tree();
        self.outbox.push_back(Cmd::Close);
    }

    pub fn set_width_for_pointer(&mut self, workspace_width: u32, pointer_x: i32) -> bool {
        let width = pointer_width(workspace_width, pointer_x);
        let changed = self.width_px != width;
        self.width_px = width;
        changed
    }

    pub fn filter_active(&self) -> bool {
        self.filter_active
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn start_filter(&mut self) {
        self.filter_active = true;
    }

    pub fn clear_filter(&mut self) -> bool {
        let changed = self.filter_active || !self.filter.is_empty();
        self.filter_active = false;
        if !self.filter.is_empty() {
            self.filter.clear();
            self.reset_list_position();
        }
        changed
    }

    pub fn filter_push(&mut self, s: &str) -> bool {
        let remaining = MAX_FILTER_CHARS - self.filter.chars().count();
        if !self.filter_active
            || s.is_empty()
            || s.chars().take(remaining + 1).count() > remaining
            || s.chars().any(char::is_control)
        {
            return false;
        }
        self.filter.push_str(s);
        self.reset_list_position();
        true
    }

    pub fn filter_backspace(&mut self) -> bool {
        if self.filter.pop().is_none() {
            return false;
        }
        self.reset_list_position();
        true
    }

    /// Índices (en `rows`) de las filas que casan con el filtro rápido; en
    /// memoria pura, sin I/O nueva.
    pub fn visible_indices(&self) -> Vec<usize> {
        if self.filter.is_empty() {
            return (0..self.rows.len()).collect();
        }
        let query = self.filter.to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                row.name()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&query)
                    .then_some(index)
            })
            .collect()
    }

    pub fn visible_count(&self) -> usize {
        if self.filter.is_empty() {
            self.rows.len()
        } else {
            self.visible_indices().len()
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Índice en `rows` del cursor.
    fn cursor_index(&self) -> Option<usize> {
        if self.filter.is_empty() {
            Some(self.cursor)
        } else {
            self.visible_indices().get(self.cursor).copied()
        }
    }

    fn reset_list_position(&mut self) {
        self.cursor = 0;
        self.scroll = 0;
    }

    pub fn listing_revision(&self) -> u64 {
        self.listing_revision
    }

    /// Ctrl+Shift+F: cerrado→abierto y enfocado; abierto→enfocado; enfocado→
    /// cerrado. Devuelve si cambió el foco (invalida pegado).
    pub fn toggle(&mut self) -> bool {
        match self.focus {
            Focus::Closed => {
                self.focus = Focus::Focused;
                self.ensure_root();
                true
            }
            Focus::Open => {
                self.focus = Focus::Focused;
                true
            }
            Focus::Focused => {
                self.close();
                true
            }
        }
    }

    /// Escape: devuelve el foco al terminal si el cajón estaba enfocado.
    pub fn escape(&mut self) -> bool {
        if self.focus == Focus::Focused {
            self.focus = Focus::Open;
            true
        } else {
            false
        }
    }

    /// Clic en el cajón: lo enfoca (cambio de foco invalida pegado).
    pub fn focus_drawer(&mut self) -> bool {
        if self.focus != Focus::Focused {
            self.focus = Focus::Focused;
            true
        } else {
            false
        }
    }

    /// Clic en un panel: el cajón pierde el foco sin cerrarse.
    pub fn unfocus(&mut self) -> bool {
        if self.focus == Focus::Focused {
            self.focus = Focus::Open;
            true
        } else {
            false
        }
    }

    /// Cambio de panel/pestaña: nueva generación y raíz explícita del panel.
    /// La raíz NO se abre hasta activar el cajón; devuelve si cambió la raíz.
    pub fn on_panel_changed(&mut self, root: PathBuf) -> bool {
        if self.root_path.as_deref() == Some(root.as_path()) {
            return false;
        }
        self.root_path = Some(root);
        let must_close = self.outbox.iter().any(|cmd| matches!(cmd, Cmd::Close));
        self.invalidate_tree();
        if self.open() {
            self.ensure_root();
        } else if must_close {
            self.outbox.push_back(Cmd::Close);
        }
        true
    }

    fn invalidate_tree(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.root_open = false;
        self.root_requested = false;
        self.cache.clear();
        self.expanded.clear();
        self.rows.clear();
        self.truncated = false;
        self.clear_filter();
        self.reset_list_position();
        self.listing_revision = self.listing_revision.wrapping_add(1);
        self.reset_preview();
        self.git = GitState::Absent;
        self.watch_id = None;
        self.watch_failed = false;
        self.pending_scans.clear();
        self.outbox.clear();
    }

    fn reset_preview(&mut self) {
        self.preview_scroll = 0;
        self.pending_preview = None;
        self.preview = PreviewState::Idle;
        self.preview_path = None;
        self.preview_name = None;
    }

    /// Encola la apertura de la raíz solo con el cajón activo y la raíz aún
    /// no abierta (lazy: nunca se abre automáticamente al cambiar de panel).
    fn ensure_root(&mut self) {
        if self.focus == Focus::Closed || self.root_open || self.root_requested {
            return;
        }
        if let Some(root) = self.root_path.clone() {
            let generation = self.generation;
            self.root_requested = true;
            self.outbox.push_back(Cmd::OpenRoot {
                generation,
                path: root,
            });
        }
    }

    pub fn nav_up(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.follow_cursor();
        }
    }

    pub fn nav_down(&mut self) {
        if self.cursor + 1 < self.visible_count() {
            self.cursor += 1;
            self.follow_cursor();
        }
    }

    fn follow_cursor(&mut self) {
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        }
        let rows = self.list_rows.max(1);
        if self.scroll + rows - 1 < self.cursor {
            self.scroll = self.cursor + 1 - rows;
        }
    }

    /// Rueda sobre la lista: scroll en filas acotado al contenido.
    pub fn scroll_rows(&mut self, delta: i32) {
        let max = self.visible_count().saturating_sub(self.list_rows) as i32;
        self.scroll = (self.scroll as i32).saturating_add(delta).clamp(0, max) as usize;
    }

    /// Rueda sobre el preview: scroll de líneas acotado.
    pub fn scroll_preview(&mut self, delta: i32) {
        let lines = match &self.preview {
            PreviewState::Ready { lines, .. } => lines.len() as i32,
            _ => 0,
        };
        self.preview_scroll = (self.preview_scroll as i32)
            .saturating_add(delta)
            .clamp(0, lines.saturating_sub(1).max(0)) as usize;
    }

    pub fn set_list_rows(&mut self, rows: usize) {
        self.list_rows = rows.max(1);
        self.scroll = self
            .scroll
            .min(self.visible_count().saturating_sub(self.list_rows));
    }

    /// Enter/clic sobre la fila del cursor: un directorio se expande o
    /// colapsa, un archivo se previewa y el symlink muestra su estado sin
    /// abrirse.
    pub fn activate_cursor(&mut self) {
        if let Some(index) = self.cursor_index() {
            self.activate_row(index);
        }
    }

    /// Abre la raíz del panel activo de forma lazy para la paleta sin cambiar
    /// el foco visual del cajón (el panel no se pinta mientras esté cerrado).
    pub fn ensure_root_lazy(&mut self) {
        if self.root_open || self.root_requested {
            return;
        }
        if let Some(root) = self.root_path.clone() {
            self.root_requested = true;
            self.outbox.push_back(Cmd::OpenRoot {
                generation: self.generation,
                path: root,
            });
        }
    }

    /// Clic en una fila de la lista: mueve el cursor y activa esa fila.
    pub fn click_row(&mut self, row: usize) -> bool {
        if row >= self.visible_count() {
            return false;
        }
        self.cursor = row;
        self.follow_cursor();
        self.activate_cursor();
        true
    }

    fn queue_git(&mut self) {
        let generation = self.generation;
        self.outbox.retain(|cmd| !matches!(cmd, Cmd::Git { .. }));
        self.outbox.push_back(Cmd::Git { generation });
    }

    /// Refresh manual (Ctrl+Shift+R) con el cajón visible y la raíz vigente:
    /// reescanea la raíz y los directorios expandidos acotados, relée Git y
    /// rearma el watcher.
    pub fn refresh(&mut self) {
        if !self.open() {
            return;
        }
        if !self.root_open {
            self.ensure_root();
            return;
        }
        let dirs: Vec<PathBuf> = std::iter::once(PathBuf::new())
            .chain(self.expanded.iter().cloned())
            .take(MAX_CACHED_DIRS)
            .collect();
        for dir in dirs {
            self.queue_scan(dir);
        }
        self.queue_git();
        self.rearm_watch();
    }

    /// Escaneo lazy de un directorio relativo a la raíz; se descarta si ya
    /// hay uno pendiente o encolado para el mismo directorio (sin duplicados).
    fn queue_scan(&mut self, dir: PathBuf) {
        let pending = self.pending_scans.values().any(|d| d == &dir);
        let queued = self
            .outbox
            .iter()
            .any(|cmd| matches!(cmd, Cmd::Scan { dir: d, .. } if *d == dir));
        if pending || queued {
            return;
        }
        let generation = self.generation;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending_scans.insert(id, dir.clone());
        self.outbox.push_back(Cmd::Scan {
            generation,
            id,
            dir,
        });
    }

    fn rearm_watch(&mut self) {
        self.outbox.retain(|cmd| !matches!(cmd, Cmd::Watch { .. }));
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.watch_id = Some(id);
        self.watch_failed = false;
        self.outbox.push_back(Cmd::Watch {
            generation: self.generation,
            id,
            dir: PathBuf::new(),
        });
    }

    fn queue_preview(&mut self, path: &Path, name: &OsStr) {
        self.outbox
            .retain(|cmd| !matches!(cmd, Cmd::Preview { .. }));
        self.preview_scroll = 0;
        self.preview = PreviewState::Loading;
        self.preview_path = Some(path.to_path_buf());
        self.preview_name = Some(name.to_string_lossy().into_owned());
        let generation = self.generation;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending_preview = Some(id);
        self.outbox.push_back(Cmd::Preview {
            generation,
            id,
            path: path.to_path_buf(),
        });
    }

    /// Vacía la caja de salida con `try_send` contra el canal acotado: si el
    /// canal está lleno, los pedidos quedan encolados para reintentar (sin
    /// bloqueo y sin pérdida).
    pub fn pump(&mut self, sink: &mut CmdSink) {
        while let Some(cmd) = self.outbox.front() {
            if sink.try_send_cmd(cmd) {
                self.outbox.pop_front();
            } else {
                break;
            }
        }
    }

    /// Acepta un resultado: los tardíos (generación vieja o id que ya no está
    /// pendiente) se ignoran. Devuelve si fue aceptado.
    pub fn accept(&mut self, outcome: Outcome) -> bool {
        match outcome {
            Outcome::Root {
                generation,
                ok,
                message,
            } => self.accept_root(generation, ok, message),
            Outcome::Scan {
                generation,
                id,
                dir,
                entries,
                truncated,
            } => self.accept_scan(generation, id, dir, entries, truncated),
            Outcome::Preview {
                generation,
                id,
                path,
                kind,
                lines,
                truncated,
            } => self.accept_preview(generation, id, path, kind, lines, truncated),
            Outcome::Watch {
                generation,
                id,
                ok,
                events,
            } => self.accept_watch(generation, id, ok, events),
            Outcome::Git { generation, state } => self.accept_git(generation, state),
            Outcome::Error {
                generation,
                id,
                message,
            } => self.accept_error(generation, id, message),
        }
    }

    fn accept_root(&mut self, generation: u64, ok: bool, message: Option<String>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.root_requested = false;
        if ok {
            self.root_open = true;
            self.queue_scan(PathBuf::new());
            self.queue_git();
            self.rearm_watch();
        } else {
            self.preview =
                PreviewState::Error(message.unwrap_or_else(|| "raíz no disponible".into()));
        }
        true
    }

    fn accept_scan(
        &mut self,
        generation: u64,
        id: u64,
        dir: PathBuf,
        entries: Vec<Entry>,
        truncated: bool,
    ) -> bool {
        if generation != self.generation || !self.pending_scans.contains_key(&id) {
            return false;
        }
        self.pending_scans.remove(&id);
        self.cache_insert(dir, entries);
        self.truncated |= truncated;
        self.rebuild_rows();
        self.clamp_cursor();
        self.listing_revision = self.listing_revision.wrapping_add(1);
        true
    }

    fn accept_preview(
        &mut self,
        generation: u64,
        id: u64,
        path: PathBuf,
        kind: ContentKind,
        lines: Vec<String>,
        truncated: bool,
    ) -> bool {
        if generation != self.generation
            || self.pending_preview != Some(id)
            || self.preview_path.as_deref() != Some(path.as_path())
        {
            return false;
        }
        self.pending_preview = None;
        self.preview = match kind {
            ContentKind::Binary => PreviewState::Binary,
            ContentKind::Utf8 => PreviewState::Ready { lines, truncated },
        };
        true
    }

    fn accept_watch(&mut self, generation: u64, id: u64, ok: bool, events: WatchEvents) -> bool {
        if generation != self.generation || self.watch_id != Some(id) {
            return false;
        }
        self.watch_failed = !ok;
        if ok && (events.count > 0 || events.overflow || events.self_moved) {
            self.refresh();
        }
        true
    }

    fn accept_git(&mut self, generation: u64, state: GitState) -> bool {
        if generation != self.generation {
            return false;
        }
        self.git = state;
        true
    }

    fn accept_error(&mut self, generation: u64, id: Option<u64>, message: String) -> bool {
        if generation != self.generation {
            return false;
        }
        match id {
            None => {
                self.root_requested = false;
                self.preview = PreviewState::Error(message);
                true
            }
            Some(id) => {
                if self.pending_scans.remove(&id).is_some() {
                    self.preview = PreviewState::Error(message);
                    true
                } else if self.pending_preview == Some(id) {
                    self.pending_preview = None;
                    self.preview = PreviewState::Error(message);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Texto del preview listo para copiar: acotado a `MAX_PREVIEW_BYTES`
    /// (64 KiB) en un límite de carácter válido. `None` si no hay preview
    /// textual visible.
    pub fn preview_copy_text(&self) -> Option<String> {
        let PreviewState::Ready { lines, .. } = &self.preview else {
            return None;
        };
        let mut text = lines.join("\n");
        if text.len() > flux_files::MAX_PREVIEW_BYTES {
            let mut cut = flux_files::MAX_PREVIEW_BYTES;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        Some(text)
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }
    pub fn preview_scroll(&self) -> usize {
        self.preview_scroll
    }
    pub fn preview(&self) -> &PreviewState {
        &self.preview
    }
    pub fn preview_name(&self) -> Option<&str> {
        self.preview_name.as_deref()
    }
    pub fn preview_path(&self) -> Option<&Path> {
        self.preview_path.as_deref()
    }
    pub fn git(&self) -> &GitState {
        &self.git
    }
    /// Nombre del directorio raíz (para la fila de proyecto).
    pub fn root_name(&self) -> Option<&OsStr> {
        self.root_path
            .as_deref()
            .map(|path| path.file_name().unwrap_or(path.as_os_str()))
    }
    pub fn truncated(&self) -> bool {
        self.truncated
    }
    pub fn watch_failed(&self) -> bool {
        self.watch_failed
    }
    #[cfg(test)]
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Vigencia del foco para las teclas crudas: con el cajón explícitamente
/// enfocado, el texto y el pegado NO caen a la PTY (los gestos de app se
/// consumen antes); sin él, van al terminal.
pub fn raw_to_terminal(focus: Focus) -> bool {
    focus != Focus::Focused
}
