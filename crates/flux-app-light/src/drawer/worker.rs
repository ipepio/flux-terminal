//! E/S del cajón: un worker por proceso con canales acotados, raíz confinada
//! de [`flux_files::Root`], watcher rearmable y notificación tras publicar
//! cada resultado. Los pedidos y resultados llevan generación e id para
//! descartar tardíos; al cerrar el sumidero el worker ve EOF y se apaga.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use flux_files::watch::{self, MAX_WATCH_EVENTS, WatchEvents, Watcher};
use flux_files::{ContentKind, Entry, GitState};

/// Capacidad de los canales acotados UI→worker y worker→UI.
const CMD_CAPACITY: usize = 8;
const OUT_CAPACITY: usize = 8;

/// Pedidos UI→worker (canal acotado, `try_send` sin bloqueo).
#[derive(Debug, Clone)]
pub enum Cmd {
    /// Abre la raíz del panel para una generación; el worker retiene el fd
    /// mientras la generación siga vigente.
    OpenRoot {
        generation: u64,
        path: PathBuf,
    },
    /// Escaneo lazy de un directorio relativo a la raíz (raíz = vacío).
    Scan {
        generation: u64,
        id: u64,
        dir: PathBuf,
    },
    /// Preview acotado de un archivo relativo a la raíz.
    Preview {
        generation: u64,
        id: u64,
        path: PathBuf,
    },
    /// Rearma el watcher (confinado, sin symlinks); directorio vacío = raíz.
    Watch {
        generation: u64,
        id: u64,
        dir: PathBuf,
    },
    Close,
    /// Lee el estado Git pasivo de la raíz fijada.
    Git {
        generation: u64,
    },
}

/// Resultados worker→UI con `generation` e id de pedido para descartar
/// tardíos.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// La raíz quedó (o no) abierta para esta generación.
    Root {
        generation: u64,
        ok: bool,
        message: Option<String>,
    },
    /// Escaneo listo: entradas ordenadas y flag de truncado del tope.
    Scan {
        generation: u64,
        id: u64,
        dir: PathBuf,
        entries: Vec<Entry>,
        truncated: bool,
    },
    /// Preview listo: clase de contenido y líneas literales (controles ya
    /// escapados por `flux_files`).
    Preview {
        generation: u64,
        id: u64,
        path: PathBuf,
        kind: ContentKind,
        lines: Vec<String>,
        truncated: bool,
    },
    /// Cambios del directorio vigilado (coalescidos, con tope).
    Watch {
        generation: u64,
        id: u64,
        ok: bool,
        events: WatchEvents,
    },
    /// Estado Git pasivo de la raíz fijada.
    Git { generation: u64, state: GitState },
    /// Error del worker para una generación (y opcionalmente un pedido).
    Error {
        generation: u64,
        id: Option<u64>,
        message: String,
    },
}

/// Un worker de I/O por proceso: recibe pedidos por canal acotado y devuelve
/// resultados por otro canal acotado. `notify` se llama justo después de
/// encolar cada resultado para despertar el bucle de eventos (sin timer ni
/// polling). El `Root` (fd de la raíz) vive aquí y se suelta al cambiar de
/// generación o al cerrar el canal.
pub fn spawn_worker(notify: impl Fn() + Send + 'static) -> (CmdSink, Receiver<Outcome>) {
    let (tx, rx) = sync_channel(CMD_CAPACITY);
    let (otx, orx) = sync_channel(OUT_CAPACITY);
    // Pipe no bloqueante: despierta el `poll` del worker desde la UI.
    let (wake_rx, wake) = UnixStream::pair().expect("pipe del worker de archivos");
    wake_rx.set_nonblocking(true).expect("pipe no bloqueante");
    wake.set_nonblocking(true).expect("pipe no bloqueante");
    let sink = CmdSink { tx, wake };
    std::thread::Builder::new()
        .name("flux-files-worker".into())
        .spawn(move || run_worker(rx, otx, wake_rx, notify))
        .expect("hilo del worker de archivos");
    (sink, orx)
}

/// Bucle event-driven del worker: inotify + pipe, sin polling periódico.
fn run_worker(
    cmd_rx: Receiver<Cmd>,
    otx: SyncSender<Outcome>,
    mut wake_rx: UnixStream,
    notify: impl Fn(),
) {
    let mut worker = Worker::default();
    while let Ok(wake_flags) = watch::wait_ready(worker.watcher(), &wake_rx) {
        if wake_flags.pipe {
            // EOF: la UI cerró → apagado limpio; el watcher se suelta.
            if drain_wake(&mut wake_rx) {
                break;
            }
            while let Ok(cmd) = cmd_rx.try_recv() {
                let Some(outcome) = worker.handle_command(cmd) else {
                    continue;
                };
                if !publish(&otx, &notify, outcome) {
                    return;
                }
            }
        }
        if wake_flags.inotify && !worker.handle_watch(&otx, &notify) {
            return;
        }
    }
}

/// Drena el pipe de despertar; devuelve `true` si la UI cerró el extremo.
fn drain_wake(wake_rx: &mut UnixStream) -> bool {
    let mut buf = [0u8; 64];
    loop {
        match wake_rx.read(&mut buf) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => return false,
            Err(_) => return false,
        }
    }
}

/// Encola un resultado y despierta el bucle de eventos justo después; `false`
/// si el receptor UI ya se cerró.
fn publish(otx: &SyncSender<Outcome>, notify: &impl Fn(), outcome: Outcome) -> bool {
    if otx.send(outcome).is_err() {
        return false;
    }
    notify();
    true
}

/// Estado privado del worker: fd de la raíz vigente y watcher actual.
#[derive(Default)]
struct Worker {
    root: Option<(u64, flux_files::Root)>,
    watch: Option<WatchState>,
}

struct WatchState {
    generation: u64,
    id: u64,
    watcher: Watcher,
}

impl Worker {
    fn watcher(&self) -> Option<&Watcher> {
        self.watch.as_ref().map(|state| &state.watcher)
    }

    fn current_root(&self, generation: u64) -> Option<&flux_files::Root> {
        self.root
            .as_ref()
            .filter(|(gid, _)| *gid == generation)
            .map(|(_, root)| root)
    }

    /// Ejecuta un pedido; `None` solo para [`Cmd::Close`], que suelta recursos
    /// sin publicar resultado.
    fn handle_command(&mut self, cmd: Cmd) -> Option<Outcome> {
        match cmd {
            Cmd::OpenRoot { generation, path } => Some(self.open_root(generation, path)),
            Cmd::Close => {
                self.root = None;
                self.watch = None;
                None
            }
            Cmd::Watch {
                generation,
                id,
                dir,
            } => Some(self.watch_dir(generation, id, dir)),
            Cmd::Git { generation } => Some(self.git_state(generation)),
            Cmd::Scan {
                generation,
                id,
                dir,
            } => Some(self.scan(generation, id, dir)),
            Cmd::Preview {
                generation,
                id,
                path,
            } => Some(self.preview(generation, id, path)),
        }
    }

    /// Sustituir la raíz suelta el fd anterior y el watcher de la generación
    /// vieja.
    fn open_root(&mut self, generation: u64, path: PathBuf) -> Outcome {
        self.root = None;
        self.watch = None;
        match flux_files::Root::open(&path) {
            Ok(fd) => {
                self.root = Some((generation, fd));
                Outcome::Root {
                    generation,
                    ok: true,
                    message: None,
                }
            }
            Err(err) => Outcome::Error {
                generation,
                id: None,
                message: err.to_string(),
            },
        }
    }

    /// Rearma el watcher en la ruta confinada; directorio vacío = raíz (`.`).
    fn watch_dir(&mut self, generation: u64, id: u64, dir: PathBuf) -> Outcome {
        let target = confined_dir(&dir);
        let Some(root) = self.current_root(generation) else {
            return Outcome::Watch {
                generation,
                id,
                ok: false,
                events: WatchEvents::default(),
            };
        };
        match Watcher::open(root, &target) {
            Ok(watcher) => {
                self.watch = Some(WatchState {
                    generation,
                    id,
                    watcher,
                });
                Outcome::Watch {
                    generation,
                    id,
                    ok: true,
                    events: WatchEvents::default(),
                }
            }
            Err(_) => {
                self.watch = None;
                Outcome::Watch {
                    generation,
                    id,
                    ok: false,
                    events: WatchEvents::default(),
                }
            }
        }
    }

    fn git_state(&self, generation: u64) -> Outcome {
        let state = match self.current_root(generation) {
            Some(root) => flux_files::git_head(root).unwrap_or(GitState::Absent),
            None => GitState::Absent,
        };
        Outcome::Git { generation, state }
    }

    fn scan(&self, generation: u64, id: u64, dir: PathBuf) -> Outcome {
        let Some(root) = self.current_root(generation) else {
            return Outcome::Error {
                generation,
                id: Some(id),
                message: "raíz no vigente".into(),
            };
        };
        // Directorio vacío = raíz: escanea `.` (la raíz no se puede pasar como
        // ruta vacía).
        let target = confined_dir(&dir);
        match root.scan(&target) {
            Ok(mut scan) => {
                let mut entries = Vec::new();
                let mut truncated = false;
                while let Some(entry) = scan.next_entry() {
                    match entry {
                        Ok(entry) => entries.push(entry),
                        Err(_) => {
                            truncated = true;
                            break;
                        }
                    }
                }
                truncated |= scan.truncated();
                entries.sort_by(|a, b| a.name.cmp(&b.name));
                Outcome::Scan {
                    generation,
                    id,
                    dir,
                    entries,
                    truncated,
                }
            }
            Err(err) => Outcome::Error {
                generation,
                id: Some(id),
                message: err.to_string(),
            },
        }
    }

    fn preview(&self, generation: u64, id: u64, path: PathBuf) -> Outcome {
        let Some(root) = self.current_root(generation) else {
            return Outcome::Error {
                generation,
                id: Some(id),
                message: "raíz no vigente".into(),
            };
        };
        match root.preview(&path) {
            Ok(preview) => {
                let (kind, lines) = match preview.kind {
                    ContentKind::Binary => (ContentKind::Binary, Vec::new()),
                    ContentKind::Utf8 => {
                        let text = preview.text().unwrap_or_default();
                        (ContentKind::Utf8, text.lines().map(str::to_owned).collect())
                    }
                };
                Outcome::Preview {
                    generation,
                    id,
                    path,
                    kind,
                    lines,
                    truncated: preview.truncated,
                }
            }
            Err(err) => Outcome::Error {
                generation,
                id: Some(id),
                message: err.to_string(),
            },
        }
    }

    /// Cambios del directorio vigilado: coalescencia con tope; overflow y
    /// self-move llegan como invalidación. `false` si el receptor UI cerró.
    fn handle_watch(&mut self, otx: &SyncSender<Outcome>, notify: &impl Fn()) -> bool {
        let Some(state) = self.watch.as_ref() else {
            return true;
        };
        let (generation, id) = (state.generation, state.id);
        let (ok, events) = match state.watcher.read_events(MAX_WATCH_EVENTS) {
            Ok(events) if events.count == 0 => return true,
            Ok(events) => (true, events),
            Err(_) => (false, WatchEvents::default()),
        };
        if !ok || events.self_moved || events.overflow {
            self.watch = None;
        }
        publish(
            otx,
            notify,
            Outcome::Watch {
                generation,
                id,
                ok,
                events,
            },
        )
    }
}

fn confined_dir(dir: &Path) -> PathBuf {
    if dir.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        dir.to_path_buf()
    }
}

/// Sumidero UI→worker: canal acotado más pipe no bloqueante para despertar
/// el `poll`. Al soltarlo (cierre de la UI) el worker ve EOF y se apaga
/// limpiamente, soltando el watcher (sin fugas).
#[derive(Debug)]
pub struct CmdSink {
    pub(super) tx: SyncSender<Cmd>,
    pub(super) wake: UnixStream,
}

impl CmdSink {
    /// `try_send` sin bloqueo y despertar de `poll`; si el canal está lleno
    /// el pedido queda encolado para reintentar (sin pérdida).
    pub fn try_send_cmd(&mut self, cmd: &Cmd) -> bool {
        if self.tx.try_send(cmd.clone()).is_ok() {
            // Despertar para `poll`; si la pipe está llena se ignora (el
            // worker drena el canal en el siguiente despertar).
            let _ = self.wake.write_all(b"1");
            return true;
        }
        false
    }
}
