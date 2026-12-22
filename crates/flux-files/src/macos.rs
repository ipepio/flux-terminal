//! Implementación macOS: no existen `openat2` ni `/proc`, así que la
//! resolución confinada se hace componente a componente con `openat` +
//! `O_NOFOLLOW` + `O_DIRECTORY`, verificando `st_dev` en cada paso para no
//! cruzar dispositivos (`RESOLVE_BENEATH | NO_SYMLINKS | NO_XDEV`).
//!
//! - `..` y rutas absolutas ya se rechazan en [`crate::validate_rel`], así que
//!   `BENEATH` se cumple por construcción.
//! - No hay `O_PATH`: el preview abre con `O_RDONLY | O_NONBLOCK` (un FIFO no
//!   bloquea la apertura) y verifica `S_ISREG` con `fstat` antes de leer.
//! - La reapertura segura por inodo no aplica: el mismo fd que se validó es el
//!   que se lee, así que sustituir el nombre después no cambia el objeto.

use std::ffi::{CStr, CString, OsString};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path};

use crate::{
    ContentKind, Entry, EntryKind, FilesError, GitState, MAX_GIT_BYTES, MAX_PREVIEW_BYTES,
    MAX_SCAN_ENTRIES, Preview, validate_rel,
};

fn io_err(err: io::Error) -> FilesError {
    FilesError::Io(err)
}

fn cstring(value: &std::ffi::OsStr, path: &Path) -> Result<CString, FilesError> {
    CString::new(value.as_bytes()).map_err(|_| FilesError::BadPath(path.display().to_string()))
}

fn dup_cloexec(fd: RawFd) -> io::Result<OwnedFd> {
    let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(dup) })
}

fn fstat(fd: &OwnedFd) -> Result<libc::stat, FilesError> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::zeroed();
    let rc = unsafe { libc::fstat(fd.as_raw_fd(), st.as_mut_ptr()) };
    if rc < 0 {
        return Err(io_err(io::Error::last_os_error()));
    }
    Ok(unsafe { st.assume_init() })
}

/// Raíz de directorio fijada: todas las operaciones son relativas a este fd.
#[derive(Debug)]
pub struct Root {
    fd: OwnedFd,
    dev: u64,
}

impl Root {
    /// Fija la raíz de forma explícita (ruta absoluta o relativa al cwd del
    /// proceso en el momento de la llamada; después el cwd no se usa).
    pub fn open(path: &Path) -> Result<Self, FilesError> {
        let c = cstring(path.as_os_str(), path)?;
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io_err(io::Error::last_os_error()));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let dev = fstat(&fd)?.st_dev as u64;
        Ok(Self { fd, dev })
    }

    /// Listado lazy de un directorio relativo, con el tope global de escaneo.
    pub fn scan(&self, path: &Path) -> Result<Scan, FilesError> {
        self.scan_with_limit(path, MAX_SCAN_ENTRIES)
    }

    /// Listado lazy con un tope de escaneo explícito.
    pub fn scan_with_limit(&self, path: &Path, limit: usize) -> Result<Scan, FilesError> {
        validate_rel(path)?;
        let fd = self.openat_resolve(path, libc::O_RDONLY | libc::O_DIRECTORY)?;
        let dir = Dirstream::new(fd)?;
        Ok(Scan {
            dir,
            limit: limit.min(MAX_SCAN_ENTRIES),
            scanned: 0,
            truncated: false,
            done: false,
        })
    }

    /// Preview de un archivo regular: abre sin seguir el symlink final y sin
    /// bloquear con FIFOs, y solo sirve bytes si el fd es un archivo regular.
    pub fn preview(&self, path: &Path) -> Result<Preview, FilesError> {
        validate_rel(path)?;
        let fd = match self.openat_resolve(path, libc::O_RDONLY | libc::O_NONBLOCK) {
            Ok(fd) => fd,
            // ELOOP: el último componente es un symlink (O_NOFOLLOW no lo sigue).
            Err(FilesError::Io(err))
                if matches!(err.raw_os_error(), Some(libc::ELOOP) | Some(libc::ENOTDIR)) =>
            {
                return Err(FilesError::NotRegular);
            }
            Err(other) => return Err(other),
        };
        let st = fstat(&fd)?;
        if !is_regular(&st) {
            return Err(FilesError::NotRegular);
        }
        let mut file = std::fs::File::from(fd);
        let cap = MAX_PREVIEW_BYTES + 1;
        let mut buf = Vec::with_capacity(cap);
        (&mut file)
            .take(cap as u64)
            .read_to_end(&mut buf)
            .map_err(io_err)?;
        let truncated = buf.len() > MAX_PREVIEW_BYTES;
        buf.truncate(MAX_PREVIEW_BYTES);
        let kind = match std::str::from_utf8(&buf) {
            Ok(text) if !text.contains('\0') => ContentKind::Utf8,
            Err(err) if truncated && err.error_len().is_none() && !buf.contains(&0) => {
                buf.truncate(err.valid_up_to());
                ContentKind::Utf8
            }
            _ => ContentKind::Binary,
        };
        Ok(Preview {
            size: u64::try_from(st.st_size).unwrap_or(u64::MAX),
            bytes: buf,
            kind,
            truncated,
        })
    }

    /// Apertura relativa confinada: la usa el watcher.
    pub(crate) fn openat_confined(&self, rel: &Path, oflags: i32) -> io::Result<OwnedFd> {
        self.openat_resolve(rel, oflags).map_err(|err| match err {
            FilesError::Io(err) => err,
            other => io::Error::other(other),
        })
    }

    /// Resolución componente a componente: sin symlinks, sin salir de la
    /// raíz y sin cruzar dispositivos. Sin "fallback" menos estricto.
    fn openat_resolve(&self, rel: &Path, oflags: i32) -> Result<OwnedFd, FilesError> {
        let comps: Vec<&std::ffi::OsStr> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(part) => Some(part),
                Component::CurDir => None,
                // validate_rel ya rechaza el resto; aquí se falla en cerrado.
                _ => None,
            })
            .collect();
        let mut dir = dup_cloexec(self.fd.as_raw_fd()).map_err(io_err)?;
        if comps.is_empty() {
            // `.` o `./`: se reabre la propia raíz con `openat(fd, ".")` para
            // obtener una descripción de archivo nueva. Un `dup` compartiría
            // el offset del directorio y agotaría el listado tras el primer
            // `readdir`.
            let dot = cstring(std::ffi::OsStr::new("."), rel)?;
            let opened =
                unsafe { libc::openat(dir.as_raw_fd(), dot.as_ptr(), oflags | libc::O_CLOEXEC) };
            if opened < 0 {
                return Err(io_err(io::Error::last_os_error()));
            }
            let owned = unsafe { OwnedFd::from_raw_fd(opened) };
            if fstat(&owned)?.st_dev as u64 != self.dev {
                return Err(io_err(io::Error::from_raw_os_error(libc::EXDEV)));
            }
            return Ok(owned);
        }
        let last_index = comps.len() - 1;
        for (index, comp) in comps.iter().enumerate() {
            let c = cstring(comp, rel)?;
            let last = index == last_index;
            let flags = libc::O_CLOEXEC
                | libc::O_NOFOLLOW
                | if last {
                    oflags
                } else {
                    libc::O_RDONLY | libc::O_DIRECTORY
                };
            let opened = unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), flags) };
            if opened < 0 {
                return Err(io_err(io::Error::last_os_error()));
            }
            let owned = unsafe { OwnedFd::from_raw_fd(opened) };
            // NO_XDEV: ningún componente puede estar en otro dispositivo.
            if fstat(&owned)?.st_dev as u64 != self.dev {
                return Err(io_err(io::Error::from_raw_os_error(libc::EXDEV)));
            }
            if last {
                return Ok(owned);
            }
            dir = owned;
        }
        unreachable!("comps es no vacío y el último retorna")
    }
}

fn is_regular(st: &libc::stat) -> bool {
    st.st_mode & libc::S_IFMT == libc::S_IFREG
}

/// Lee `.git/HEAD` solo en la raíz fijada y solo si es regular.
pub fn git_head(root: &Root) -> io::Result<GitState> {
    let pinned =
        match root.openat_confined(Path::new(".git/HEAD"), libc::O_RDONLY | libc::O_NONBLOCK) {
            Ok(fd) => fd,
            Err(_) => return Ok(GitState::Absent),
        };
    let st = fstat(&pinned).map_err(|err| match err {
        FilesError::Io(err) => err,
        other => io::Error::other(other),
    })?;
    if !is_regular(&st) {
        return Ok(GitState::Absent);
    }
    let cap = MAX_GIT_BYTES + 1;
    let mut buf = Vec::with_capacity(cap);
    std::fs::File::from(pinned)
        .take(cap as u64)
        .read_to_end(&mut buf)?;
    if buf.len() > MAX_GIT_BYTES {
        return Ok(GitState::Absent);
    }
    let Ok(text) = std::str::from_utf8(&buf) else {
        return Ok(GitState::Absent);
    };
    let text = text.strip_suffix('\n').unwrap_or(text);
    if let Some(name) = text.strip_prefix("ref: refs/heads/") {
        if name.is_empty() || name.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Ok(GitState::Absent);
        }
        return Ok(GitState::Branch(crate::escape_controls(name)));
    }
    if matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(GitState::Detached(text.to_owned()));
    }
    Ok(GitState::Absent)
}

/// `DIR*` propio de un fd ya confinado.
struct Dirstream {
    dir: *mut libc::DIR,
}

// El puntero es propiedad exclusiva de un hilo: el worker del cajón.
unsafe impl Send for Dirstream {}

impl Dirstream {
    fn new(fd: OwnedFd) -> Result<Self, FilesError> {
        let raw = fd.as_raw_fd();
        let dir = unsafe { libc::fdopendir(raw) };
        if dir.is_null() {
            return Err(io_err(io::Error::last_os_error()));
        }
        // `fdopendir` toma la propiedad del fd: se libera con `closedir`.
        std::mem::forget(fd);
        Ok(Self { dir })
    }

    /// Siguiente entrada, `None` al agotar (errno distingue error de fin).
    fn next_entry(&mut self) -> Option<io::Result<(OsString, EntryKind)>> {
        loop {
            unsafe {
                *libc::__error() = 0;
            }
            let entry = unsafe { libc::readdir(self.dir) };
            if entry.is_null() {
                let err = io::Error::last_os_error();
                return match err.raw_os_error() {
                    Some(0) => None,
                    _ => Some(Err(err)),
                };
            }
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            let bytes = name.to_bytes();
            if matches!(bytes, b"." | b"..") {
                continue;
            }
            let kind = match unsafe { (*entry).d_type } {
                libc::DT_REG => EntryKind::File,
                libc::DT_DIR => EntryKind::Directory,
                libc::DT_LNK => EntryKind::Symlink,
                _ => EntryKind::Other,
            };
            return Some(Ok((OsString::from_vec(bytes.to_vec()), kind)));
        }
    }
}

impl Drop for Dirstream {
    fn drop(&mut self) {
        if !self.dir.is_null() {
            unsafe { libc::closedir(self.dir) };
        }
    }
}

/// Listado lazy de un directorio: entradas acotadas con flag de truncado.
pub struct Scan {
    dir: Dirstream,
    limit: usize,
    scanned: usize,
    truncated: bool,
    done: bool,
}

impl Scan {
    /// Siguiente entrada del directorio (lazy); `None` al agotar el
    /// directorio o el tope de escaneo.
    pub fn next_entry(&mut self) -> Option<io::Result<Entry>> {
        if self.done {
            return None;
        }
        let de = match self.dir.next_entry() {
            Some(Ok(de)) => de,
            Some(Err(err)) => {
                self.done = true;
                return Some(Err(err));
            }
            None => {
                self.done = true;
                return None;
            }
        };
        if self.scanned >= self.limit {
            self.truncated = true;
            self.done = true;
            return None;
        }
        self.scanned += 1;
        Some(Ok(Entry {
            name: de.0,
            kind: de.1,
        }))
    }

    /// Después de agotar `next_entry()`, indica si había más entradas que el tope.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Entradas ya escaneadas.
    pub fn scanned(&self) -> usize {
        self.scanned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_root(name: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("flux-files-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_rel(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn raiz_fija_aunque_se_reemplace_su_path() {
        let run = temp_root("raiz-fija");
        let base = run.join("root");
        write_rel(&base, "a.txt", b"hola");
        let root = Root::open(&base).unwrap();
        std::fs::rename(&base, run.join("moved")).unwrap();
        write_rel(&base, "a.txt", b"replacement");
        assert_eq!(root.preview(Path::new("a.txt")).unwrap().bytes, b"hola");
        let mut scan = root.scan(Path::new(".")).unwrap();
        assert_eq!(scan.next_entry().unwrap().unwrap().name, "a.txt");
        assert!(scan.next_entry().is_none());
        let _ = std::fs::remove_dir_all(run);
    }

    #[test]
    fn rutas_escaladas_rechazadas() {
        let dir = temp_root("rutas");
        write_rel(&dir, "a.txt", b"x");
        let root = Root::open(&dir).unwrap();
        assert!(matches!(
            root.preview(Path::new("/etc/hosts")),
            Err(FilesError::BadPath(_))
        ));
        assert!(matches!(
            root.preview(Path::new("../secreto")),
            Err(FilesError::BadPath(_))
        ));
        assert!(matches!(
            root.scan(Path::new("/abs")),
            Err(FilesError::BadPath(_))
        ));
        assert!(matches!(
            root.preview(Path::new("")),
            Err(FilesError::BadPath(_))
        ));
        assert!(root.preview(Path::new("./a.txt")).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn symlink_intermedio_no_se_sigue() {
        let run = temp_root("symlink-intermedio");
        let base = run.join("root");
        write_rel(&base, "a.txt", b"x");
        write_rel(&run, "outside.txt", b"fuera");
        symlink(&run, base.join("link")).unwrap();
        let root = Root::open(&base).unwrap();
        assert!(root.preview(Path::new("link/outside.txt")).is_err());
        assert!(root.preview(Path::new("link")).is_err());
        let _ = std::fs::remove_dir_all(run);
    }

    #[test]
    fn preview_trunca_en_frontera_y_escapa() {
        let dir = temp_root("preview");
        write_rel(&dir, "big.txt", &vec![b'a'; MAX_PREVIEW_BYTES + 10]);
        write_rel(&dir, "bin.txt", b"a\0b");
        let root = Root::open(&dir).unwrap();
        let big = root.preview(Path::new("big.txt")).unwrap();
        assert!(big.truncated);
        assert_eq!(big.bytes.len(), MAX_PREVIEW_BYTES);
        assert_eq!(big.kind, ContentKind::Utf8);
        let bin = root.preview(Path::new("bin.txt")).unwrap();
        assert_eq!(bin.kind, ContentKind::Binary);
        assert!(bin.text().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn git_head_lee_rama() {
        let dir = temp_root("git");
        write_rel(&dir, ".git/HEAD", b"ref: refs/heads/main\n");
        let root = Root::open(&dir).unwrap();
        assert_eq!(
            git_head(&root).unwrap(),
            GitState::Branch("main".to_string())
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scan_acotado_y_con_symlinks_sin_seguir() {
        let dir = temp_root("scan");
        write_rel(&dir, "a.txt", b"x");
        write_rel(&dir, "sub/b.txt", b"y");
        symlink(dir.join("a.txt"), dir.join("link")).unwrap();
        let root = Root::open(&dir).unwrap();
        let mut scan = root.scan_with_limit(Path::new("."), 2).unwrap();
        let mut names = Vec::new();
        let mut truncated = false;
        while let Some(entry) = scan.next_entry() {
            match entry {
                Ok(entry) => names.push(entry.name.to_str().unwrap().to_string()),
                Err(_) => {
                    truncated = true;
                    break;
                }
            }
        }
        truncated |= scan.truncated();
        assert!(truncated, "el tope de 2 entradas debe truncar");
        assert_eq!(names.len(), 2);
        // El symlink aparece como symlink sin abrirse.
        let mut scan = root.scan(Path::new(".")).unwrap();
        let mut kinds = std::collections::HashMap::new();
        while let Some(Ok(entry)) = scan.next_entry() {
            kinds.insert(entry.name.to_string_lossy().to_string(), entry.kind);
        }
        assert_eq!(kinds.get("link"), Some(&EntryKind::Symlink));
        let _ = std::fs::remove_dir_all(dir);
    }
}
