//! Flux P3.3: watcher inotify de UN directorio, confinado y rearmable.
//!
//! El fd vigilado se obtiene con el mismo `openat2` confinado del resto del
//! crate (sin seguir symlinks) y el watch se adjunta por la ruta proc numérica
//! de ese fd (`/proc/self/fd/N`, validada como symlink de procfs): se vigila
//! el objeto, nunca el nombre. Al destruir el watcher (drop) se sueltan el fd
//! de inotify y el fd del directorio: sin fugas.
//!
//! El worker despierta con `rustix::event::poll` sobre el fd de inotify y un
//! par `UnixStream` no bloqueante (despertar del canal); no hay polling
//! periódico ni hilo bloqueado irrecuperable.

use std::io;
use std::mem::MaybeUninit;
use std::os::unix::net::UnixStream;
use std::path::Path;

use rustix::event::{PollFd, PollFlags, poll};
use rustix::fd::{AsFd, AsRawFd, OwnedFd};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::fs::{AtFlags, FileType, Mode, OFlags, PROC_SUPER_MAGIC, fstatfs, open, statat};
use rustix::io::Errno;

use crate::{FilesError, Root};

/// Tope de eventos drenados por despertar (coalescencia): el excedente se
/// trata como overflow (invalidación y relistado).
pub const MAX_WATCH_EVENTS: usize = 64;

/// Eventos coalescidos en un drenaje.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchEvents {
    /// Eventos leidos (con tope `MAX_WATCH_EVENTS`).
    pub count: usize,
    /// La cola de inotify desbordó: se trata como invalidación (relistar).
    pub overflow: bool,
    /// El directorio vigilado se movió o borró: rearmar y relistar la ruta
    /// confinada.
    pub self_moved: bool,
}

/// Watcher de un directorio: inotify sobre el fd fijado vía ruta proc
/// numérica.
#[derive(Debug)]
pub struct Watcher {
    inotify: OwnedFd,
    dir: OwnedFd,
    _watch_id: i32,
}

impl Watcher {
    /// Adjunta el watch con el mismo `openat2` confinado del crate y valida
    /// `/proc/self/fd/N` como procfs antes de add_watch.
    pub fn open(root: &Root, dir: &Path) -> io::Result<Self> {
        crate::validate_rel(dir).map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let dirfd = root.openat_confined(dir, OFlags::RDONLY | OFlags::DIRECTORY)?;
        let inotify = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        // Ruta proc numérica del fd fijado: vigila el objeto, no el nombre.
        let fdnum = dirfd.as_raw_fd();
        let proc_dir = open(
            "/proc/self/fd",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let lst = statat(&proc_dir, fdnum.to_string(), AtFlags::SYMLINK_NOFOLLOW)?;
        if fstatfs(&proc_dir)?.f_type != PROC_SUPER_MAGIC
            || FileType::from_raw_mode(lst.st_mode) != FileType::Symlink
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                FilesError::NoProcfs,
            ));
        }
        let watch_id = inotify::add_watch(
            &inotify,
            format!("/proc/self/fd/{}/{}", proc_dir.as_raw_fd(), fdnum).as_str(),
            WatchFlags::CREATE
                | WatchFlags::DELETE
                | WatchFlags::MOVED_FROM
                | WatchFlags::MOVED_TO
                | WatchFlags::MOVE_SELF
                | WatchFlags::DELETE_SELF
                | WatchFlags::ONLYDIR,
        )?;
        Ok(Self {
            inotify,
            dir: dirfd,
            _watch_id: watch_id,
        })
    }

    /// El fd del directorio fijado (mismo confinado del crate): se conserva
    /// mientras el watcher viva.
    pub fn dir_fd(&self) -> &OwnedFd {
        &self.dir
    }

    /// Drena los eventos pendientes con tope (coalescencia); un buffer no
    /// vacío al agotar el tope marca overflow.
    pub fn read_events(&self, cap: usize) -> io::Result<WatchEvents> {
        let cap = cap.clamp(1, MAX_WATCH_EVENTS);
        let mut buf = [const { MaybeUninit::<u8>::uninit() }; 4096];
        let mut reader = inotify::Reader::new(&self.inotify, &mut buf);
        let mut count = 0usize;
        let mut overflow = false;
        let mut self_moved = false;
        // `Reader::next` hace el syscall; `AGAIN` marca cola vacía (nonblock).
        while count < cap || !reader.is_buffer_empty() {
            match reader.next() {
                Ok(event) => {
                    overflow |= count >= cap;
                    count = (count + 1).min(cap);
                    let flags = event.events();
                    if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
                        overflow = true;
                    }
                    if flags.intersects(
                        ReadFlags::MOVE_SELF
                            | ReadFlags::DELETE_SELF
                            | ReadFlags::IGNORED
                            | ReadFlags::UNMOUNT,
                    ) {
                        self_moved = true;
                    }
                }
                Err(Errno::AGAIN) => break,
                Err(err) => return Err(err.into()),
            }
        }
        // Al agotar el tope pueden quedar eventos: se trata como overflow
        // (invalidación y relistado conservador).
        overflow |= count >= cap;
        Ok(WatchEvents {
            count,
            overflow,
            self_moved,
        })
    }
}

/// Qué fd despertó al worker: la pipe (pedidos/canal) o inotify (cambios del
/// directorio). Una lectura de cero bytes en la pipe significa cierre de la
/// UI (apagado limpio).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wake {
    pub pipe: bool,
    pub inotify: bool,
}

/// Bloquea sobre `poll` (sin polling periódico) entre el fd de inotify y la
/// pipe no bloqueante; reintenta `EINTR`.
pub fn wait_ready(watcher: Option<&Watcher>, pipe: &UnixStream) -> io::Result<Wake> {
    loop {
        let inot = watcher.map(|w| w.inotify.as_fd());
        let inot_ref = inot.as_ref();
        let mut fds = vec![PollFd::new(pipe, PollFlags::IN)];
        if let Some(inot_ref) = inot_ref {
            fds.push(PollFd::new(inot_ref, PollFlags::IN));
        }
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        }
        let pipe = fds[0]
            .revents()
            .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR);
        let inotify = watcher.is_some_and(|_| {
            fds[1]
                .revents()
                .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
        });
        if !pipe && !inotify {
            // Despertar espurio: se vuelve a esperar.
            continue;
        }
        return Ok(Wake { pipe, inotify });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flux-watch-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Espera eventos del watcher con un límite de reintentos (pruebas: no
    /// hay polling en producción).
    fn wait_events(watcher: &Watcher) -> WatchEvents {
        for _ in 0..50 {
            let events = watcher.read_events(MAX_WATCH_EVENTS).unwrap();
            if events.count > 0 || events.overflow || events.self_moved {
                return events;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        watcher.read_events(MAX_WATCH_EVENTS).unwrap()
    }

    /// Crear y renombren ficheros temporales avisan al watcher del directorio.
    #[test]
    fn watcher_crea_y_rename() {
        let _guard = crate::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("crea-rename");
        let root = Root::open(&dir).unwrap();
        let watcher = Watcher::open(&root, Path::new(".")).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        let events = wait_events(&watcher);
        assert!(events.count >= 1, "creación no avisada: {events:?}");
        std::fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        let events = wait_events(&watcher);
        assert!(events.count >= 1, "rename no avisado: {events:?}");
        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Mover el propio directorio vigilado se señala como `self_moved`
    /// (invalidación para rearmar la ruta confinada).
    #[test]
    fn watcher_self_move() {
        let _guard = crate::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = temp_dir("self-move");
        let dir = base.join("vigilado");
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root::open(&base).unwrap();
        let watcher = Watcher::open(&root, Path::new("vigilado")).unwrap();
        std::fs::rename(&dir, base.join("vigilado-2")).unwrap();
        let events = wait_events(&watcher);
        assert!(events.self_moved, "self-move no señalado: {events:?}");
        drop(watcher);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Al destruir el watcher se sueltan sus fds (sin fugas): el conteo de
    /// `/proc/self/fd` vuelve al valor previo.
    #[test]
    fn watcher_drop_sin_fugas() {
        let _guard = crate::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("sin-fugas");
        let root = Root::open(&dir).unwrap();
        let fds_before = std::fs::read_dir("/proc/self/fd").unwrap().count();
        {
            let watcher = Watcher::open(&root, Path::new(".")).unwrap();
            assert!(std::fs::read_dir("/proc/self/fd").unwrap().count() > fds_before);
            drop(watcher);
        }
        let fds_after = std::fs::read_dir("/proc/self/fd").unwrap().count();
        assert_eq!(fds_before, fds_after, "quedaron fds del watcher");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
