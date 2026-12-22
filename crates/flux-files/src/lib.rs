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
use std::path::{Component, Path};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
pub use linux::{Root, Scan, git_head};
#[cfg(target_os = "macos")]
pub use macos::{Root, Scan, git_head};

/// Límite real de bytes de un preview: se leen como mucho `MAX+1` (el byte
/// extra detecta el truncado sin leer el archivo completo).
pub const MAX_PREVIEW_BYTES: usize = 64 * 1024;

/// Tope de entradas escaneadas por listado: al agotarse, el escaneo se
/// detiene y marca truncado (no se lee el árbol completo).
pub const MAX_SCAN_ENTRIES: usize = 4096;

#[cfg(target_os = "linux")]
pub mod watch;
#[cfg(target_os = "macos")]
#[path = "watch_macos.rs"]
pub mod watch;

pub use watch::{WatchEvents, Watcher};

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
#[cfg(all(test, target_os = "linux"))]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
