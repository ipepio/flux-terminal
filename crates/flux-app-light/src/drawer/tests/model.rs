use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;

use flux_files::{ContentKind, Entry, EntryKind};

use super::support::*;
use crate::drawer::model::{MAX_CACHED_DIRS, MAX_FILTER_CHARS, MAX_TREE_DEPTH};
use crate::drawer::{
    Cmd, CmdSink, Drawer, Focus, MAX_FILE_ITEMS, Outcome, PreviewState, raw_to_terminal,
};

/// La caché de directorios está acotada: expandir más directorios de los
/// permitidos desaloja (y colapsa) los más profundos, sin duplicados ni
/// fugas.
#[test]
fn cache_acotada_sin_fugas() {
    let mut drawer = drawer_with_cache(
        (0..70)
            .map(|index| entry(&format!("d{index:02}"), EntryKind::Directory))
            .collect(),
    );
    for index in 0..70 {
        drawer.cursor = index;
        drawer.activate_cursor();
    }
    // Drena todos los scans pendientes con resultados sintéticos.
    while let Some((&id, _)) = drawer.pending_scans.iter().next() {
        let dir = drawer.pending_scans[&id].clone();
        assert!(drawer.accept(Outcome::Scan {
            generation: drawer.generation(),
            id,
            dir,
            entries: vec![entry("x.txt", EntryKind::File)],
            truncated: false,
        }));
    }
    assert!(
        drawer.cache.len() <= MAX_CACHED_DIRS,
        "caché sin acotar: {}",
        drawer.cache.len()
    );
    assert!(drawer.rows().iter().all(|row| row.depth <= MAX_TREE_DEPTH));
    // Sin duplicados: cada ruta aparece una sola vez.
    let mut paths: Vec<_> = drawer.rows().iter().map(|row| &row.rel_path).collect();
    paths.sort();
    let total = paths.len();
    paths.dedup();
    assert_eq!(paths.len(), total);
}

/// Ruta de la carpeta del nivel `level` en la cadena de profundidad.
fn chain_dir(level: usize) -> PathBuf {
    let mut dir = PathBuf::new();
    for n in 1..=level {
        dir = dir.join(format!("d{n}"));
    }
    dir
}

/// El ciclo de foco de Ctrl+Shift+F: cerrado→enfocado→cerrado; Escape
/// devuelve el foco al terminal.
#[test]
fn ciclo_de_foco_del_drawer() {
    let mut drawer = Drawer::new();
    assert_eq!(drawer.focus_state(), Focus::Closed);
    assert!(drawer.toggle());
    assert_eq!(drawer.focus_state(), Focus::Focused);
    assert!(drawer.toggle());
    assert_eq!(drawer.focus_state(), Focus::Closed);
    drawer.toggle();
    assert_eq!(drawer.focus_state(), Focus::Focused);
    assert!(drawer.escape());
    assert_eq!(drawer.focus_state(), Focus::Open);
    assert!(!drawer.escape());
    // Clic en panel: sin foco pero abierto.
    assert!(!drawer.unfocus());
    assert_eq!(drawer.focus_state(), Focus::Open);
}

#[test]
fn configure_abre_sin_robar_foco_y_cierra_limpiando() {
    let mut drawer = Drawer::new();
    assert!(drawer.on_panel_changed(PathBuf::from("/raiz")));
    drawer.outbox.clear();
    drawer.configure(true, 420);
    assert_eq!(drawer.focus_state(), Focus::Open);
    assert_eq!(drawer.width_px(), 420);
    assert!(matches!(
        drawer.outbox.front(),
        Some(Cmd::OpenRoot { generation: 1, path }) if path == Path::new("/raiz")
    ));

    // Abierto sin foco: reconfigurar no roba foco ni duplica la raíz.
    drawer.outbox.clear();
    drawer.configure(true, 300);
    assert_eq!(drawer.focus_state(), Focus::Open);
    assert_eq!(drawer.width_px(), 300);
    assert!(drawer.outbox.is_empty());

    // Enfocado: reconfigurar abierto conserva foco y generación.
    assert!(drawer.toggle());
    assert_eq!(drawer.focus_state(), Focus::Focused);
    let generation = drawer.generation();
    drawer.configure(true, 360);
    assert_eq!(drawer.focus_state(), Focus::Focused);
    assert_eq!(drawer.generation(), generation);
    assert!(drawer.outbox.is_empty());

    // Cerrar invalida árbol/preview y pide Close.
    drawer.preview_name = Some("x".into());
    drawer.configure(false, 250);
    assert_eq!(drawer.focus_state(), Focus::Closed);
    assert_eq!(drawer.width_px(), 250);
    assert!(drawer.generation() > generation);
    assert_eq!(drawer.preview_name(), None);
    assert!(matches!(drawer.outbox.front(), Some(Cmd::Close)));
}

#[test]
fn ensure_root_lazy_abre_la_raiz_sin_cambiar_el_foco() {
    let (ctx_tx, crx) = sync_channel::<Cmd>(8);
    let (_, wake) = UnixStream::pair().unwrap();
    let mut ctx = CmdSink { tx: ctx_tx, wake };
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.ensure_root_lazy();
    drawer.pump(&mut ctx);
    match crx.try_recv() {
        Ok(Cmd::OpenRoot { path, .. }) => assert_eq!(path, PathBuf::from("/raiz")),
        other => panic!("esperado OpenRoot, recibido: {other:?}"),
    }
    // El cajón sigue cerrado: el panel visual no se abre.
    assert_eq!(drawer.focus_state(), Focus::Closed);
    // Idempotente: no duplica el pedido mientras la raíz está pendiente.
    drawer.ensure_root_lazy();
    drawer.pump(&mut ctx);
    assert!(crx.try_recv().is_err());
}

/// Expandir una carpeta limpia el filtro rápido (las filas viejas ya no
/// aplican).
#[test]
fn expanding_directory_clears_quick_filter() {
    let mut drawer = drawer_with(vec![row(1, "child", EntryKind::Directory, false)]);
    drawer.start_filter();
    assert!(drawer.filter_push("chi"));
    drawer.activate_cursor();
    assert!(drawer.expanded.contains(Path::new("child")));
    assert!(!drawer.filter_active());
    assert!(drawer.filter().is_empty());
}

/// Expansión y colapso multinivel perezosos: orden DFS con `depth`, scan
/// lazy sin hijos en caché, colapso con ArrowLeft y subida al padre con
/// Backspace sobre un archivo.
#[test]
fn expansion_colapso_multinivel_lazy() {
    let mut drawer = drawer_with_cache(vec![
        entry("src", EntryKind::Directory),
        entry("a.txt", EntryKind::File),
    ]);
    assert_eq!(
        shape(&drawer),
        vec![
            (1, "src".to_string(), EntryKind::Directory),
            (1, "a.txt".to_string(), EntryKind::File),
        ]
    );

    // Expandir `src`: se marca expandido y se encola un Scan lazy (los
    // hijos aún no están en caché, las filas no cambian).
    drawer.cursor = 0;
    drawer.activate_cursor();
    assert!(drawer.expanded.contains(Path::new("src")));
    assert_eq!(drawer.rows().len(), 2, "lazy: sin hijos aún");
    let (id, generation) = (
        *drawer.pending_scans.iter().next().unwrap().0,
        drawer.generation(),
    );
    assert!(
        drawer
            .outbox
            .iter()
            .any(|cmd| matches!(cmd, Cmd::Scan { dir, .. } if *dir == Path::new("src")))
    );

    // Llega el escaneo: filas en orden DFS con depth correcto.
    assert!(drawer.accept(Outcome::Scan {
        generation,
        id,
        dir: PathBuf::from("src"),
        entries: vec![
            entry("main.rs", EntryKind::File),
            entry("sub", EntryKind::Directory),
        ],
        truncated: false,
    }));
    assert_eq!(
        shape(&drawer),
        vec![
            (1, "src".to_string(), EntryKind::Directory),
            (2, "src/main.rs".to_string(), EntryKind::File),
            (2, "src/sub".to_string(), EntryKind::Directory),
            (1, "a.txt".to_string(), EntryKind::File),
        ]
    );

    // Segundo nivel: expandir `src/sub` (depth 2).
    drawer.cursor = 2;
    drawer.activate_cursor();
    let (id, generation) = (
        *drawer.pending_scans.iter().next().unwrap().0,
        drawer.generation(),
    );
    assert!(drawer.accept(Outcome::Scan {
        generation,
        id,
        dir: PathBuf::from("src/sub"),
        entries: vec![entry("b.rs", EntryKind::File)],
        truncated: false,
    }));
    assert_eq!(
        shape(&drawer),
        vec![
            (1, "src".to_string(), EntryKind::Directory),
            (2, "src/main.rs".to_string(), EntryKind::File),
            (2, "src/sub".to_string(), EntryKind::Directory),
            (3, "src/sub/b.rs".to_string(), EntryKind::File),
            (1, "a.txt".to_string(), EntryKind::File),
        ]
    );

    // ArrowLeft sobre `src` expandida: colapsa todo el subárbol.
    drawer.cursor = 0;
    drawer.nav_parent();
    assert!(!drawer.expanded.contains(Path::new("src")));
    assert_eq!(drawer.rows().len(), 2);

    // Backspace sobre `a.txt` (depth 1): la raíz no se sale.
    drawer.cursor = 1;
    drawer.nav_parent();
    assert_eq!(drawer.cursor(), 1);

    // Volver a expandir `src` (caché caliente: sin Scan nuevo) y subir
    // del archivo `main.rs` a su padre `src`.
    drawer.cursor = 0;
    drawer.activate_cursor();
    assert!(
        drawer.pending_scans.is_empty(),
        "caché caliente no debe re-escanear"
    );
    assert_eq!(drawer.rows().len(), 5);
    drawer.cursor = 1; // src/main.rs, depth 2
    drawer.nav_parent();
    assert_eq!(drawer.cursor(), 0, "el cursor sube al padre directo");

    // ArrowLeft sobre una carpeta cerrada: sube al padre (raíz = no-op).
    drawer.cursor = 4; // a.txt, depth 1
    drawer.nav_parent();
    assert_eq!(drawer.cursor(), 4);

    // ArrowRight sobre `src` expandida: baja al primer hijo.
    drawer.cursor = 0;
    drawer.nav_right();
    assert_eq!(drawer.cursor(), 1);
}

/// Enter/clic: directorio expande (nuevo scan lazy), archivo previewa y
/// symlink muestra estado sin abrir.
#[test]
fn expansion_preview_symlink_y_colapso() {
    let mut drawer = drawer_with_cache(vec![
        entry("dir", EntryKind::Directory),
        entry("link", EntryKind::Symlink),
        entry("f.txt", EntryKind::File),
    ]);
    drawer.cursor = 0;
    drawer.activate_cursor();
    assert!(drawer.expanded.contains(Path::new("dir")));
    assert!(
        drawer
            .outbox
            .iter()
            .any(|cmd| matches!(cmd, Cmd::Scan { dir, .. } if *dir == Path::new("dir")))
    );
    // El descenso limpó las filas hijas: simula la respuesta del scan.
    let id = *drawer.pending_scans.iter().next().unwrap().0;
    assert!(drawer.accept(Outcome::Scan {
        generation: drawer.generation(),
        id,
        dir: PathBuf::from("dir"),
        entries: vec![entry("f.txt", EntryKind::File)],
        truncated: false,
    }));
    // Archivo: preview con ruta relativa a la raíz.
    drawer.cursor = 1; // dir/f.txt
    drawer.activate_cursor();
    assert!(matches!(drawer.preview(), PreviewState::Loading));
    assert!(
        drawer
            .outbox
            .iter()
            .any(|cmd| matches!(cmd, Cmd::Preview { path, .. } if path == Path::new("dir/f.txt")))
    );
    // Symlink: estado sin pedidos.
    drawer.cursor = 2; // link
    drawer.outbox.clear();
    drawer.activate_cursor();
    assert_eq!(drawer.preview(), &PreviewState::Symlink);
    assert!(drawer.outbox.is_empty());
    // Enter sobre la carpeta expandida: colapsa.
    drawer.cursor = 0;
    drawer.activate_cursor();
    assert!(!drawer.expanded.contains(Path::new("dir")));
}

#[test]
fn filtro_tope_exacto_y_backspace_sin_texto() {
    let mut drawer = Drawer::new();
    assert!(!drawer.filter_push("a"));
    drawer.start_filter();
    assert!(!drawer.filter_backspace());
    assert!(!drawer.filter_push(""));
    assert!(!drawer.filter_push("\t"));
    assert!(drawer.filter_push(&"a".repeat(MAX_FILTER_CHARS - 1)));
    assert!(!drawer.filter_push("bb"));
    assert_eq!(drawer.filter().chars().count(), MAX_FILTER_CHARS - 1);
    assert!(drawer.filter_push("b"));
    assert_eq!(drawer.filter().chars().count(), MAX_FILTER_CHARS);
    assert!(!drawer.filter_push("c"));
    assert!(drawer.filter_backspace());
    assert_eq!(drawer.filter().chars().count(), MAX_FILTER_CHARS - 1);
    assert!(drawer.clear_filter());
    assert!(!drawer.filter_active());
    assert_eq!(drawer.filter(), "");
    assert!(!drawer.clear_filter());
}

/// Cambiar de panel avanza la generación y descarta resultados tardíos;
/// la raíz no se abre hasta activar el cajón.
#[test]
fn generacion_y_tardios() {
    let mut drawer = Drawer::new();
    assert!(drawer.on_panel_changed(PathBuf::from("/panel-a")));
    assert_eq!(drawer.generation(), 1);
    // Cerrado: ningún pedido de raíz (lazy).
    assert!(drawer.outbox.is_empty());
    assert!(drawer.accept(Outcome::Root {
        generation: 1,
        ok: true,
        message: None,
    }));
    // Cambio de panel: nueva generación; el resultado de la vieja se
    // ignora.
    assert!(drawer.on_panel_changed(PathBuf::from("/panel-b")));
    assert_eq!(drawer.generation(), 2);
    assert!(!drawer.accept(Outcome::Root {
        generation: 1,
        ok: true,
        message: None,
    }));
    assert!(!drawer.accept(Outcome::Scan {
        generation: 1,
        id: 1,
        dir: PathBuf::new(),
        entries: vec![entry("tardio", EntryKind::File)],
        truncated: false,
    }));
    // Al activar, la raíz de la generación vigente se encola.
    drawer.toggle();
    assert!(
        drawer
            .outbox
            .iter()
            .any(|cmd| matches!(cmd, Cmd::OpenRoot { generation: 2, .. }))
    );
}

#[test]
fn ids_de_pedido_viejos_se_ignoran() {
    let mut drawer = drawer_with(vec![row(1, "a.txt", EntryKind::File, false)]);
    drawer.activate_cursor(); // preview id pendiente
    let pending = drawer.pending_preview.expect("preview pendiente");
    assert!(drawer.accept(Outcome::Preview {
        generation: drawer.generation(),
        id: pending,
        path: PathBuf::from("a.txt"),
        kind: ContentKind::Utf8,
        lines: vec!["hola".into()],
        truncated: false,
    }));
    assert_eq!(
        drawer.preview(),
        &PreviewState::Ready {
            lines: vec!["hola".into()],
            truncated: false
        }
    );
    // Repetición del mismo id: ignorada.
    assert!(!drawer.accept(Outcome::Preview {
        generation: drawer.generation(),
        id: pending,
        path: PathBuf::from("a.txt"),
        kind: ContentKind::Binary,
        lines: vec![],
        truncated: false,
    }));
}

#[test]
fn loaded_files_orden_determinista_solo_regulares_y_cota() {
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.focus = Focus::Focused;
    drawer.root_open = true;
    drawer.cache.insert(
        PathBuf::new(),
        vec![
            entry("zeta.txt", EntryKind::File),
            entry("src", EntryKind::Directory),
            entry("alpha.rs", EntryKind::File),
            entry("link", EntryKind::Symlink),
            entry("fifo", EntryKind::Other),
        ],
    );
    drawer.cache.insert(
        PathBuf::from("src"),
        vec![
            entry("main.rs", EntryKind::File),
            entry("nested", EntryKind::Directory),
        ],
    );
    // El directorio no está expandido: sus archivos igualmente se reportan.
    let files = drawer.loaded_files();
    assert_eq!(
        files,
        vec![
            PathBuf::from("alpha.rs"),
            PathBuf::from("src/main.rs"),
            PathBuf::from("zeta.txt"),
        ]
    );
    // Determinista: misma caché, mismo orden.
    assert_eq!(drawer.loaded_files(), files);
    // Cota máxima: solo archivos regulares.
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.focus = Focus::Focused;
    drawer.root_open = true;
    let entries: Vec<Entry> = (0..(MAX_FILE_ITEMS + 8))
        .map(|index| entry(&format!("file-{index:03}.rs"), EntryKind::File))
        .collect();
    drawer.cache.insert(PathBuf::new(), entries);
    assert_eq!(drawer.loaded_files().len(), MAX_FILE_ITEMS);
}

/// El nombre del preview sigue a los pedidos y se limpia al colapsar o
/// cambiar de raíz.
#[test]
fn nombre_del_preview_sigue_los_pedidos_y_se_limpia_al_navegar() {
    let mut drawer = drawer_with(vec![
        row(1, "main.rs", EntryKind::File, false),
        row(1, "README.md", EntryKind::File, false),
        row(1, "src", EntryKind::Directory, false),
    ]);
    assert_eq!(drawer.preview_name(), None);
    assert!(drawer.click_row(0));
    assert_eq!(drawer.preview_name(), Some("main.rs"));
    assert!(drawer.click_row(1));
    assert_eq!(drawer.preview_name(), Some("README.md"));
    assert!(drawer.accept(Outcome::Preview {
        generation: drawer.generation(),
        id: drawer.pending_preview.expect("preview pendiente"),
        path: PathBuf::from("README.md"),
        kind: ContentKind::Utf8,
        lines: vec!["# Flux".into()],
        truncated: false,
    }));
    assert_eq!(drawer.preview_name(), Some("README.md"));
    assert!(drawer.click_row(2));
    assert_eq!(drawer.preview(), &PreviewState::Idle);
    assert_eq!(drawer.preview_name(), None);
    assert!(drawer.expanded.contains(Path::new("src")));

    drawer.rows = vec![row(2, "src/lib.rs", EntryKind::File, false)];
    assert!(drawer.click_row(0));
    assert_eq!(drawer.preview_name(), Some("lib.rs"));
    assert!(drawer.on_panel_changed(PathBuf::from("/otra-raiz")));
    assert_eq!(drawer.preview_name(), None);
}

#[test]
fn open_file_by_path_abre_el_cajon_cerrado() {
    let mut drawer = drawer_with_cache(vec![entry("main.rs", EntryKind::File)]);
    drawer.focus = Focus::Closed;
    drawer.rebuild_rows();
    drawer.outbox.clear();
    assert!(drawer.open_file_by_path(Path::new("main.rs")));
    assert_ne!(drawer.focus_state(), Focus::Closed);
    assert!(
        drawer
            .outbox
            .iter()
            .any(|cmd| matches!(cmd, Cmd::Preview { .. }))
    );
}

#[test]
fn open_file_by_path_expande_ancestros_y_dispara_preview() {
    let mut drawer = drawer_with_cache(vec![
        entry("Cargo.toml", EntryKind::File),
        entry("src", EntryKind::Directory),
    ]);
    drawer.cache.insert(
        PathBuf::from("src"),
        vec![
            entry("main.rs", EntryKind::File),
            entry("lib.rs", EntryKind::File),
        ],
    );
    drawer.outbox.clear();
    // Archivo de la raíz: cursor al fila y preview encolado.
    assert!(drawer.open_file_by_path(Path::new("Cargo.toml")));
    assert_eq!(drawer.cursor, 0);
    assert!(matches!(drawer.preview, PreviewState::Loading));
    assert!(drawer.outbox.iter().any(|cmd| matches!(
        cmd,
        Cmd::Preview { path, .. } if path == Path::new("Cargo.toml")
    )));
    drawer.outbox.clear();
    // Archivo anidado: expande los padres, reconstruye y mueve el cursor.
    assert!(drawer.open_file_by_path(Path::new("src/main.rs")));
    assert!(drawer.expanded.contains(Path::new("src")));
    let index = drawer
        .rows
        .iter()
        .position(|row| row.rel_path == Path::new("src/main.rs"))
        .expect("la fila del archivo debe existir tras expandir");
    assert_eq!(drawer.cursor, index);
    assert!(drawer.outbox.iter().any(|cmd| matches!(
        cmd,
        Cmd::Preview { path, .. } if path == Path::new("src/main.rs")
    )));
    assert_eq!(
        drawer.preview_name(),
        Some("main.rs"),
        "el preview lleva el nombre del archivo pedido"
    );
}

#[test]
fn open_file_by_path_rechaza_rutas_no_confiables() {
    let mut drawer = drawer_with_cache(vec![
        entry("main.rs", EntryKind::File),
        entry("link", EntryKind::Symlink),
    ]);
    drawer.outbox.clear();
    assert!(!drawer.open_file_by_path(Path::new("")));
    assert!(!drawer.open_file_by_path(Path::new("/etc/passwd")));
    assert!(!drawer.open_file_by_path(Path::new("../secreto.txt")));
    assert!(!drawer.open_file_by_path(Path::new("./main.rs")));
    assert!(!drawer.open_file_by_path(Path::new("desconocido.rs")));
    // Los symlinks nunca se abren como archivo regular.
    assert!(!drawer.open_file_by_path(Path::new("link")));
    assert!(drawer.outbox.is_empty());
}

/// Ids de pedido: un scan/preview con id viejo o ajeno se ignora.
#[test]
fn pedidos_pendientes_del_preview_no_crecen_sin_limite() {
    let mut drawer = drawer_with(vec![row(1, "file", EntryKind::File, false)]);
    for _ in 0..100 {
        drawer.activate_cursor();
    }
    assert_eq!(drawer.outbox.len(), 1);
}

/// La copia del preview está acotada a 64 KiB en un límite de carácter;
/// sin preview textual no hay nada que copiar.
#[test]
fn preview_copy_acotada() {
    let mut drawer = drawer_with(vec![]);
    drawer.preview = PreviewState::Ready {
        lines: (0..100).map(|_| "x".repeat(1000)).collect(),
        truncated: true,
    };
    let text = drawer.preview_copy_text().expect("texto copiable");
    assert!(text.len() <= flux_files::MAX_PREVIEW_BYTES);
    assert!(text.is_char_boundary(text.len()));
    drawer.preview = PreviewState::Binary;
    assert!(drawer.preview_copy_text().is_none());
    drawer.preview = PreviewState::Idle;
    assert!(drawer.preview_copy_text().is_none());
}

/// La profundidad del árbol está acotada: una carpeta en depth 8 no se
/// expande (ni se encola su scan).
#[test]
fn profundidad_acotada() {
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.root_open = true;
    // Cadena d1/d2/.../d8 con un archivo al final.
    let mut dir = PathBuf::new();
    for level in 1..=8 {
        drawer.cache.insert(
            dir.clone(),
            vec![entry(&format!("d{level}"), EntryKind::Directory)],
        );
        dir = dir.join(format!("d{level}"));
    }
    drawer
        .cache
        .insert(dir, vec![entry("f.txt", EntryKind::File)]);
    drawer.rebuild_rows();
    drawer.outbox.clear();

    // Expandir la cadena completa hasta el tope. La caché ya está
    // sembrada: cada expansión revela los hijos de inmediato (sin scan).
    for _level in 1..=8 {
        // La fila más profunda es siempre la carpeta del nivel actual.
        drawer.cursor = drawer.rows().len() - 1;
        drawer.activate_cursor();
    }
    // d8 está en depth 8: no se expande (ni se encola nada).
    assert!(
        !drawer
            .expanded
            .iter()
            .any(|d| d.components().count() >= MAX_TREE_DEPTH)
    );
    assert_eq!(drawer.expanded.len(), MAX_TREE_DEPTH - 1);
    assert!(drawer.pending_scans.is_empty());
    // La fila más profunda visible es depth 8 (d8); `f.txt` (depth 9)
    // nunca aparece.
    assert_eq!(drawer.rows().last().unwrap().depth, MAX_TREE_DEPTH);
    assert!(
        drawer
            .rows()
            .iter()
            .all(|row| row.depth <= MAX_TREE_DEPTH && row.rel_path != Path::new("f.txt"))
    );
    // Ninguna expansión posterior encola scans más profundos.
    drawer.cursor = drawer.rows().len() - 1;
    drawer.activate_cursor();
    assert!(drawer.pending_scans.is_empty());
    assert!(!drawer.expanded.contains(&chain_dir(8)));
}

/// El filtro rápido navega las filas del árbol cargado sin I/O nueva.
#[test]
fn quick_filter_navigates_visible_rows_without_io() {
    let mut drawer = drawer_with(vec![
        row(1, "unrelated.txt", EntryKind::File, false),
        row(1, "Árbol.txt", EntryKind::File, false),
        row(1, "ÁRBOL.md", EntryKind::File, false),
    ]);
    drawer.start_filter();
    assert!(drawer.filter_active());
    assert!(!drawer.filter_push("a\n"));
    assert!(!drawer.filter_push(&"é".repeat(MAX_FILTER_CHARS + 1)));
    assert!(drawer.filter_push("árBOL!"));
    assert!(drawer.visible_indices().is_empty());
    assert!(!drawer.click_row(0));
    assert!(drawer.filter_backspace());
    assert_eq!(drawer.filter(), "árBOL");
    assert_eq!(drawer.visible_indices(), [1, 2]);
    // El filtro es en memoria pura: ninguna operación de filtrado encola
    // I/O nueva.
    assert!(drawer.outbox.is_empty());
    drawer.nav_down();
    drawer.nav_down();
    assert_eq!(drawer.cursor(), 1);
    drawer.activate_cursor();
    assert_eq!(drawer.preview_name(), Some("ÁRBOL.md"));
    drawer.nav_up();
    assert!(drawer.click_row(0));
    assert_eq!(drawer.preview_name(), Some("Árbol.txt"));
    assert!(drawer.clear_filter());
    assert_eq!(drawer.visible_indices(), [0, 1, 2]);
    assert!(!drawer.filter_active());
    assert!(!drawer.clear_filter());
}

/// Con el cajón cerrado no se abre la raíz (lazy): ningún pedido hasta
/// activarlo; al activar, aparece el `OpenRoot` de la generación vigente.
#[test]
fn raiz_lazy_mientras_cerrado() {
    let (ctx_tx, crx) = sync_channel::<Cmd>(8);
    let (_, wake) = UnixStream::pair().unwrap();
    let mut ctx = CmdSink { tx: ctx_tx, wake };
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.pump(&mut ctx);
    assert!(crx.try_recv().is_err(), "raíz abierta con el cajón cerrado");
    drawer.toggle();
    drawer.pump(&mut ctx);
    match crx.try_recv() {
        Ok(Cmd::OpenRoot { generation, path }) => {
            assert_eq!(generation, 1);
            assert_eq!(path, PathBuf::from("/raiz"));
        }
        other => panic!("esperado OpenRoot, recibido: {other:?}"),
    }
    // Al cerrar se sueltan los descriptores sin abrir la nueva raíz.
    drawer.toggle();
    drawer.on_panel_changed(PathBuf::from("/otra"));
    drawer.pump(&mut ctx);
    assert!(matches!(crx.try_recv(), Ok(Cmd::Close)));
    assert!(crx.try_recv().is_err());
}

/// Los escaneos tardíos de otra generación (o de un id que ya no está
/// pendiente) se descartan y no tocan la caché.
#[test]
fn scans_tardios_de_otra_generacion_se_descartan() {
    let mut drawer = drawer_with_cache(vec![entry("src", EntryKind::Directory)]);
    drawer.cursor = 0;
    drawer.activate_cursor();
    let (id, generation) = (
        *drawer.pending_scans.iter().next().unwrap().0,
        drawer.generation(),
    );

    // Cambio de panel: nueva generación y caché vacía.
    assert!(drawer.on_panel_changed(PathBuf::from("/otra")));
    assert!(!drawer.accept(Outcome::Scan {
        generation,
        id,
        dir: PathBuf::from("src"),
        entries: vec![entry("tardio", EntryKind::File)],
        truncated: false,
    }));
    // Id ajeno en la generación vigente: también se descarta.
    assert!(!drawer.accept(Outcome::Scan {
        generation: drawer.generation(),
        id,
        dir: PathBuf::from("src"),
        entries: vec![entry("tardio", EntryKind::File)],
        truncated: false,
    }));
    assert!(drawer.cache.is_empty());
    assert!(drawer.rows().is_empty());
}

#[test]
fn scroll_preview_y_list_rows_acotados() {
    let mut drawer = drawer_with(
        ["a", "b", "c", "d"]
            .iter()
            .map(|name| row(1, name, EntryKind::File, false))
            .collect(),
    );
    drawer.set_list_rows(0);
    drawer.set_list_rows(2);
    drawer.scroll_rows(10);
    assert_eq!(drawer.scroll(), 2);
    drawer.set_list_rows(10);
    assert_eq!(drawer.scroll(), 0);

    drawer.preview = PreviewState::Ready {
        lines: vec!["a".into(), "b".into(), "c".into()],
        truncated: false,
    };
    drawer.scroll_preview(2);
    assert_eq!(drawer.preview_scroll(), 2);
    drawer.scroll_preview(10);
    assert_eq!(drawer.preview_scroll(), 2);
    drawer.scroll_preview(-10);
    assert_eq!(drawer.preview_scroll(), 0);
    drawer.preview = PreviewState::Idle;
    drawer.scroll_preview(5);
    assert_eq!(drawer.preview_scroll(), 0);
}

/// Los symlinks nunca se expanden ni se previewan; los tipos desconocidos
/// tampoco se abren.
#[test]
fn symlinks_no_se_expanden_ni_previewan() {
    let mut drawer = drawer_with_cache(vec![
        entry("link", EntryKind::Symlink),
        entry("dir", EntryKind::Directory),
    ]);
    drawer.cursor = 0;
    drawer.activate_cursor();
    assert_eq!(drawer.preview(), &PreviewState::Symlink);
    assert!(
        drawer
            .outbox
            .iter()
            .all(|cmd| !matches!(cmd, Cmd::Scan { .. } | Cmd::Preview { .. }))
    );
    assert!(!drawer.expanded.contains(Path::new("link")));
    drawer.nav_right();
    assert_eq!(drawer.rows().len(), 2);
    assert!(
        !drawer.open_file_by_path(Path::new("link")),
        "symlink no abrible por ruta"
    );
    // El preview de symlink no encola pedidos.
    assert!(drawer.outbox.is_empty());
}

/// Vigencia del foco: con el cajón enfocado las teclas crudas no van a la
/// PTY (texto/pegado incluidos); sin él, sí.
#[test]
fn teclas_crudas_segun_foco() {
    assert!(raw_to_terminal(Focus::Closed));
    assert!(raw_to_terminal(Focus::Open));
    assert!(!raw_to_terminal(Focus::Focused));
}

/// Un dirent de tipo no reconocido (O_UNKNOWN sin resolver, fifo, socket)
/// nunca se trata como archivo seguro: no se encola preview ni scan.
#[test]
fn tipo_desconocido_no_se_previewa() {
    let mut drawer = drawer_with(vec![row(1, "raro", EntryKind::Other, false)]);
    drawer.outbox.clear();
    drawer.activate_cursor();
    assert_eq!(drawer.preview(), &PreviewState::Unknown);
    assert!(
        drawer.outbox.is_empty(),
        "pedido indevido a tipo desconocido"
    );
}
