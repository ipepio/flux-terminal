use std::path::PathBuf;

use flux_files::{Entry, EntryKind};

use crate::drawer::{Drawer, Focus, Row};

pub(super) fn entry(name: &str, kind: EntryKind) -> Entry {
    Entry {
        name: std::ffi::OsString::from(name),
        kind,
    }
}

pub(super) fn row(depth: usize, rel: &str, kind: EntryKind, expanded: bool) -> Row {
    Row {
        depth,
        rel_path: PathBuf::from(rel),
        kind,
        expanded,
    }
}

/// Cajón con raíz abierta y filas fijas (sin worker) para pruebas puras.
pub(super) fn drawer_with(rows: Vec<Row>) -> Drawer {
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.focus = Focus::Focused;
    drawer.root_open = true;
    drawer.rows = rows;
    drawer.outbox.clear();
    drawer
}

/// Cajón con raíz abierta y caché sembrada (el árbol se reconstruye).
pub(super) fn drawer_with_cache(root_entries: Vec<Entry>) -> Drawer {
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.focus = Focus::Focused;
    drawer.root_open = true;
    drawer.cache.insert(PathBuf::new(), root_entries);
    drawer.rebuild_rows();
    drawer.outbox.clear();
    drawer
}

pub(super) fn shape(drawer: &Drawer) -> Vec<(usize, String, EntryKind)> {
    drawer
        .rows()
        .iter()
        .map(|row| {
            (
                row.depth,
                row.rel_path.to_string_lossy().into_owned(),
                row.kind,
            )
        })
        .collect()
}
