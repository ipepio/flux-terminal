//! Flux P3.1: núcleo de lectura confinada de archivos (`flux-files`).
//!
//! La raíz de directorio se fija de forma explícita como `OwnedFd` y todas
//! las aperturas posteriores son relativas, con `openat2` y
//! `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS |
//! RESOLVE_NO_XDEV`; si el kernel no soporta `openat2` se reporta
//! `UnsupportedKernel`, sin fallback deliberado.
//!
//! El listado es lazy y directo sobre el directorio (`Dir`), con tope de
//! escaneo y flag de truncado: nunca se lee el árbol completo. El preview
//! alcanza exclusivamente a archivos regulares y siempre desde el MISMO
//! objeto fijado: `O_PATH` + `fstat` (nunca se abre una FIFO ni un
//! dispositivo) + reapertura segura vía `/proc/self/fd/N`, verificando que
//! el enlace sea de procfs y que dev/inode coincidan con el objeto fijado;
//! sustituir el nombre después de abrir no cambia el objeto previeweado.
//!
//! Los bytes leídos tienen un límite real (`MAX_PREVIEW_BYTES` + `take(MAX+1)`
//! para detectar truncado) y se distinguen UTF-8, controles, binario y
//! truncado. El contenido nunca se ejecuta (ni HTML) ni se entrega con
//! controles activos: [`Preview::text`] escapa los controles.

use std::ffi::OsString;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path};

use rustix::fd::{AsFd, OwnedFd};
use rustix::fs::{
    AtFlags, Dir, FileType, Mode, OFlags, PROC_SUPER_MAGIC, ResolveFlags, Stat, fstatfs, open,
    openat, openat2, statat,
};
use rustix::io::{Errno, read};

/// Límite real de bytes de un preview: se leen como mucho `MAX+1` (el byte
/// extra detecta el truncado sin leer el archivo completo).
pub const MAX_PREVIEW_BYTES: usize = 64 * 1024;

/// Tope de entradas escaneadas por listado: al agotarse, el escaneo se
/// detiene y marca truncado (no se lee el árbol completo).
pub const MAX_SCAN_ENTRIES: usize = 4096;

pub mod watch;

pub use watch::{WatchEvents, Watcher};

/// Resolución obligatoria de `openat2`: sin salir de la raíz, sin seguir
/// symlinks (intermedios ni final), sin magic links y sin cruzar dispositivos.
fn resolve_flags() -> ResolveFlags {
    ResolveFlags::BENEATH
        | ResolveFlags::NO_SYMLINKS
        | ResolveFlags::NO_MAGICLINKS
        | ResolveFlags::NO_XDEV
}

/// Errores del núcleo de lectura confinada.
#[derive(Debug)]
pub enum FilesError {
    /// Ruta absoluta, con `..` o no relativa: la raíz se fija por API
    /// explícita y el resto de rutas son relativas a ella.
    BadPath(String),
    /// El kernel no soporta `openat2`: sin fallback deliberado.
    UnsupportedKernel,
    /// La entrada no es un archivo regular (symlink, FIFO, dispositivo…).
    NotRegular,
    /// `/proc/self/fd` no expone el enlace mágico esperado: sin reapertura
    /// segura del objeto fijado.
    NoProcfs,
    /// La reapertura vía procfs no conserva el mismo dev/inode del objeto
    /// fijado con `O_PATH`.
    InodeMismatch,
    /// Error del sistema operativo subyacente.
    Io(io::Error),
}

impl std::fmt::Display for FilesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadPath(path) => write!(f, "ruta no relativa a la raíz: {path:?}"),
            Self::UnsupportedKernel => write!(f, "el kernel no soporta openat2"),
            Self::NotRegular => write!(f, "la entrada no es un archivo regular"),
            Self::NoProcfs => write!(f, "/proc/self/fd no es procfs con enlace mágico"),
            Self::InodeMismatch => write!(f, "la reapertura no conserva dev/inode"),
            Self::Io(err) => write!(f, "error de E/S: {err}"),
        }
    }
}

impl std::error::Error for FilesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for FilesError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Raíz de directorio fijada: todas las operaciones son relativas a este fd.
#[derive(Debug)]
pub struct Root {
    fd: OwnedFd,
}

impl Root {
    /// Fija la raíz de forma explícita (ruta absoluta o relativa al cwd del
    /// proceso en el momento de la llamada; después el cwd no se usa).
    pub fn open(path: &Path) -> Result<Self, FilesError> {
        let fd = open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY,
            Mode::empty(),
        )
        .map_err(io_err)?;
        Ok(Self { fd })
    }

    /// Listado lazy de un directorio relativo, con el tope global de escaneo.
    pub fn scan(&self, path: &Path) -> Result<Scan, FilesError> {
        self.scan_with_limit(path, MAX_SCAN_ENTRIES)
    }

    /// Listado lazy con un tope de escaneo explícito (para pruebas y para
    /// acotar directorios grandes sin leer el árbol completo).
    pub fn scan_with_limit(&self, path: &Path, limit: usize) -> Result<Scan, FilesError> {
        validate_rel(path)?;
        let fd = self.openat_resolve(path, OFlags::RDONLY | OFlags::DIRECTORY)?;
        let dir = Dir::new(fd).map_err(io_err)?;
        Ok(Scan {
            dir,
            limit: limit.min(MAX_SCAN_ENTRIES),
            scanned: 0,
            truncated: false,
            done: false,
        })
    }

    /// Preview de un archivo regular del MISMO objeto fijado: `O_PATH` +
    /// `fstat` + reapertura segura vía `/proc/self/fd/N`. Nunca abre una
    /// FIFO ni un dispositivo ni sigue symlinks.
    pub fn preview(&self, path: &Path) -> Result<Preview, FilesError> {
        validate_rel(path)?;
        // O_PATH: no bloquea con FIFO/dispositivo y no sigue el symlink final.
        // El kernel rehúsa resolver symlinks (final o intermedio): la
        // entrada no es un archivo regular previeweable sin seguirlos.
        let pinned = match self.openat_resolve(path, OFlags::PATH) {
            Ok(fd) => fd,
            Err(FilesError::Io(err)) if err.raw_os_error() == Some(Errno::LOOP.raw_os_error()) => {
                return Err(FilesError::NotRegular);
            }
            Err(other) => return Err(other),
        };
        let st = fstat_of(&pinned)?;
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            return Err(FilesError::NotRegular);
        }
        let reopened = reopen_pinned(&pinned)?;
        // El byte extra solo detecta que queda más contenido.
        let cap = MAX_PREVIEW_BYTES + 1;
        let mut buf = vec![0u8; cap];
        let mut filled = 0usize;
        while filled < cap {
            match read(&reopened, &mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(Errno::INTR) => continue,
                Err(err) => return Err(FilesError::Io(err.into())),
            }
        }
        let truncated = filled > MAX_PREVIEW_BYTES;
        buf.truncate(filled.min(MAX_PREVIEW_BYTES));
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

    /// Apertura relativa confinada en error de E/S: la usa el watcher
    /// (mismo `openat2` resuelto, sin fallback).
    pub(crate) fn openat_confined(&self, rel: &Path, oflags: OFlags) -> io::Result<OwnedFd> {
        self.openat_resolve(rel, oflags).map_err(io::Error::other)
    }

    /// Apertura relativa obligatoria con `openat2` y la resolución completa;
    /// Si el syscall falla, no se intenta una resolución menos estricta.
    fn openat_resolve(&self, rel: &Path, oflags: OFlags) -> Result<OwnedFd, FilesError> {
        match openat2(
            &self.fd,
            rel,
            oflags | OFlags::CLOEXEC,
            Mode::empty(),
            resolve_flags(),
        ) {
            Ok(fd) => Ok(fd),
            Err(Errno::NOSYS) => Err(FilesError::UnsupportedKernel),
            Err(err) => Err(FilesError::Io(err.into())),
        }
    }
}

/// Fija el directorio procfs antes de seguir el enlace numérico. No se
/// vuelve a resolver `/proc/self/fd` por nombre entre verificación y apertura.
/// Se supone que el sistema provee un procfs del proceso, no se protege
/// frente a un administrador que pueda sustituir los mounts del proceso.
fn reopen_pinned(pinned: &OwnedFd) -> Result<OwnedFd, FilesError> {
    let proc_dir = open(
        "/proc/self/fd",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| FilesError::NoProcfs)?;
    reopen_from_proc_dir(&proc_dir, pinned)
}

fn reopen_from_proc_dir(proc_dir: &OwnedFd, pinned: &OwnedFd) -> Result<OwnedFd, FilesError> {
    if fstatfs(proc_dir).map_err(io_err)?.f_type != PROC_SUPER_MAGIC {
        return Err(FilesError::NoProcfs);
    }
    let pinned_st = fstat_of(pinned)?;
    if FileType::from_raw_mode(pinned_st.st_mode) != FileType::RegularFile {
        return Err(FilesError::NotRegular);
    }
    let link = pinned.as_fd().as_raw_fd().to_string();
    let lst = statat(proc_dir, link.as_str(), AtFlags::SYMLINK_NOFOLLOW).map_err(io_err)?;
    if FileType::from_raw_mode(lst.st_mode) != FileType::Symlink {
        return Err(FilesError::NoProcfs);
    }
    let reopened = openat(
        proc_dir,
        link.as_str(),
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io_err)?;
    let st = fstat_of(&reopened)?;
    if st.st_dev != pinned_st.st_dev
        || st.st_ino != pinned_st.st_ino
        || FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
    {
        return Err(FilesError::InodeMismatch);
    }
    Ok(reopened)
}

fn fstat_of(fd: &OwnedFd) -> Result<Stat, FilesError> {
    rustix::fs::fstat(fd).map_err(io_err)
}

/// Convierte un `Errno` de rustix en el error de E/S del núcleo.
fn io_err(err: Errno) -> FilesError {
    FilesError::Io(err.into())
}

/// Valida que la ruta sea relativa y sin componentes de escape: la raíz se
/// fija por API explícita y el resto se resuelve debajo de ella.
pub(crate) fn validate_rel(path: &Path) -> Result<(), FilesError> {
    let bad = || FilesError::BadPath(path.display().to_string());
    if path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(bad());
    }
    if path.is_absolute() {
        return Err(bad());
    }
    for comp in path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return Err(bad()),
        }
    }
    Ok(())
}

/// Listado lazy de un directorio: entradas acotadas con flag de truncado.
pub struct Scan {
    dir: Dir,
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
        loop {
            let de = match self.dir.read() {
                Some(Ok(de)) => de,
                Some(Err(err)) => {
                    self.done = true;
                    return Some(Err(err.into()));
                }
                None => {
                    self.done = true;
                    return None;
                }
            };
            let bytes = de.file_name().to_bytes();
            if matches!(bytes, b"." | b"..") {
                continue;
            }
            if self.scanned >= self.limit {
                self.truncated = true;
                self.done = true;
                return None;
            }
            self.scanned += 1;
            // d_type desconocido queda como Other, sin consultar otro objeto.
            return Some(Ok(Entry {
                name: OsString::from_vec(bytes.to_vec()),
                kind: entry_kind(de.file_type()),
            }));
        }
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

/// Entrada de listado: nombre sin pérdida (`OsString`) y clase de entrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub kind: EntryKind,
}

/// Clase de una entrada del listado (los symlinks se muestran sin abrirlos).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

fn entry_kind(file_type: FileType) -> EntryKind {
    match file_type {
        FileType::RegularFile => EntryKind::File,
        FileType::Directory => EntryKind::Directory,
        FileType::Symlink => EntryKind::Symlink,
        _ => EntryKind::Other,
    }
}

/// Preview acotado de un archivo regular del objeto fijado.
#[derive(Debug, Clone)]
pub struct Preview {
    /// Tamaño del objeto al fijarlo (`fstat`), sin truncar.
    pub size: u64,
    /// Bytes entregados: como mucho `MAX_PREVIEW_BYTES`.
    pub bytes: Vec<u8>,
    /// Clasificación del contenido leido.
    pub kind: ContentKind,
    /// El contenido supera el límite real de bytes.
    pub truncated: bool,
}

/// Clasificación del contenido de un preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    /// UTF-8 válido (puede contener controles: ver [`Preview::text`]).
    Utf8,
    /// No UTF-8 válido: binario, nunca se entrega como texto.
    Binary,
}

impl Preview {
    /// Texto para la UI: solo de contenido UTF-8 y con los controles
    /// escapados (nunca controles activos; el HTML llega literal).
    pub fn text(&self) -> Option<String> {
        match self.kind {
            ContentKind::Utf8 => std::str::from_utf8(&self.bytes).ok().map(escape_controls),
            ContentKind::Binary => None,
        }
    }
}

/// Tope de texto de `.git/HEAD` (limitado y saneado).
pub const MAX_GIT_BYTES: usize = 256;

/// Estado Git pasivo en la raíz fijada: rama, detached o ausente. Nunca se
/// invoca Git ni se promete status/diff completo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitState {
    Absent,
    Branch(String),
    Detached(String),
}

/// Lee `.git/HEAD` solo en la raíz fijada y solo si es regular: los worktree
/// que redirigen con `.git` como archivo (o symlink) no se leen. El texto se
/// limita y sanea (controles escapados).
pub fn git_head(root: &Root) -> io::Result<GitState> {
    // O_PATH does not open a FIFO or device for I/O. Resolution rejects
    // symlinks at either component and does not consult gitdir redirects.
    let pinned = match root.openat_confined(Path::new(".git/HEAD"), OFlags::PATH) {
        Ok(fd) => fd,
        Err(_) => return Ok(GitState::Absent),
    };
    let head = match reopen_pinned(&pinned) {
        Ok(fd) => fd,
        Err(FilesError::NotRegular) => return Ok(GitState::Absent),
        Err(err) => return Err(io::Error::other(err)),
    };
    let cap = MAX_GIT_BYTES + 1;
    let mut buf = vec![0u8; cap];
    let mut filled = 0usize;
    while filled < cap {
        match rustix::io::read(&head, &mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        }
    }
    if filled > MAX_GIT_BYTES {
        return Ok(GitState::Absent);
    }
    let Ok(text) = std::str::from_utf8(&buf[..filled]) else {
        return Ok(GitState::Absent);
    };
    let text = text.strip_suffix('\n').unwrap_or(text);
    if let Some(name) = text.strip_prefix("ref: refs/heads/") {
        if name.is_empty() || name.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Ok(GitState::Absent);
        }
        return Ok(GitState::Branch(escape_controls(name)));
    }
    if matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(GitState::Detached(text.to_owned()));
    }
    Ok(GitState::Absent)
}

/// Conserva solo newline como estructura. Hace visibles los controles C0/C1
/// y de dirección Unicode para que el preview no altere la presentación.
pub fn escape_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() && c != '\n' {
            out.push_str(&format!("\\x{:02x}", c as u32));
        } else if matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// Lock global de pruebas: serializa las pruebas de `flux-files` para que el
/// conteo de fds y los directorios temporales no se vean alterados por
/// pruebas en paralelo.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::fs::CWD;
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_root(name: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("flux-files-{}-{}-{n}", name, std::process::id()));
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
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let run = temp_root("raiz-fija");
        let base = run.join("root");
        write_rel(&base, "a.txt", b"hola");
        let root = Root::open(&base).unwrap();
        std::fs::rename(&base, run.join("moved")).unwrap();
        write_rel(&base, "a.txt", b"replacement");
        write_rel(&base, "bad.txt", b"outside original");
        assert_eq!(root.preview(Path::new("a.txt")).unwrap().bytes, b"hola");
        let mut scan = root.scan(Path::new(".")).unwrap();
        assert_eq!(scan.next_entry().unwrap().unwrap().name, "a.txt");
        assert!(scan.next_entry().is_none());
        std::fs::remove_dir_all(run).unwrap();
    }

    /// Rutas absolutas, con `..` y vacías se rechazan; las relativas
    /// aceptan `.` como componente.
    #[test]
    fn rutas_escaladas_rechazadas() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = temp_root("rutas");
        write_rel(&root, "a.txt", b"x");
        let root = Root::open(&root).unwrap();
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
        // `.` es relativo y válido.
        assert!(root.preview(Path::new("./a.txt")).is_ok());
    }

    /// Un symlink intermedio no se sigue: la apertura falla aunque el
    /// destino esté fuera de la raíz.
    #[test]
    fn symlink_intermedio_no_se_sigue() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let run = temp_root("symlink-intermedio");
        let root = run.join("root");
        let outside = run.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        write_rel(&outside, "secreto.txt", b"no");
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let root = Root::open(&root).unwrap();
        assert!(root.preview(Path::new("link/secreto.txt")).is_err());
        assert!(root.scan(Path::new("link")).is_err());
    }

    /// El symlink final se muestra en el listado pero nunca se abre: el
    /// preview reporta `NotRegular`.
    #[test]
    fn symlink_final_se_muestra_sin_abrir() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("symlink-final");
        write_rel(&root_dir, "target.txt", b"contenido");
        std::os::unix::fs::symlink(root_dir.join("target.txt"), root_dir.join("link")).unwrap();
        let root = Root::open(&root_dir).unwrap();
        let mut scan = root.scan(Path::new(".")).unwrap();
        let mut saw_symlink = false;
        while let Some(entry) = scan.next_entry() {
            let entry = entry.unwrap();
            if entry.name == OsStr::new("link") {
                saw_symlink = true;
                assert_eq!(entry.kind, EntryKind::Symlink);
            }
        }
        assert!(saw_symlink);
        assert!(matches!(
            root.preview(Path::new("link")),
            Err(FilesError::NotRegular)
        ));
        // El destino sigue intacto: nunca se abrió a través del enlace.
        assert_eq!(
            std::fs::read(root_dir.join("target.txt")).unwrap(),
            b"contenido"
        );
    }

    /// Una FIFO no bloquea el preview: se reporta `NotRegular` sin abrir.
    #[test]
    fn fifo_no_bloquea() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("fifo");
        rustix::fs::mkfifoat(CWD, root_dir.join("fifo"), Mode::from_bits_retain(0o600)).unwrap();
        let root = Root::open(&root_dir).unwrap();
        assert!(matches!(
            root.preview(Path::new("fifo")),
            Err(FilesError::NotRegular)
        ));
    }

    /// Sustituir el nombre después de abrir no cambia el objeto: la
    /// reapertura vía procfs conserva dev/inode y el contenido original.
    #[test]
    fn sustitucion_de_nombre_conserva_objeto() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("sustitucion");
        write_rel(&root_dir, "a.txt", b"original");
        let root = Root::open(&root_dir).unwrap();
        let pinned = root
            .openat_resolve(Path::new("a.txt"), OFlags::PATH)
            .unwrap();
        let before = fstat_of(&pinned).unwrap();
        std::fs::rename(root_dir.join("a.txt"), root_dir.join("b.txt")).unwrap();
        write_rel(&root_dir, "a.txt", b"new data");
        assert!(matches!(
            reopen_from_proc_dir(&root.fd, &pinned),
            Err(FilesError::NoProcfs)
        ));
        let reopened = reopen_pinned(&pinned).unwrap();
        let after = fstat_of(&reopened).unwrap();
        assert_eq!(after.st_dev, before.st_dev);
        assert_eq!(after.st_ino, before.st_ino);
        let mut buf = [0u8; 8];
        let n = read(&reopened, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"original");
    }

    /// Permisos denegados se reportan como error de E/S (cuando el proceso
    /// no es root).
    #[test]
    fn permisos_denegados() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if rustix::process::geteuid() == rustix::process::Uid::ROOT {
            return; // root ignora los modos: nada que comprobar.
        }
        let root_dir = temp_root("permisos");
        let path = write_rel(&root_dir, "privado.txt", b"x");
        let root = Root::open(&root_dir).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o000))
            .unwrap();
        let err = root.preview(Path::new("privado.txt")).unwrap_err();
        assert!(
            matches!(&err, FilesError::Io(e) if e.kind() == io::ErrorKind::PermissionDenied),
            "esperado EACCES, recibido: {err:?}"
        );
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .unwrap();
    }

    /// Límite real de bytes: el preview trunca con `MAX+1` y reporta el
    /// tamaño completo del objeto.
    #[test]
    fn tamano_y_truncado() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("tamano");
        let big = vec![b'a'; MAX_PREVIEW_BYTES + 10];
        write_rel(&root_dir, "big.bin", &big);
        write_rel(&root_dir, "small.txt", b"corto");
        let root = Root::open(&root_dir).unwrap();
        let preview = root.preview(Path::new("big.bin")).unwrap();
        assert!(preview.truncated);
        assert_eq!(preview.bytes.len(), MAX_PREVIEW_BYTES);
        assert_eq!(preview.size, (MAX_PREVIEW_BYTES + 10) as u64);
        let preview = root.preview(Path::new("small.txt")).unwrap();
        assert!(!preview.truncated);
        assert_eq!(preview.bytes, b"corto");
        assert_eq!(preview.size, 5);
    }

    /// UTF-8, controles y binario se distinguen; los controles se escapan en
    /// `text()` y el HTML llega literal.
    #[test]
    fn contenido_clasificado_y_controles_escapados() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("contenido");
        write_rel(
            &root_dir,
            "utf8.txt",
            "<script>alert(1)</script>\n".as_bytes(),
        );
        write_rel(
            &root_dir,
            "ctrl.txt",
            "\x1b[31mrojo\x07\t\r\u{202e}".as_bytes(),
        );
        let unicode = "x".repeat(MAX_PREVIEW_BYTES - 1) + "界";
        write_rel(&root_dir, "truncated.txt", unicode.as_bytes());
        write_rel(&root_dir, "bin.bin", &[0xff, 0xfe, 0x00, 0x01]);
        let root = Root::open(&root_dir).unwrap();

        let utf8 = root.preview(Path::new("utf8.txt")).unwrap();
        assert_eq!(utf8.kind, ContentKind::Utf8);
        // HTML literal: se conserva byte a byte, sin ejecutar ni interpretar.
        assert_eq!(utf8.text().unwrap(), "<script>alert(1)</script>\n");

        let ctrl = root.preview(Path::new("ctrl.txt")).unwrap();
        assert_eq!(ctrl.kind, ContentKind::Utf8);
        assert_eq!(
            ctrl.text().unwrap(),
            "\\x1b[31mrojo\\x07\\x09\\x0d\\u{202e}"
        );
        let truncated = root.preview(Path::new("truncated.txt")).unwrap();
        assert!(truncated.truncated);
        assert_eq!(truncated.text().unwrap().len(), MAX_PREVIEW_BYTES - 1);

        let bin = root.preview(Path::new("bin.bin")).unwrap();
        assert_eq!(bin.kind, ContentKind::Binary);
        assert!(bin.text().is_none());
    }

    /// Listado lazy con tope: se detiene en el límite y marca truncado sin
    /// leer el árbol completo.
    #[test]
    fn listado_lazy_con_tope() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("listado");
        for i in 0..6 {
            write_rel(&root_dir, &format!("dir/f{i}.txt"), b"x");
        }
        let root = Root::open(&root_dir).unwrap();
        let mut scan = root.scan_with_limit(Path::new("dir"), 2).unwrap();
        let mut names = Vec::new();
        while let Some(entry) = scan.next_entry() {
            names.push(entry.unwrap().name);
        }
        assert_eq!(names.len(), 2);
        assert!(scan.truncated());
        assert_eq!(scan.scanned(), 2);
        // Sin tope artificial: todas las entradas, sin truncado.
        let mut full = root.scan_with_limit(Path::new("dir"), 6).unwrap();
        let mut count = 0;
        while let Some(entry) = full.next_entry() {
            entry.unwrap();
            count += 1;
        }
        assert_eq!(count, 6);
        assert!(!full.truncated());
    }

    /// El listado distingue directorio, archivo y symlink sin abrir nada.
    #[test]
    fn listado_clases_de_entrada() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root_dir = temp_root("clases");
        write_rel(&root_dir, "sub/a.txt", b"x");
        std::os::unix::fs::symlink(root_dir.join("sub/a.txt"), root_dir.join("link")).unwrap();
        let root = Root::open(&root_dir).unwrap();
        let mut scan = root.scan(Path::new(".")).unwrap();
        let mut kinds = Vec::new();
        while let Some(entry) = scan.next_entry() {
            let entry = entry.unwrap();
            if entry.name == OsStr::new(".") {
                continue;
            }
            kinds.push((entry.name.to_string_lossy().into_owned(), entry.kind));
        }
        kinds.sort();
        assert!(kinds.contains(&("link".to_string(), EntryKind::Symlink)));
        assert!(kinds.contains(&("sub".to_string(), EntryKind::Directory)));
    }

    /// `.git/HEAD` solo en la raíz fijada y regular: rama, detached, y
    /// rechazos de redirect/symlink/falta.
    #[test]
    fn git_head_estados() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = temp_root("git");
        // Sin `.git`: ausente.
        let root = Root::open(&base).unwrap();
        assert_eq!(git_head(&root).unwrap(), GitState::Absent);

        // Rama.
        let dir = base.join("rama");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let root = Root::open(&dir).unwrap();
        assert_eq!(git_head(&root).unwrap(), GitState::Branch("main".into()));

        // Detached.
        let dir = base.join("detached");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(
            dir.join(".git/HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        let root = Root::open(&dir).unwrap();
        assert_eq!(
            git_head(&root).unwrap(),
            GitState::Detached("0123456789abcdef0123456789abcdef01234567".into())
        );

        std::fs::remove_file(dir.join(".git/HEAD")).unwrap();
        rustix::fs::mknodat(&root.fd, ".git/HEAD", FileType::Fifo, Mode::RUSR, 0).unwrap();
        assert_eq!(git_head(&root).unwrap(), GitState::Absent);
        std::fs::remove_file(dir.join(".git/HEAD")).unwrap();
        std::fs::write(
            dir.join(".git/HEAD"),
            format!("ref: refs/heads/{}", "x".repeat(MAX_GIT_BYTES)),
        )
        .unwrap();
        assert_eq!(git_head(&root).unwrap(), GitState::Absent);

        // Worktree con redirect: `.git` archivo → no se lee.
        let dir = base.join("worktree");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".git"), "gitdir: /otro/lugar\n").unwrap();
        let root = Root::open(&dir).unwrap();
        assert_eq!(git_head(&root).unwrap(), GitState::Absent);

        // `.git` symlink → el confinado lo rechaza.
        let dir = base.join("symlink-git");
        let real = base.join("git-real");
        std::fs::create_dir_all(real.join(".git")).unwrap();
        std::fs::write(real.join(".git/HEAD"), "ref: refs/heads/otro\n").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(real.join(".git"), dir.join(".git")).unwrap();
        let root = Root::open(&dir).unwrap();
        assert_eq!(git_head(&root).unwrap(), GitState::Absent);
        let _ = std::fs::remove_dir_all(&base);
    }
}
