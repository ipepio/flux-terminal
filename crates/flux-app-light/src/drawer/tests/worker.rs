use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, sync_channel};

use flux_files::EntryKind;
use flux_files::watch::WatchEvents;

use super::support::*;
use crate::drawer::*;

/// Con el watcher activo, crear y renombren ficheros temporales avisan y
/// el árbol se resincroniza solo; al soltar el sumidero el worker se
/// apaga.
#[test]
fn watcher_avisca_creacion_y_rename() {
    let dir = std::env::temp_dir().join(format!(
        "flux-drawer-watch-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), b"x").unwrap();
    let (ntx, nrx) = sync_channel::<()>(8);
    let (mut tx, rx) = spawn_worker(move || {
        let _ = ntx.send(());
    });
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(dir.clone());
    drawer.toggle();
    drawer.pump(&mut tx);
    assert!(
        drain_until(&mut drawer, &mut tx, &rx, |d| !d.rows().is_empty()),
        "el listing nunca llegó"
    );
    assert!(nrx.try_recv().is_ok(), "falta el aviso de resultado");
    // Crear avisa y resincroniza.
    std::fs::write(dir.join("nuevo.txt"), b"y").unwrap();
    assert!(
        drain_until(&mut drawer, &mut tx, &rx, |d| d
            .rows()
            .iter()
            .any(|row| row.name() == std::ffi::OsStr::new("nuevo.txt"))),
        "la creación no se avisó"
    );
    // Renombrar avisa y resincroniza.
    std::fs::rename(dir.join("nuevo.txt"), dir.join("otro.txt")).unwrap();
    assert!(
        drain_until(&mut drawer, &mut tx, &rx, |d| d
            .rows()
            .iter()
            .any(|row| row.name() == std::ffi::OsStr::new("otro.txt"))),
        "el rename no se avisó"
    );
    // EOF del sumidero: apagado del worker (sin fugas de watcher).
    drop(tx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Outcomes de watcher de una generación vieja se ignoran; los de la
/// vigente resincronizan el árbol y rearman.
#[test]
fn watch_viejo_ignorado_y_vigente_relista() {
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.toggle();
    let generation = drawer.generation();
    assert!(drawer.accept(Outcome::Root {
        generation,
        ok: true,
        message: None,
    }));
    // Consome el escaneo de la raíz para que el refresh posterior
    // reescaneé sin duplicados pendientes.
    let root_scan = drawer
        .outbox
        .iter()
        .find_map(|cmd| match cmd {
            Cmd::Scan { id, .. } => Some(*id),
            _ => None,
        })
        .expect("scan de la raíz");
    assert!(drawer.accept(Outcome::Scan {
        generation,
        id: root_scan,
        dir: PathBuf::new(),
        entries: vec![],
        truncated: false,
    }));
    let id = drawer.watch_id.unwrap();
    drawer.outbox.clear();
    let outcome = |generation, id, events| Outcome::Watch {
        generation,
        id,
        ok: true,
        events,
    };
    let changed = WatchEvents {
        count: 1,
        ..WatchEvents::default()
    };
    assert!(!drawer.accept(outcome(generation - 1, id, changed)));
    assert!(!drawer.accept(outcome(generation, id - 1, changed)));
    assert!(drawer.accept(outcome(generation, id, WatchEvents::default())));
    assert!(drawer.outbox.is_empty());
    assert!(drawer.accept(outcome(generation, id, changed)));
    assert!(matches!(drawer.outbox.front(), Some(Cmd::Scan { .. })));
    assert_ne!(drawer.watch_id, Some(id));
    for events in [
        WatchEvents {
            overflow: true,
            ..changed
        },
        WatchEvents {
            self_moved: true,
            ..changed
        },
    ] {
        let id = drawer.watch_id.unwrap();
        assert!(drawer.accept(outcome(generation, id, events)));
        assert!(matches!(drawer.outbox.front(), Some(Cmd::Scan { .. })));
        assert_ne!(drawer.watch_id, Some(id));
    }
    assert!(drawer.toggle());
    assert!(matches!(drawer.outbox.front(), Some(Cmd::Close)));
    assert!(!drawer.accept(outcome(generation, id, changed)));
}

/// Refresh manual solo con cajón visible y raíz vigente: reescanea la
/// raíz y los directorios expandidos, relée Git y rearma el watcher.
#[test]
fn refresh_solo_con_raiz_vigente() {
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(PathBuf::from("/raiz"));
    drawer.refresh();
    assert!(drawer.outbox.is_empty());
    drawer.toggle();
    drawer.refresh(); // raíz aún no abierta: nada
    assert!(!drawer.outbox.iter().any(|c| matches!(c, Cmd::Scan { .. })));
    assert!(drawer.accept(Outcome::Root {
        generation: drawer.generation(),
        ok: true,
        message: None,
    }));
    // Consome el escaneo de la raíz sembrando la caché.
    let root_scan = drawer
        .outbox
        .iter()
        .find_map(|cmd| match cmd {
            Cmd::Scan { id, .. } => Some(*id),
            _ => None,
        })
        .expect("scan de la raíz");
    assert!(drawer.accept(Outcome::Scan {
        generation: drawer.generation(),
        id: root_scan,
        dir: PathBuf::new(),
        entries: vec![entry("src", EntryKind::Directory)],
        truncated: false,
    }));
    assert!(drawer.outbox.iter().any(|c| matches!(c, Cmd::Git { .. })));
    assert!(drawer.outbox.iter().any(|c| matches!(c, Cmd::Watch { .. })));
    drawer.outbox.clear();
    // Un directorio expandido también se reescanea.
    drawer.cursor = 0;
    drawer.activate_cursor();
    let id = *drawer.pending_scans.iter().next().unwrap().0;
    assert!(drawer.accept(Outcome::Scan {
        generation: drawer.generation(),
        id,
        dir: PathBuf::from("src"),
        entries: vec![],
        truncated: false,
    }));
    assert!(drawer.expanded.contains(Path::new("src")));
    drawer.outbox.clear();
    drawer.refresh();
    let scans: Vec<_> = drawer
        .outbox
        .iter()
        .filter_map(|cmd| match cmd {
            Cmd::Scan { dir, .. } => Some(dir.clone()),
            _ => None,
        })
        .collect();
    assert!(scans.contains(&PathBuf::new()), "falta la raíz");
    assert!(scans.contains(&PathBuf::from("src")), "falta el expandido");
    assert!(drawer.outbox.iter().any(|c| matches!(c, Cmd::Git { .. })));
    assert!(drawer.outbox.iter().any(|c| matches!(c, Cmd::Watch { .. })));
}

/// Worker real con directorio temporal: escaneo ordenado de la raíz,
/// expansión lazy de un subdirectorio y preview literal; los resultados
/// de una generación vieja se ignoran.
#[test]
fn worker_real_con_temporales() {
    let dir = std::env::temp_dir().join(format!(
        "flux-drawer-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("b.txt"), "segundo\n").unwrap();
    std::fs::write(dir.join("a.txt"), "primero\n").unwrap();
    std::fs::write(dir.join("sub/n.txt"), "hijo\n").unwrap();
    let (ntx, nrx) = sync_channel::<()>(8);
    let (mut tx, rx) = spawn_worker(move || {
        let _ = ntx.send(());
    });
    let mut drawer = Drawer::new();
    drawer.on_panel_changed(dir.clone());
    drawer.toggle();
    drawer.pump(&mut tx);
    // Drena hasta el primer escaneo de la generación vigente.
    let mut scanned = false;
    for _ in 0..8 {
        while let Ok(out) = rx.try_recv() {
            let wanted = matches!(out, Outcome::Scan { .. });
            let accepted = drawer.accept(out);
            if wanted && accepted {
                scanned = true;
            }
        }
        if scanned {
            break;
        }
        drawer.pump(&mut tx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(scanned, "el escaneo nunca llegó");
    // El worker despertó el bucle de eventos justo tras encolar el
    // resultado (sin timer ni polling).
    assert!(nrx.try_recv().is_ok(), "falta el aviso de resultado");
    let names: Vec<String> = drawer
        .rows()
        .iter()
        .map(|row| row.name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["a.txt", "b.txt", "sub"]);
    // Expansión lazy de `sub`.
    let sub = drawer
        .rows()
        .iter()
        .position(|row| row.kind == EntryKind::Directory)
        .unwrap();
    drawer.cursor = sub;
    drawer.activate_cursor();
    drawer.pump(&mut tx);
    assert!(
        drain_until(&mut drawer, &mut tx, &rx, |d| d
            .rows()
            .iter()
            .any(|row| row.rel_path == Path::new("sub/n.txt"))),
        "la expansión lazy nunca llegó"
    );
    // Preview de `a.txt`: texto literal.
    let first = drawer
        .rows()
        .iter()
        .position(|row| row.name() == "a.txt")
        .unwrap();
    drawer.cursor = first;
    drawer.activate_cursor();
    drawer.pump(&mut tx);
    let mut previewed = false;
    for _ in 0..8 {
        while let Ok(out) = rx.try_recv() {
            let wanted = matches!(out, Outcome::Preview { .. });
            let accepted = drawer.accept(out);
            if wanted && accepted {
                previewed = true;
            }
        }
        if previewed {
            break;
        }
        drawer.pump(&mut tx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(previewed, "el preview nunca llegó");
    assert_eq!(
        drawer.preview(),
        &PreviewState::Ready {
            lines: vec!["primero".into()],
            truncated: false
        }
    );
    drop(tx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Drena resultados del worker hasta que `done` se cumpla (límite de
/// reintentos; no hay polling en producción).
fn drain_until(
    drawer: &mut Drawer,
    sink: &mut CmdSink,
    rx: &Receiver<Outcome>,
    mut done: impl FnMut(&Drawer) -> bool,
) -> bool {
    for _ in 0..40 {
        while let Ok(out) = rx.try_recv() {
            drawer.accept(out);
        }
        if done(drawer) {
            return true;
        }
        drawer.pump(sink);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}
