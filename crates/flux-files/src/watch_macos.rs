//! Watcher macOS: kqueue con `EVFILT_VNODE` sobre el fd confinado del
//! directorio. Vigila el objeto (no el nombre) y despierta con `poll` junto a
//! la pipe del worker, sin polling periódico.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::Root;

/// Tope de eventos drenados por despertar (coalescencia): el excedente se
/// trata como overflow (invalidación y relistado).
pub const MAX_WATCH_EVENTS: usize = 64;

/// Eventos coalescidos en un drenaje.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchEvents {
    /// Eventos leídos con tope `MAX_WATCH_EVENTS`.
    pub count: usize,
    /// Se agotó el tope: se trata como invalidación (relistar).
    pub overflow: bool,
    /// El directorio vigilado se movió o borró: rearmar y relistar.
    pub self_moved: bool,
}

/// Watcher de un directorio vía kqueue.
#[derive(Debug)]
pub struct Watcher {
    kq: OwnedFd,
    dir: OwnedFd,
}

fn kevent_struct(ident: usize, filter: i16, flags: u16, fflags: u32) -> libc::kevent {
    libc::kevent {
        ident,
        filter,
        flags,
        fflags,
        data: 0,
        udata: std::ptr::null_mut(),
    }
}

impl Watcher {
    /// Adjunta el watch al fd del directorio fijado con el mismo `openat`
    /// confinado del crate (sin symlinks).
    pub fn open(root: &Root, dir: &Path) -> io::Result<Self> {
        crate::validate_rel(dir).map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let dirfd = root.openat_confined(dir, libc::O_RDONLY | libc::O_DIRECTORY)?;
        let kq = unsafe { libc::kqueue() };
        if kq < 0 {
            return Err(io::Error::last_os_error());
        }
        let kq = unsafe { OwnedFd::from_raw_fd(kq) };
        unsafe {
            let _ = libc::fcntl(kq.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let change = kevent_struct(
            dirfd.as_raw_fd() as usize,
            libc::EVFILT_VNODE,
            libc::EV_ADD | libc::EV_CLEAR,
            libc::NOTE_WRITE
                | libc::NOTE_DELETE
                | libc::NOTE_RENAME
                | libc::NOTE_EXTEND
                | libc::NOTE_REVOKE,
        );
        let rc = unsafe {
            libc::kevent(
                kq.as_raw_fd(),
                &change,
                1,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { kq, dir: dirfd })
    }

    /// El fd del directorio fijado (mismo confinado del crate).
    pub fn dir_fd(&self) -> &OwnedFd {
        &self.dir
    }

    /// Drena los eventos pendientes con tope (coalescencia).
    pub fn read_events(&self, cap: usize) -> io::Result<WatchEvents> {
        let cap = cap.clamp(1, MAX_WATCH_EVENTS);
        let mut events = [const {
            libc::kevent {
                ident: 0,
                filter: 0,
                flags: 0,
                fflags: 0,
                data: 0,
                udata: std::ptr::null_mut(),
            }
        }; MAX_WATCH_EVENTS];
        // `kevent` con timeout cero: no bloquea (equivalente a NONBLOCK).
        let zero = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let n = unsafe {
            libc::kevent(
                self.kq.as_raw_fd(),
                std::ptr::null(),
                0,
                events.as_mut_ptr(),
                cap as libc::c_int,
                &zero,
            )
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                return Ok(WatchEvents::default());
            }
            return Err(err);
        }
        let count = n as usize;
        let mut self_moved = false;
        for event in events.iter().take(count) {
            if event.fflags & (libc::NOTE_DELETE | libc::NOTE_RENAME | libc::NOTE_REVOKE) != 0 {
                self_moved = true;
            }
        }
        Ok(WatchEvents {
            count,
            overflow: count >= cap,
            self_moved,
        })
    }
}

/// Qué fd despertó al worker: la pipe (pedidos/canal) o kqueue (cambios).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wake {
    pub pipe: bool,
    pub inotify: bool,
}

/// Bloquea sobre `poll` (sin polling periódico) entre el kqueue del watcher y
/// la pipe no bloqueante; reintenta `EINTR`.
pub fn wait_ready(watcher: Option<&Watcher>, pipe: &UnixStream) -> io::Result<Wake> {
    loop {
        let mut fds = Vec::with_capacity(2);
        fds.push(libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        if let Some(watcher) = watcher {
            fds.push(libc::pollfd {
                fd: watcher.kq.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
        }
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        let pipe_ready = fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0;
        let watch_ready = fds.len() > 1
            && fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)
                != 0;
        if !pipe_ready && !watch_ready {
            continue;
        }
        return Ok(Wake {
            pipe: pipe_ready,
            inotify: watch_ready,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("flux-watch-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Espera eventos del watcher con un límite de reintentos (pruebas: no
    /// hay polling en producción).
    fn wait_events(watcher: &Watcher) -> WatchEvents {
        for _ in 0..500 {
            let events = watcher.read_events(MAX_WATCH_EVENTS).unwrap();
            if events.count > 0 || events.overflow || events.self_moved {
                return events;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        watcher.read_events(MAX_WATCH_EVENTS).unwrap()
    }

    #[test]
    fn watcher_crea_y_rename() {
        let dir = temp_dir("crea-rename");
        let root = Root::open(&dir).unwrap();
        let watcher = Watcher::open(&root, Path::new(".")).unwrap();
        // Drena el estado inicial antes de mutar.
        let _ = watcher.read_events(MAX_WATCH_EVENTS);
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        let events = wait_events(&watcher);
        assert!(events.count >= 1, "creación no avisada: {events:?}");
        std::fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        let events = wait_events(&watcher);
        assert!(events.count >= 1, "rename no avisado: {events:?}");
        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_self_move() {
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
}
