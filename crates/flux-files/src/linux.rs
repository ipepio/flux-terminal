//! Implementación Linux: `openat2` con resolución confinada
//! (`RESOLVE_BENEATH | NO_SYMLINKS | NO_MAGICLINKS | NO_XDEV`), fijado con
//! `O_PATH` y reapertura segura vía `/proc/self/fd`.

use std::ffi::OsString;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use rustix::fd::{AsFd, OwnedFd};
use rustix::fs::{
    AtFlags, Dir, FileType, Mode, OFlags, PROC_SUPER_MAGIC, ResolveFlags, Stat, fstatfs, open,
    openat, openat2, statat,
};
use rustix::io::{Errno, read};

use crate::{
    ContentKind, Entry, EntryKind, FilesError, GitState, MAX_GIT_BYTES, MAX_PREVIEW_BYTES,
    MAX_SCAN_ENTRIES, Preview, validate_rel,
};

/// Resolución obligatoria de `openat2`: sin salir de la raíz, sin seguir
/// symlinks (intermedios ni final), sin magic links y sin cruzar dispositivos.
fn resolve_flags() -> ResolveFlags {
    ResolveFlags::BENEATH
        | ResolveFlags::NO_SYMLINKS
        | ResolveFlags::NO_MAGICLINKS
        | ResolveFlags::NO_XDEV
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

fn entry_kind(file_type: FileType) -> EntryKind {
    match file_type {
        FileType::RegularFile => EntryKind::File,
        FileType::Directory => EntryKind::Directory,
        FileType::Symlink => EntryKind::Symlink,
        _ => EntryKind::Other,
    }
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
        return Ok(GitState::Branch(crate::escape_controls(name)));
    }
    if matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(GitState::Detached(text.to_owned()));
    }
    Ok(GitState::Absent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TEST_LOCK;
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
