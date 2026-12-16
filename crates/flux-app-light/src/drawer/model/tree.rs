//! Lógica pura del árbol perezoso del cajón: caché acotada de directorios,
//! expansión/colapso, filas DFS y navegación por filas.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use flux_files::{Entry, EntryKind};

use super::{Drawer, Focus, MAX_CACHED_DIRS, MAX_FILE_ITEMS, MAX_TREE_DEPTH, PreviewState, Row};

impl Drawer {
    /// Fila bajo el cursor (espacio de filas visibles si hay filtro).
    fn cursor_row(&self) -> Option<&Row> {
        let index = self.cursor_index()?;
        self.rows.get(index)
    }

    /// ArrowRight sobre una carpeta: la expande (lazy) o, si ya está
    /// expandida, baja al primer hijo. Sobre otros tipos no hace nada.
    pub fn nav_right(&mut self) {
        let Some(row) = self.cursor_row() else {
            return;
        };
        if row.kind != EntryKind::Directory {
            return;
        }
        let depth = row.depth;
        if !row.expanded {
            let dir = row.rel_path.clone();
            self.expand_dir(&dir);
            return;
        }
        // Expandido: al primer hijo si la fila siguiente es más profunda.
        let index = self.cursor_index().unwrap_or(0);
        if let Some(next) = self.rows.get(index + 1)
            && next.depth > depth
        {
            self.cursor = self
                .cursor_in_rowspace(index + 1)
                .min(self.visible_count().saturating_sub(1));
            self.follow_cursor();
        }
    }

    /// Cursor en el espacio de filas visibles para un índice de `rows`.
    fn cursor_in_rowspace(&self, row_index: usize) -> usize {
        if self.filter.is_empty() {
            row_index
        } else {
            self.visible_indices()
                .iter()
                .position(|&i| i == row_index)
                .unwrap_or(0)
        }
    }

    /// ArrowLeft/Backspace: una carpeta expandida se colapsa; un archivo o
    /// carpeta cerrada sube el cursor a su padre directo. La raíz (depth 1)
    /// nunca se sale.
    pub fn nav_parent(&mut self) {
        let Some(index) = self.cursor_index() else {
            return;
        };
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let depth = row.depth;
        if row.kind == EntryKind::Directory && row.expanded {
            let dir = row.rel_path.clone();
            self.collapse_dir(&dir);
            return;
        }
        if depth <= 1 {
            return;
        }
        // Padre directo: la primera fila anterior con menor profundidad (el
        // orden DFS garantiza que es el ancestro inmediato).
        let mut target = index.saturating_sub(1);
        while target > 0 && self.rows[target].depth >= depth {
            target -= 1;
        }
        if self.rows[target].depth < depth {
            self.cursor = self.cursor_in_rowspace(target);
            self.follow_cursor();
        }
    }

    /// Archivos regulares conocidos en la caché de directorios del árbol, en
    /// orden determinista (léxico por ruta relativa) y con sus rutas limpias
    /// (`src/main.rs`, `Cargo.toml`); solo `EntryKind::File`, con tope de
    /// [`MAX_FILE_ITEMS`]. Lo consume la búsqueda unificada de la paleta.
    pub fn loaded_files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self
            .cache
            .iter()
            .flat_map(|(dir, entries)| {
                entries
                    .iter()
                    .filter(|entry| entry.kind == EntryKind::File)
                    .map(move |entry| dir.join(&entry.name))
            })
            .filter(|path| {
                !path.as_os_str().is_empty()
                    && path
                        .components()
                        .all(|component| matches!(component, Component::Normal(_)))
            })
            .collect();
        files.sort_by(|a, b| {
            a.as_os_str()
                .as_encoded_bytes()
                .cmp(b.as_os_str().as_encoded_bytes())
        });
        files.truncate(MAX_FILE_ITEMS);
        files
    }

    /// Abre un archivo del workspace por ruta relativa confinada (paleta):
    /// abre el cajón si estaba cerrado, expande los directorios padres en
    /// `expanded`, reconstruye filas, mueve el cursor al archivo y dispara su
    /// preview confinado. Rechaza rutas absolutas, vacías o con componentes
    /// no normales (`..`, `.`) y archivos que no sean regulares conocidos.
    pub fn open_file_by_path(&mut self, rel_path: &Path) -> bool {
        let components: Vec<Component> = rel_path.components().collect();
        if components.is_empty()
            || components.len() > MAX_TREE_DEPTH
            || !components
                .iter()
                .all(|component| matches!(component, Component::Normal(_)))
        {
            return false;
        }
        if self.focus == Focus::Closed {
            self.focus = Focus::Focused;
        }
        self.ensure_root();
        self.clear_filter();
        // Expande cada directorio padre (el último es el del archivo).
        let mut dir = PathBuf::new();
        for component in &components[..components.len() - 1] {
            dir.push(component.as_os_str());
            self.expand_dir(&dir);
        }
        self.rebuild_rows();
        let Some(index) = self
            .rows
            .iter()
            .position(|row| row.rel_path == rel_path && row.kind == EntryKind::File)
        else {
            return false;
        };
        self.cursor = index;
        self.follow_cursor();
        let name = self.rows[index].name().to_owned();
        self.queue_preview(rel_path, &name);
        true
    }

    pub(super) fn activate_row(&mut self, index: usize) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let kind = row.kind;
        let rel = row.rel_path.clone();
        let name = row.name().to_owned();
        let expanded = row.expanded;
        match kind {
            EntryKind::Symlink => {
                self.preview = PreviewState::Symlink;
                self.preview_path = Some(rel);
                self.preview_name = None;
            }
            // O_UNKNOWN u otro tipo no regular: nunca se trata como archivo
            // seguro; no se encola ningún pedido.
            EntryKind::Other => {
                self.preview = PreviewState::Unknown;
                self.preview_path = Some(rel);
                self.preview_name = None;
            }
            EntryKind::Directory => {
                if expanded {
                    self.collapse_dir(&rel);
                } else {
                    self.expand_dir(&rel);
                }
            }
            EntryKind::File => self.queue_preview(&rel, &name),
        }
    }

    /// Marca un directorio como expandido; si sus hijos no están en caché
    /// encola un `Scan` lazy (sin bloquear la UI). La profundidad máxima
    /// acota la expansión.
    fn expand_dir(&mut self, dir: &Path) {
        if dir.components().count() >= MAX_TREE_DEPTH {
            return;
        }
        self.expanded.insert(dir.to_path_buf());
        if !self.cache.contains_key(dir) {
            self.queue_scan(dir.to_path_buf());
        }
        // La estructura cambia: el filtro sobre filas viejas queda obsoleto
        // y el preview del archivo anterior deja de tener contexto.
        self.reset_preview();
        self.clear_filter();
        self.rebuild_rows();
        self.clamp_cursor();
        self.listing_revision = self.listing_revision.wrapping_add(1);
    }

    fn collapse_dir(&mut self, dir: &Path) {
        if self.expanded.remove(dir) {
            self.rebuild_rows();
            self.clamp_cursor();
            self.listing_revision = self.listing_revision.wrapping_add(1);
        }
    }

    /// Reconstruye las filas visibles del árbol en orden DFS determinista.
    pub(in crate::drawer) fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        walk_rows(&self.cache, &self.expanded, Path::new(""), 0, &mut rows);
        self.rows = rows;
    }

    pub(super) fn clamp_cursor(&mut self) {
        let visible = self.visible_count();
        self.cursor = self.cursor.min(visible.saturating_sub(1));
        self.scroll = self.scroll.min(visible.saturating_sub(self.list_rows));
    }

    /// Inserta un directorio en la caché y la mantiene acotada: se desalojan
    /// primero los directorios no expandidos (más profundos primero) y, si
    /// todos lo están, se colapsa y desaloja el más profundo.
    pub(super) fn cache_insert(&mut self, dir: PathBuf, entries: Vec<Entry>) {
        self.cache.insert(dir, entries);
        while self.cache.len() > MAX_CACHED_DIRS {
            let victim = self
                .cache
                .keys()
                .filter(|key| !key.as_os_str().is_empty() && !self.expanded.contains(*key))
                .max_by(|a, b| eviction_key(a).cmp(&eviction_key(b)))
                .or_else(|| {
                    self.cache
                        .keys()
                        .filter(|key| !key.as_os_str().is_empty() && self.expanded.contains(*key))
                        .max_by(|a, b| eviction_key(a).cmp(&eviction_key(b)))
                });
            let Some(victim) = victim else {
                break;
            };
            let victim = victim.to_path_buf();
            self.expanded.remove(&victim);
            self.cache.remove(&victim);
        }
    }
}

/// Clave determinista de desalojo: profundidad primero, luego orden léxico.
fn eviction_key(path: &Path) -> (usize, Vec<u8>) {
    (
        path.components().count(),
        path.as_os_str().as_encoded_bytes().to_vec(),
    )
}

/// DFS determinista del árbol: las entradas de cada directorio vienen
/// ordenadas por nombre (las entrega el worker) y solo se desciende en
/// directorios expandidos con caché.
fn walk_rows(
    cache: &BTreeMap<PathBuf, Vec<Entry>>,
    expanded: &BTreeSet<PathBuf>,
    dir: &Path,
    depth: usize,
    rows: &mut Vec<Row>,
) {
    if depth >= MAX_TREE_DEPTH {
        return;
    }
    let Some(entries) = cache.get(dir) else {
        return;
    };
    for entry in entries {
        let rel = dir.join(&entry.name);
        let is_expanded = entry.kind == EntryKind::Directory && expanded.contains(&rel);
        rows.push(Row {
            depth: depth + 1,
            rel_path: rel.clone(),
            kind: entry.kind,
            expanded: is_expanded,
        });
        if is_expanded {
            walk_rows(cache, expanded, &rel, depth + 1, rows);
        }
    }
}
