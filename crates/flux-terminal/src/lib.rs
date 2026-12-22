//! Flux · P1.1 — núcleo de terminal nativo con PTY real (Linux).
//!
//! Stack: `alacritty_terminal` 0.26 (`tty` + `event_loop` + `term`), sin
//! backend alternativo y sin GPUI; la capa de presentación usa
//! [`TerminalHandle`]. Shell `$SHELL` (respaldo `/bin/sh`), histórico
//! acotado a [`SCROLLBACK_LINES`], entrada/resize reales, apagado sin
//! bloquear la UI.
//!
//! - Lectura del grid: [`TerminalHandle::visible_snapshot`] (celda a celda,
//!   con [`TerminalHandle::scrollback_snapshot`] acotado y
//!   [`TerminalHandle::scroll_display`] / [`TerminalHandle::scroll_to_bottom`]
//!   para desplazar el viewport sin materializar el histórico en la UI).
//!   [`TerminalHandle::grid_snapshot`] (texto plano) se conserva por
//!   compatibilidad con P0.
//! - Las respuestas a consultas de terminal (`AlacrittyEvent::PtyWrite`,
//!   p. ej. DSR/DA) se descartan: reenviarlas sin control mete bytes que
//!   genera el hijo en la cola de escritura del event loop; si la UI no lee
//!   stdin, esa cola crece sin cota (memoria sin límite). Un soporte
//!   correcto exige un presupuesto de bytes confirmado por escrituras reales
//!   de la PTY (pendiente documentado en [`EventListener`]). Los OSC de
//!   clipboard y `ColorRequest` también se descartan: no se aplican
//!   automáticamente.
//! - [`spawn_with_events`] notifica [`TerminalEvent::{Wakeup, ChildExit}`]
//!   en el hilo del event loop; el callback debe ser no bloqueante y no
//!   reentrar en el núcleo.

use std::borrow::Cow;
use std::fs::File;
use std::io;
use std::io::Write as _;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

#[cfg(target_os = "macos")]
mod cwd_macos;
mod shell;
use shell::ShellTracker;
pub use shell::{CommandBlock, ShellSnapshot, ShellSummary};

use alacritty_terminal::event::{
    Event as AlacrittyEvent, EventListener as AlacrittyEventListener, WindowSize,
};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg, State};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{self, Term, TermMode};
use alacritty_terminal::tty::{self, Shell};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

/// Histórico acotado del grid VT.
const SCROLLBACK_LINES: usize = 2000;
/// Shell de respaldo cuando `$SHELL` no existe o está vacío.
const FALLBACK_SHELL: &str = "/bin/sh";
/// Límites de geometría: evitan cero, conversiones truncadas y desbordes.
const MIN_COLUMNS: usize = 2;
const MAX_COLUMNS: usize = 1024;
const MIN_ROWS: usize = 1;
const MAX_ROWS: usize = 512;

/// Geometría del núcleo.
#[derive(Clone, Copy, Debug)]
pub struct CoreDimensions {
    pub columns: usize,
    pub rows: usize,
}

impl CoreDimensions {
    pub fn new(columns: usize, rows: usize) -> Self {
        Self {
            columns: columns.clamp(MIN_COLUMNS, MAX_COLUMNS),
            rows: rows.clamp(MIN_ROWS, MAX_ROWS),
        }
    }
}

impl Default for CoreDimensions {
    fn default() -> Self {
        Self::new(80, 24)
    }
}

impl Dimensions for CoreDimensions {
    fn total_lines(&self) -> usize {
        SCROLLBACK_LINES + self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// Color de una celda, sin exponer tipos de Alacritty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellColor {
    /// Color por defecto (foreground/background del tema).
    Default,
    /// Color ANSI indexado `0..=255`; los nombres ANSI 0..15 se conservan
    /// como su índice.
    Indexed(u8),
    /// Color directo de 24 bits.
    Rgb(u8, u8, u8),
}

/// Flags de estilo de una celda.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub struct CellStyle {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub double_underline: bool,
    pub curly_underline: bool,
    pub dotted_underline: bool,
    pub dashed_underline: bool,
    pub inverse: bool,
    pub hidden: bool,
    pub strikeout: bool,
    /// La línea terminó con salto de línea automático (wrap de la VT).
    pub wrapped: bool,
}

/// Una celda del grid.
///
/// El carácter base va en `base`; los combinantes (zero-width) solo
/// reservan heap cuando existen, así que celdas vacías, ASCII o espacios no
/// alocan por celda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotCell {
    /// Carácter base (espacio en celdas vacías).
    pub base: char,
    /// Combinantes que siguen al carácter base, en orden; `None` si no hay.
    pub combining: Option<Box<[char]>>,
    pub fg: CellColor,
    pub bg: CellColor,
    pub style: CellStyle,
    /// Primera columna de un carácter de ancho doble (CJK, emoji...).
    pub wide: bool,
    /// Celda espaciadora de un carácter de ancho doble: no se pinta sola.
    pub wide_spacer: bool,
    /// Espaciador inicial de un carácter de ancho doble que empieza en la
    /// fila anterior (wrap de carácter ancho).
    pub leading_wide_spacer: bool,
}

/// Forma del cursor de texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    HollowBlock,
    Hidden,
}

/// Modos VT relevantes para la capa de presentación.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalMode {
    pub show_cursor: bool,
    pub app_cursor: bool,
    pub app_keypad: bool,
    /// Rastreo de ratón (click, motion o drag).
    pub mouse_tracking: bool,
    /// 1000: click; 1002: drag; 1003: todo movimiento.
    pub mouse_click: bool,
    pub mouse_drag: bool,
    pub mouse_motion: bool,
    pub mouse_sgr: bool,
    /// 1007: rueda en pantalla alternativa como flechas.
    pub alternate_scroll: bool,
    pub bracketed_paste: bool,
    /// Pantalla alternativa activa (`?1049`).
    pub alt_screen: bool,
    pub insert_mode: bool,
    pub origin_mode: bool,
    pub vi_mode: bool,
}

/// Paleta mínima que la VT responde a consultas de color (OSC 10/11/4).
/// Los valores por defecto coinciden con el tema flux-dark; la UI los
/// actualiza al aplicar la configuración.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalPalette {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub colors: [[u8; 3]; 16],
}

impl Default for TerminalPalette {
    fn default() -> Self {
        Self {
            foreground: [0xd9, 0xdb, 0xe1],
            background: [0x11, 0x12, 0x14],
            cursor: [0xa9, 0xa0, 0xf7],
            colors: [
                [0x18, 0x19, 0x1c],
                [0xe2, 0xa1, 0xa0],
                [0x99, 0xce, 0xaa],
                [0xe5, 0xc2, 0x8d],
                [0x89, 0xa7, 0xe0],
                [0xc2, 0xa5, 0xed],
                [0x8e, 0xc5, 0xcf],
                [0xd9, 0xdb, 0xe1],
                [0x57, 0x5c, 0x69],
                [0xf0, 0xb3, 0xb2],
                [0xb1, 0xe2, 0xc0],
                [0xf2, 0xd5, 0xa3],
                [0xa9, 0xc2, 0xf5],
                [0xd4, 0xbe, 0xff],
                [0xa7, 0xdc, 0xe6],
                [0xf1, 0xf1, 0xf4],
            ],
        }
    }
}

impl TerminalPalette {
    fn resolve(&self, index: usize) -> Option<Rgb> {
        let rgb = match index {
            0..=15 => self.colors[index],
            i if i == NamedColor::Foreground as usize => self.foreground,
            i if i == NamedColor::Background as usize => self.background,
            i if i == NamedColor::Cursor as usize => self.cursor,
            _ => return None,
        };
        Some(Rgb {
            r: rgb[0],
            g: rgb[1],
            b: rgb[2],
        })
    }
}

/// Cursor del snapshot, en coordenadas del viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotCursor {
    /// Fila relativa a la parte superior del viewport (0 = primera fila
    /// visible).
    pub row: usize,
    /// Columna (0 = primera columna).
    pub column: usize,
    pub shape: CursorShape,
}

/// Snapshot completo del viewport visible, celda a celda.
#[derive(Clone, Debug)]
pub struct VisibleSnapshot {
    pub dimensions: CoreDimensions,
    /// Líneas de scrollback por encima del viewport cuando el usuario ha
    /// hecho scroll hacia atrás (0 = al final).
    pub scrollback_offset: usize,
    /// Filas visibles, de arriba abajo, cada una con `dimensions.columns`
    /// celdas.
    pub rows: Vec<Vec<SnapshotCell>>,
    /// Cursor en coordenadas del viewport; `None` si está oculto o fuera del
    /// viewport.
    pub cursor: Option<SnapshotCursor>,
    pub mode: TerminalMode,
}

/// Shell del entorno, con respaldo `/bin/sh`.
pub fn shell_from_env() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| FALLBACK_SHELL.to_string())
}

/// Evento del núcleo para el frontend: solo notificación, sin payloads.
///
/// El frontend gestiona coalescencia y redraw en otra tarea.
#[derive(Clone, Debug)]
pub enum TerminalEvent {
    /// Puede haber output nuevo en el grid; leer con
    /// [`TerminalHandle::visible_snapshot`] o [`TerminalHandle::grid_snapshot`].
    Wakeup,
    /// La shell hija terminó con este status.
    ChildExit(ExitStatus),
}

/// Listener clonable del event loop de Alacritty.
///
/// Notifica [`TerminalEvent::{Wakeup, ChildExit}`] al callback opcional,
/// que debe ser no bloqueante y no reentrar en el núcleo.
///
/// Se descartan a propósito (no se aplican automáticamente):
/// - Respuestas acotadas a consultas de la VT: `ColorRequest` (OSC 10/11/4)
///   y `PtyWrite` (DA/DSR/modos) se escriben directamente al maestro de la
///   PTY con un único `write` no bloqueante y un máximo de 512 bytes por
///   respuesta. Si la PTY no acepta la escritura (EAGAIN) la respuesta se
///   descarta: no hay cola ni memoria acumulada. `TextAreaSizeRequest` y
///   OSC de clipboard (`ClipboardStore/Load`, OSC 52) siguen ignorados.
#[derive(Clone)]
pub struct EventListener {
    callback: Option<Arc<dyn Fn(TerminalEvent) + Send + Sync + 'static>>,
    shell: Option<Arc<Mutex<ShellTracker>>>,
    palette: Option<Arc<Mutex<TerminalPalette>>>,
    reply_writer: Option<Arc<File>>,
}

const MAX_QUERY_REPLY_BYTES: usize = 512;

fn write_query_reply(writer: &File, bytes: &[u8]) {
    if bytes.is_empty() || bytes.len() > MAX_QUERY_REPLY_BYTES {
        return;
    }
    // El maestro de la PTY ya es O_NONBLOCK (Alacritty lo configura al
    // crear la PTY); un único write evita bloquear el event loop y no deja
    // pendientes en cola si el hijo no está leyendo.
    let _ = (&*writer).write(bytes);
}

impl EventListener {
    /// Listener sin callback de UI.
    pub fn empty() -> Self {
        Self {
            callback: None,
            shell: None,
            palette: None,
            reply_writer: None,
        }
    }
}

impl AlacrittyEventListener for EventListener {
    fn wants_shell_integration(&self) -> bool {
        self.shell.is_some()
    }

    fn send_event(&self, event: AlacrittyEvent) {
        match event {
            AlacrittyEvent::Wakeup => {
                if let Some(callback) = &self.callback {
                    callback(TerminalEvent::Wakeup);
                }
            }
            AlacrittyEvent::ChildExit(status) => {
                if let Some(callback) = &self.callback {
                    callback(TerminalEvent::ChildExit(status));
                }
            }
            AlacrittyEvent::ShellIntegration(fields) => {
                // No se encola detrás de UI ni se responde al hijo; conserva
                // solo metadatos recientes en memoria acotada por sesión.
                if let Some(mut state) = self.shell.as_ref().and_then(|state| state.lock().ok()) {
                    state.apply(&fields, Instant::now());
                }
            }
            AlacrittyEvent::PtyWrite(text) => {
                if let Some(writer) = &self.reply_writer {
                    write_query_reply(writer, text.as_bytes());
                }
            }
            AlacrittyEvent::ColorRequest(index, formatter) => {
                if let (Some(writer), Some(palette)) = (&self.reply_writer, &self.palette) {
                    let rgb = palette
                        .lock()
                        .ok()
                        .and_then(|palette| palette.resolve(index));
                    if let Some(rgb) = rgb {
                        let text = formatter(rgb);
                        write_query_reply(writer, text.as_bytes());
                    }
                }
            }
            // Título, bell, blinking, ratón, OSC 52 y TextAreaSizeRequest:
            // descartados (ver la documentación del tipo).
            _ => {}
        }
    }
}

/// Superficie del núcleo para la capa de presentación (sin GPUI).
pub trait TerminalHandle {
    /// Entrada real hacia la PTY.
    fn write_input(&self, data: &[u8]) -> io::Result<()>;

    /// Resize real: `Term::resize` + `Msg::Resize` (winsize de la PTY).
    fn resize(&mut self, columns: usize, rows: usize);

    /// Salida leída del grid VT como texto plano (compatibilidad con P0).
    /// Preferir [`TerminalHandle::visible_snapshot`].
    fn grid_snapshot(&self) -> Vec<String>;

    /// Snapshot completo del viewport visible, celda a celda.
    ///
    /// Toma un único lock del grid durante la conversión y devuelve datos
    /// owned; no hay callbacks de usuario bajo lock.
    fn visible_snapshot(&self) -> VisibleSnapshot;

    /// Modo vivo barato (un solo lock del grid, sin snapshot completo):
    /// para decisiones por tecla como bracketed paste.
    fn mode(&self) -> TerminalMode;

    /// Scrollback acotado: hasta `max_lines` de las últimas filas del
    /// histórico de la pantalla activa (el buffer de scrollback del grid,
    /// líneas `Line(-history)..Line(0)`), de la más antigua a la más
    /// reciente. No son "las filas anteriores al viewport desplazado": no
    /// dependen de `scroll_display` ni de `display_offset`; el viewport
    /// desplazado sigue cubriendo filas del mismo histórico. `vec![]` si el
    /// histórico está vacío o `max_lines == 0`.
    fn scrollback_snapshot(&self, max_lines: usize) -> Vec<Vec<SnapshotCell>>;

    /// Desplaza el viewport sobre la VT: `delta > 0` sube hacia el
    /// histórico, `delta < 0` baja. Se acota al histórico disponible.
    /// Devuelve el `scrollback_offset` resultante.
    fn scroll_display(&self, delta: i32) -> usize;

    /// Vuelve el viewport al final (scrollback_offset 0).
    fn scroll_to_bottom(&self);

    /// Actualiza la paleta que se responde a consultas OSC 10/11/4.
    fn set_palette(&self, _palette: TerminalPalette) {}

    /// `(display_offset, history_size)` del grid activo, para pintar y
    /// arrastrar una barra de scroll sin copiar celdas. Default `(0, 0)`
    /// para implementaciones de prueba.
    fn scroll_info(&self) -> (usize, usize) {
        (0, 0)
    }

    /// Directorio real del hijo local de la PTY, nunca la ruta de un OSC.
    fn shell_directory(&self) -> Option<ShellDirectory> {
        None
    }

    /// Metadatos de shell no confiables, si la sesión los habilitó.
    fn shell_snapshot(&self) -> Option<ShellSnapshot> {
        None
    }

    fn shell_summary(&self) -> Option<ShellSummary> {
        None
    }

    /// Apagado: manda `Msg::Shutdown`; el join/SIGHUP va al hilo de recolección.
    fn shutdown(&mut self);
}

/// Se conserva el descriptor hasta el spawn. El nombre es para el modelo;
/// chdir usa el directorio capturado incluso si se renombra entre medias.
pub struct ShellDirectory {
    dir: File,
    path: PathBuf,
}

#[cfg(target_os = "linux")]
fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

impl ShellDirectory {
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(target_os = "linux")]
    pub fn spawn_path(&self) -> PathBuf {
        fd_path(&self.dir)
    }
}

/// El modelo guarda una ruta; el spawn de un split conserva el descriptor.
pub enum SessionCwd<'a> {
    Path(&'a Path),
    Captured(&'a ShellDirectory),
}

struct FluxTerminal {
    #[cfg(target_os = "macos")]
    child_proc: Option<cwd_macos::ChildProcess>,
    #[cfg(target_os = "linux")]
    child_proc: Option<File>,
    term: Arc<FairMutex<Term<EventListener>>>,
    dims: CoreDimensions,
    sender: EventLoopSender,
    loop_handle: Option<JoinHandle<(EventLoop<tty::Pty, EventListener>, State)>>,
    shell: Option<Arc<Mutex<ShellTracker>>>,
    palette: Arc<Mutex<TerminalPalette>>,
}

/// Spawnea la terminal con la shell de `$SHELL` (o `/bin/sh`).
pub fn spawn(cfg: CoreDimensions) -> io::Result<impl TerminalHandle> {
    spawn_with_shell(cfg, &shell_from_env())
}

/// Spawnea la terminal con una shell concreta.
pub fn spawn_with_shell(cfg: CoreDimensions, shell: &str) -> io::Result<impl TerminalHandle> {
    spawn_with_listener(cfg, shell, None)
}

/// Spawnea la terminal con una shell concreta y notificación de eventos.
///
/// `notify` se ejecuta en el hilo del event loop: debe ser no bloqueante y
/// no reentrar en el núcleo. Solo recibe [`TerminalEvent::Wakeup`] y
/// [`TerminalEvent::ChildExit`].
pub fn spawn_with_events(
    cfg: CoreDimensions,
    shell: &str,
    notify: impl Fn(TerminalEvent) + Send + Sync + 'static,
) -> io::Result<impl TerminalHandle> {
    spawn_with_listener(cfg, shell, Some(Arc::new(notify)))
}

/// Spawnea la terminal con una shell concreta, un `cwd` explícito y
/// notificación de eventos.
///
/// Requiere un directorio absoluto existente. Alacritty recibe los bytes
/// originales del path y lanza la shell directamente. Su `pre_exec` ignora
/// errores de `chdir`: la validación previa no garantiza el cwd frente a
/// una sustitución o cambio de permisos concurrente.
pub fn spawn_with_cwd_and_events(
    cfg: CoreDimensions,
    shell: &str,
    cwd: &std::path::Path,
    notify: impl Fn(TerminalEvent) + Send + Sync + 'static,
) -> io::Result<impl TerminalHandle> {
    spawn_session(cfg, shell, cwd, false, notify)
}

/// Spawnea la sesión con `cwd` explícito y activa o desactiva la observación
/// opcional de metadata de shell (OSC 7/133).
///
/// - `shell_integration` es el interruptor explícito; `false` deja la sesión
///   sin tracker, sin eventos y sin asignación de metadatos. El resto de APIs
///   de spawn (`spawn`, `spawn_with_events`, `spawn_with_cwd_and_events`)
///   mantienen la metadata **desactivada** por defecto.
/// - La metadata sólo se lee desde el parser VT existente (nunca leyendo bytes
///   crudos fuera del parser) y sólo con terminadores completos (BEL o
///   `ESC \`); CAN/SUB o `ESC` seguido de otro byte la cancelan.
/// - Esta función **no** instala hooks, **no** ejecuta `contrib/flux.bash` y
///   **no** inyecta variables de entorno: los hooks los fuente el usuario en
///   su shell (`FLUX_SHELL_INTEGRATION=1` más `source contrib/flux.bash`).
/// - Los campos son acotados y no confiables: nunca son permiso de sistema de
///   archivos, ni autoridad para ejecutar nada.
pub fn spawn_session(
    cfg: CoreDimensions,
    shell: &str,
    cwd: &std::path::Path,
    shell_integration: bool,
    notify: impl Fn(TerminalEvent) + Send + Sync + 'static,
) -> io::Result<impl TerminalHandle> {
    spawn_session_in(cfg, shell, SessionCwd::Path(cwd), shell_integration, notify)
}

/// Como `spawn_session`, pero admite el directorio fijado de otra sesión.
pub fn spawn_session_in(
    cfg: CoreDimensions,
    shell: &str,
    directory: SessionCwd<'_>,
    shell_integration: bool,
    notify: impl Fn(TerminalEvent) + Send + Sync + 'static,
) -> io::Result<impl TerminalHandle> {
    if let SessionCwd::Path(cwd) = directory {
        validate_cwd(cwd)?;
    }
    spawn_with_options(
        cfg,
        shell,
        Some(directory),
        Some(Arc::new(notify)),
        shell_integration,
    )
}

fn validate_cwd(cwd: &Path) -> io::Result<()> {
    if !cwd.is_absolute() || cwd.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cwd must be absolute and contain no NUL",
        ));
    }
    if !cwd.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "cwd is not a directory",
        ));
    }
    Ok(())
}

fn spawn_with_listener(
    cfg: CoreDimensions,
    shell: &str,
    notify: Option<Arc<dyn Fn(TerminalEvent) + Send + Sync + 'static>>,
) -> io::Result<FluxTerminal> {
    spawn_with_options(cfg, shell, None, notify, false)
}

fn spawn_with_options(
    cfg: CoreDimensions,
    shell: &str,
    directory: Option<SessionCwd<'_>>,
    notify: Option<Arc<dyn Fn(TerminalEvent) + Send + Sync + 'static>>,
    shell_integration: bool,
) -> io::Result<FluxTerminal> {
    let cfg = CoreDimensions::new(cfg.columns, cfg.rows);
    let size = WindowSize {
        num_lines: cfg.rows as _,
        num_cols: cfg.columns as _,
        cell_width: 0,
        cell_height: 0,
    };
    // macOS: las apps GUI no heredan el PATH del usuario (ni leen ~/.zprofile),
    // así que la shell arranca como login para tener el entorno real.
    #[cfg(target_os = "macos")]
    let shell_args = vec!["-l".to_string()];
    #[cfg(not(target_os = "macos"))]
    let shell_args = Vec::new();
    let working_directory = match directory {
        Some(SessionCwd::Path(path)) => Some(path.to_owned()),
        #[cfg(target_os = "linux")]
        Some(SessionCwd::Captured(cwd)) => {
            let path = cwd.spawn_path();
            validate_cwd(&path)?;
            Some(path)
        }
        #[cfg(target_os = "macos")]
        Some(SessionCwd::Captured(_)) => None,
        None => None,
    };
    let options = tty::Options {
        shell: Some(Shell::new(shell.to_string(), shell_args)),
        working_directory,
        env: [
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
        ]
        .into_iter()
        .collect(),
        drain_on_exit: true,
    };
    #[cfg(target_os = "linux")]
    let pty = tty::new(&options, size, 0)?;
    #[cfg(target_os = "macos")]
    let pty = match directory {
        Some(SessionCwd::Captured(cwd)) => {
            tty::new_in_directory(&options, size, 0, cwd.dir.try_clone()?)?
        }
        _ => tty::new(&options, size, 0)?,
    };
    // Identificar al hijo antes de arrancar el reaper para evitar PID reutilizados.
    #[cfg(target_os = "linux")]
    let child_proc = File::open(format!("/proc/{}", pty.child().id())).ok();
    #[cfg(target_os = "macos")]
    let child_proc = cwd_macos::ChildProcess::capture(pty.child().id());

    let shell = shell_integration.then(|| Arc::new(Mutex::new(ShellTracker::default())));
    let palette = Arc::new(Mutex::new(TerminalPalette::default()));
    let reply_writer = pty.file().try_clone().ok().map(Arc::new);
    let listener = EventListener {
        callback: notify,
        shell: shell.clone(),
        palette: Some(palette.clone()),
        reply_writer,
    };

    let term = Term::new(
        term::Config {
            scrolling_history: SCROLLBACK_LINES,
            ..Default::default()
        },
        &cfg,
        listener.clone(),
    );
    let term = Arc::new(FairMutex::new(term));

    let event_loop = EventLoop::new(Arc::clone(&term), listener.clone(), pty, true, false)?;
    let sender = event_loop.channel();
    // `spawn` consume el EventLoop; el handle devuelve (EventLoop, State) al
    // terminar, y el hilo de recolección se encarga de soltarlos.
    let handle = event_loop.spawn();

    Ok(FluxTerminal {
        child_proc,
        term,
        dims: cfg,
        sender,
        loop_handle: Some(handle),
        shell,
        palette,
    })
}

/// Convierte un color de celda de Alacritty a [`CellColor`].
fn map_color(color: Color) -> CellColor {
    match color {
        Color::Named(NamedColor::Foreground) | Color::Named(NamedColor::Background) => {
            CellColor::Default
        }
        Color::Named(named) => CellColor::Indexed(named as u8),
        Color::Indexed(idx) => CellColor::Indexed(idx),
        Color::Spec(Rgb { r, g, b }) => CellColor::Rgb(r, g, b),
    }
}

/// Convierte los flags de una celda a [`CellStyle`].
fn map_style(flags: Flags) -> CellStyle {
    CellStyle {
        bold: flags.contains(Flags::BOLD),
        dim: flags.contains(Flags::DIM),
        italic: flags.contains(Flags::ITALIC),
        underline: flags.contains(Flags::UNDERLINE),
        double_underline: flags.contains(Flags::DOUBLE_UNDERLINE),
        curly_underline: flags.contains(Flags::UNDERCURL),
        dotted_underline: flags.contains(Flags::DOTTED_UNDERLINE),
        dashed_underline: flags.contains(Flags::DASHED_UNDERLINE),
        inverse: flags.contains(Flags::INVERSE),
        hidden: flags.contains(Flags::HIDDEN),
        strikeout: flags.contains(Flags::STRIKEOUT),
        wrapped: flags.contains(Flags::WRAPLINE),
    }
}

/// Convierte una celda de Alacritty a [`SnapshotCell`].
fn snapshot_cell(cell: &Cell) -> SnapshotCell {
    SnapshotCell {
        base: cell.c,
        combining: cell.zerowidth().map(|zw| zw.to_vec().into_boxed_slice()),
        fg: map_color(cell.fg),
        bg: map_color(cell.bg),
        style: map_style(cell.flags),
        wide: cell.flags.contains(Flags::WIDE_CHAR),
        wide_spacer: cell.flags.contains(Flags::WIDE_CHAR_SPACER),
        leading_wide_spacer: cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER),
    }
}

fn map_cursor_shape(shape: alacritty_terminal::vte::ansi::CursorShape) -> CursorShape {
    match shape {
        alacritty_terminal::vte::ansi::CursorShape::Block => CursorShape::Block,
        alacritty_terminal::vte::ansi::CursorShape::Underline => CursorShape::Underline,
        alacritty_terminal::vte::ansi::CursorShape::Beam => CursorShape::Beam,
        alacritty_terminal::vte::ansi::CursorShape::HollowBlock => CursorShape::HollowBlock,
        alacritty_terminal::vte::ansi::CursorShape::Hidden => CursorShape::Hidden,
    }
}

fn map_mode(mode: TermMode) -> TerminalMode {
    TerminalMode {
        show_cursor: mode.contains(TermMode::SHOW_CURSOR),
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        app_keypad: mode.contains(TermMode::APP_KEYPAD),
        // `MOUSE_MODE` agrupa click/motion/drag: basta con que se solapen.
        mouse_tracking: mode.intersects(TermMode::MOUSE_MODE),
        mouse_click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
        mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
        mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        mouse_sgr: mode.contains(TermMode::SGR_MOUSE),
        alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
        insert_mode: mode.contains(TermMode::INSERT),
        origin_mode: mode.contains(TermMode::ORIGIN),
        vi_mode: mode.contains(TermMode::VI),
    }
}

/// Snapshot del viewport a partir de un `Term` ya bloqueado. Función libre
/// para que las pruebas deterministas la usen sin PTY.
fn visible_snapshot_of<U: AlacrittyEventListener>(term: &Term<U>) -> VisibleSnapshot {
    let content = term.renderable_content();
    let grid = term.grid();
    let columns = grid.columns();
    let rows = grid.screen_lines();
    let offset = content.display_offset as i32;

    let mut out = Vec::with_capacity(rows);
    for row in 0..rows {
        let line = Line(row as i32 - offset);
        let mut cells = Vec::with_capacity(columns);
        for col in 0..columns {
            cells.push(snapshot_cell(&grid[Point::new(line, Column(col))]));
        }
        out.push(cells);
    }

    // `RenderableCursor` devuelve el punto del grid (líneas de histórico
    // son negativas); se convierte a coordenada del viewport sumando el
    // offset y se oculta si queda fuera.
    let cursor = content.cursor;
    let shape = map_cursor_shape(cursor.shape);
    let row = cursor.point.line.0 + offset;
    let column = cursor.point.column.0;
    let cursor =
        if shape == CursorShape::Hidden || row < 0 || row as usize >= rows || column >= columns {
            None
        } else {
            Some(SnapshotCursor {
                row: row as usize,
                column,
                shape,
            })
        };

    VisibleSnapshot {
        dimensions: CoreDimensions::new(columns, rows),
        scrollback_offset: content.display_offset,
        rows: out,
        cursor,
        mode: map_mode(content.mode),
    }
}

/// Scrollback acotado a partir de un `Term` ya bloqueado: hasta `max_lines`
/// de las últimas filas del histórico de la pantalla activa (líneas
/// `Line(-history)..Line(0)`), de la más antigua a la más reciente; no
/// dependen del viewport desplazado.
fn scrollback_snapshot_of<U: AlacrittyEventListener>(
    term: &Term<U>,
    max_lines: usize,
) -> Vec<Vec<SnapshotCell>> {
    let grid = term.grid();
    let count = grid.history_size().min(max_lines);
    let columns = grid.columns();

    let mut out = Vec::with_capacity(count);
    for row in -(count as i32)..0 {
        let line = Line(row);
        let mut cells = Vec::with_capacity(columns);
        for col in 0..columns {
            cells.push(snapshot_cell(&grid[Point::new(line, Column(col))]));
        }
        out.push(cells);
    }
    out
}

/// Desplaza el viewport sobre la VT (gestiona damage en el propio `Term`).
///
/// `Grid::scroll_display` suma `delta` al offset en `i32`; se acota antes a
/// ±[`SCROLLBACK_LINES`] para que un `delta` extremo (p. ej. `i32::MAX`)
/// nunca desborde.
fn scroll_display_of<U: AlacrittyEventListener>(term: &mut Term<U>, delta: i32) -> usize {
    let delta = delta.clamp(-(SCROLLBACK_LINES as i32), SCROLLBACK_LINES as i32);
    term.scroll_display(Scroll::Delta(delta));
    term.grid().display_offset()
}

/// Lleva el viewport al final del grid.
fn scroll_to_bottom_of<U: AlacrittyEventListener>(term: &mut Term<U>) {
    term.scroll_display(Scroll::Bottom);
}

impl TerminalHandle for FluxTerminal {
    #[cfg(target_os = "macos")]
    fn shell_directory(&self) -> Option<ShellDirectory> {
        self.child_proc.as_ref()?.directory()
    }

    #[cfg(target_os = "linux")]
    fn shell_directory(&self) -> Option<ShellDirectory> {
        let dir = File::open(fd_path(self.child_proc.as_ref()?).join("cwd")).ok()?;
        let path = std::fs::read_link(fd_path(&dir)).ok()?;
        (path.is_absolute() && dir.metadata().ok()?.nlink() != 0)
            .then_some(ShellDirectory { dir, path })
    }

    fn write_input(&self, data: &[u8]) -> io::Result<()> {
        self.sender
            .send(Msg::Input(Cow::Owned(data.to_vec())))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "el event loop ya no está"))
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.dims = CoreDimensions::new(columns, rows);
        let mut term = self.term.lock();
        term.resize(self.dims);
        let _ = self.sender.send(Msg::Resize(WindowSize {
            num_lines: self.dims.rows as _,
            num_cols: self.dims.columns as _,
            cell_width: 0,
            cell_height: 0,
        }));
    }

    fn grid_snapshot(&self) -> Vec<String> {
        let term = self.term.lock();
        let grid = term.grid();
        let rows = self.dims.screen_lines() as i32;
        let cols = self.dims.columns();
        let mut out = Vec::with_capacity(self.dims.screen_lines());
        for row in 0..rows {
            let mut text = String::new();
            for col in 0..cols {
                text.push(grid[Line(row)][Column(col)].c);
            }
            out.push(text);
        }
        out
    }

    fn visible_snapshot(&self) -> VisibleSnapshot {
        let term = self.term.lock();
        visible_snapshot_of(&term)
    }

    fn mode(&self) -> TerminalMode {
        let term = self.term.lock();
        map_mode(*term.mode())
    }

    fn scrollback_snapshot(&self, max_lines: usize) -> Vec<Vec<SnapshotCell>> {
        let term = self.term.lock();
        scrollback_snapshot_of(&term, max_lines)
    }

    fn scroll_display(&self, delta: i32) -> usize {
        let mut term = self.term.lock();
        scroll_display_of(&mut term, delta)
    }

    fn scroll_to_bottom(&self) {
        let mut term = self.term.lock();
        scroll_to_bottom_of(&mut term);
    }

    fn set_palette(&self, palette: TerminalPalette) {
        if let Ok(mut state) = self.palette.lock() {
            *state = palette;
        }
    }

    fn scroll_info(&self) -> (usize, usize) {
        let term = self.term.lock();
        let grid = term.grid();
        let history = grid.total_lines().saturating_sub(grid.screen_lines());
        (grid.display_offset(), history)
    }

    fn shell_snapshot(&self) -> Option<ShellSnapshot> {
        self.shell
            .as_ref()?
            .lock()
            .ok()
            .map(|state| state.snapshot())
    }

    fn shell_summary(&self) -> Option<ShellSummary> {
        self.shell
            .as_ref()?
            .lock()
            .ok()
            .map(|state| state.summary())
    }

    fn shutdown(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
        self.spawn_reaper();
    }
}

impl FluxTerminal {
    /// Hilo de recolección: tras `Msg::Shutdown`, espera al EventLoop y
    /// suelta el valor del join fuera del hilo de UI (Drop de la PTY:
    /// SIGHUP al hijo y espera de su salida).
    fn spawn_reaper(&mut self) {
        if let Some(handle) = self.loop_handle.take() {
            thread::spawn(move || {
                drop(handle.join());
            });
        }
    }
}

impl Drop for FluxTerminal {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::vte::ansi::Processor;
    use std::sync::mpsc::{self, sync_channel};
    use std::time::{Duration, Instant};

    /// Determinista, sin sleeps fijos de sincronización:
    /// - el marcador se fragmenta en el comando (`'FLUX_''P0_MARK'`), así
    ///   que el eco no puede contener `FLUX_P0_MARK`; sólo la salida real
    ///   lo produce;
    /// - tras `resize`, `stty size` confirma el winsize real de la PTY;
    /// - todo bajo deadline.
    #[test]
    fn pty_real_output_and_resize() {
        let mut term =
            spawn_with_shell(CoreDimensions::new(80, 24), "/bin/sh").expect("spawn /bin/sh en PTY");
        let deadline = Instant::now() + Duration::from_secs(15);

        term.write_input(b"echo 'FLUX_''P0_MARK'\r")
            .expect("write_input marcador");
        wait_until(&term, &deadline, |lines| {
            lines.iter().any(|l| l.contains("FLUX_P0_MARK"))
        });

        term.resize(40, 12);
        term.write_input(b"stty size\r").expect("write_input stty");
        wait_until(&term, &deadline, |lines| {
            lines.iter().any(|l| l.contains("12 40"))
        });

        term.shutdown();
    }

    #[test]
    fn split_usa_el_directorio_capturado_aunque_se_sustituya_el_nombre() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("flux-pinned-{}", std::process::id()));
        let original = base.join("original");
        let moved = base.join("moved");
        std::fs::create_dir(&base).unwrap();
        std::fs::create_dir(&original).unwrap();
        let size = CoreDimensions::new(80, 24);
        let mut first = spawn_session(size, "/bin/sh", &original, false, |_| {}).unwrap();
        let captured = first.shell_directory().unwrap();
        std::fs::rename(&original, &moved).unwrap();
        std::fs::create_dir(&original).unwrap();
        let mut split = spawn_session_in(
            size,
            "/bin/sh",
            SessionCwd::Captured(&captured),
            false,
            |_| {},
        )
        .unwrap();
        assert_eq!(split.shell_directory().unwrap().path(), moved);
        split.shutdown();
        first.shutdown();
        std::fs::remove_dir(original).unwrap();
        std::fs::remove_dir(moved).unwrap();
        std::fs::remove_dir(base).unwrap();
    }

    fn wait_until(
        term: &impl TerminalHandle,
        deadline: &Instant,
        cond: impl Fn(&[String]) -> bool,
    ) -> Vec<String> {
        loop {
            let lines = term.grid_snapshot();
            if cond(&lines) {
                return lines;
            }
            if Instant::now() >= *deadline {
                panic!(
                    "timeout esperando la PTY; último grid:\n{}",
                    lines.join("\n")
                );
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Aislamiento del parser vendorizado: OSC 133/7 llegan al Handler.
    #[test]
    fn parser_vendorizado_observa_osc_7_133() {
        #[derive(Default)]
        struct Rec {
            hits: Vec<Vec<Vec<u8>>>,
        }
        impl alacritty_terminal::vte::ansi::Handler for Rec {
            fn wants_shell_integration(&self) -> bool {
                true
            }
            fn shell_integration(&mut self, params: &[&[u8]]) {
                self.hits.push(params.iter().map(|p| p.to_vec()).collect());
            }
        }
        let mut processor: Processor = Processor::new();
        let mut rec = Rec::default();
        processor.advance(&mut rec, b"\x1b]133;A\x07");
        processor.advance(&mut rec, b"\x1b]7;file://localhost/tmp\x07");
        assert_eq!(rec.hits.len(), 2, "parser no observó OSC 7/133");
    }

    /// Metadata OSC 7/133 sólo con la integración habilitada en el spawn;
    /// deshabilitada, `shell_snapshot` es `None` y el texto se imprime
    /// exacto (sin bytes ESC en el grid).
    #[test]
    fn marcadores_pty_solo_con_integracion_habilitada() {
        let dir = std::env::temp_dir().join(format!(
            "flux-p4-osc-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let notify = |_: TerminalEvent| {};
        let mut enabled = spawn_session(CoreDimensions::new(80, 24), "/bin/sh", &dir, true, notify)
            .expect("spawn habilitado");
        let mut disabled =
            spawn_session(CoreDimensions::new(80, 24), "/bin/sh", &dir, false, notify)
                .expect("spawn deshabilitado");
        let deadline = Instant::now() + Duration::from_secs(20);
        // Los marcadores viajan como printf para que el parser los consuma.
        let markers =
            b"printf '\\033]133;A\\007\\033]7;file://localhost/tmp\\007\\033]133;B\\007\\033]133;C\\007\\033]133;D;3\\007'\r";
        enabled.write_input(markers).expect("marcadores habilitado");
        disabled
            .write_input(markers)
            .expect("marcadores deshabilitado");
        let snap = loop {
            if let Some(snap) = enabled.shell_snapshot() {
                // D;3 cierra el bloque: el fase vuelve a Unknown, así que la
                // espera se ancla en cwd y en el bloque reciente.
                if snap.cwd.is_some() && !snap.recent.is_empty() {
                    break snap;
                }
            }
            if Instant::now() >= deadline {
                panic!(
                    "timeout marcadores; snap={:?}; grid:\n{}",
                    enabled.shell_snapshot(),
                    enabled.grid_snapshot().join("\n")
                );
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        assert_eq!(snap.cwd, Some(std::path::PathBuf::from("/tmp")));
        assert_eq!(snap.recent.len(), 1);
        assert_eq!(snap.recent[0].exit_code, Some(3));
        assert_eq!(
            disabled.shell_snapshot(),
            None,
            "metadata con opt-in apagado"
        );
        // Texto exacto: el eco y la salida no llevan bytes ESC ni marcadores.
        enabled
            .write_input(b"echo FLUX_OSC_EXACT\r")
            .expect("echo exacto");
        let lines = wait_until(&enabled, &deadline, |lines| {
            lines.iter().any(|l| l.contains("FLUX_OSC_EXACT"))
        });
        assert!(
            !lines.iter().any(|l| l.contains('\x1b')),
            "bytes ESC impresos como texto: {lines:?}"
        );
        enabled.shutdown();
        disabled.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `bash -n` sobre el hook opcional y fuente en bash interactiva real:
    /// append que preserva hooks ajenos, `set -eu` sin `PROMPT_COMMAND`
    /// previo, marcadores visibles y shell viva tras un prompt con el hook.
    #[test]
    fn hook_bash_set_eu_y_append_real() {
        let contrib = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contrib/flux.bash")
            .canonicalize()
            .expect("contrib/flux.bash");
        // Sintaxis del hook.
        let status = std::process::Command::new("bash")
            .arg("-n")
            .arg(&contrib)
            .status()
            .expect("bash disponible");
        assert!(status.success(), "bash -n falló sobre contrib/flux.bash");

        let dir = std::env::temp_dir().join(format!(
            "flux-p4-hook-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let wrapper = dir.join("flux-bash-wrapper.sh");
        std::fs::write(
            &wrapper,
            "#!/bin/bash\nexport FLUX_SHELL_INTEGRATION=1\nexec /bin/bash --norc --noprofile -i\n",
        )
        .expect("wrapper");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
                .expect("permisos wrapper");
        }
        let wrapper_str = wrapper.to_str().expect("wrapper utf8");

        // Fase A: hook ajeno preservado por append (no reemplazado).
        let mut term = spawn_session(
            CoreDimensions::new(80, 24),
            wrapper_str,
            &dir,
            true,
            |_: TerminalEvent| {},
        )
        .expect("spawn bash wrapper A");
        let deadline = Instant::now() + Duration::from_secs(20);
        term.write_input(b"PROMPT_COMMAND='true'\r")
            .expect("hook ajeno");
        term.write_input(format!(". '{}'\r", contrib.display()).as_bytes())
            .expect("source hook");
        term.write_input(b"echo PC=[${PROMPT_COMMAND[*]}]\r")
            .expect("inspeccion PROMPT_COMMAND");
        // El separador depende de la versión de bash: array (`space`) en 5.1+,
        // escalar con `;` en shells antiguos como el 3.2 de macOS.
        wait_until(&term, &deadline, |lines| {
            lines
                .iter()
                .any(|l| l.contains("PC=[true") && l.contains("__flux_prompt]"))
        });
        term.write_input(b"set -eu\r").expect("set -eu");
        term.write_input(b"true\r").expect("comando exitoso");
        term.write_input(b"echo FLUX_HOOK_ALIVE\r").expect("vivo");
        wait_until(&term, &deadline, |lines| {
            lines.iter().any(|l| l.contains("FLUX_HOOK_ALIVE"))
        });
        let snap = term.shell_snapshot().expect("metadata habilitada");
        // macOS resuelve `/var` -> `/private/var`: la shell informa el cwd
        // físico, así que se compara con la ruta canónica.
        let expected_cwd = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        assert_eq!(snap.cwd, Some(expected_cwd), "cwd OSC 7 no llegó");
        assert!(snap.at_prompt || snap.running);
        term.shutdown();

        // Fase B: set -eu sin PROMPT_COMMAND previo (append sobre variable
        // sin asignar) y shell viva en el primer prompt con el hook.
        let mut term = spawn_session(
            CoreDimensions::new(80, 24),
            wrapper_str,
            &dir,
            true,
            |_: TerminalEvent| {},
        )
        .expect("spawn bash wrapper B");
        let deadline = Instant::now() + Duration::from_secs(20);
        term.write_input(b"set -eu\r")
            .expect("set -eu sin PROMPT_COMMAND");
        term.write_input(format!(". '{}'\r", contrib.display()).as_bytes())
            .expect("source hook sin PROMPT_COMMAND");
        term.write_input(b"echo PC=[${PROMPT_COMMAND[*]}]\r")
            .expect("inspeccion PROMPT_COMMAND");
        wait_until(&term, &deadline, |lines| {
            lines
                .iter()
                .any(|l| l.contains("PC=[") && l.contains("__flux_prompt]"))
        });
        term.write_input(b"true\r").expect("comando exitoso");
        term.write_input(b"echo FLUX_HOOK_B_ALIVE\r").expect("vivo");
        wait_until(&term, &deadline, |lines| {
            lines.iter().any(|l| l.contains("FLUX_HOOK_B_ALIVE"))
        });
        term.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Notificación de output real sin sondeo:
    /// - el marcador se fragmenta, así que el eco no contiene `FLUX_P1_MARK`;
    /// - el callback hace `try_send` en un `sync_channel(1)` (backpressure,
    ///   sin hilos ni colas extra);
    /// - se espera con `recv_timeout` bajo deadline, sin sleeps fijos de
    ///   sincronización; cada Wakeup se confirma mirando el grid, para no
    ///   dar por buena una notificación del prompt anterior.
    #[test]
    fn wakeup_notifica_output_real() {
        let (tx, rx) = sync_channel(1);
        let mut term = spawn_with_events(CoreDimensions::new(80, 24), "/bin/sh", move |event| {
            let _ = tx.try_send(event);
        })
        .expect("spawn /bin/sh en PTY");

        let deadline = Instant::now() + Duration::from_secs(15);
        term.write_input(b"echo 'FLUX_''P1_MARK'\r")
            .expect("write_input marcador");

        let found = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break false;
            }
            match rx.recv_timeout(remaining) {
                Ok(TerminalEvent::Wakeup) => {
                    if term
                        .grid_snapshot()
                        .iter()
                        .any(|l| l.contains("FLUX_P1_MARK"))
                    {
                        break true;
                    }
                }
                Ok(TerminalEvent::ChildExit(_)) => {}
                Err(_) => break false,
            }
        };

        term.shutdown();
        assert!(
            found,
            "no se confirmó output de la PTY vía Wakeup en el deadline"
        );
    }

    /// ChildExit con status controlado: no se supone orden fijo entre Wakeup
    /// y ChildExit; se descartan Wakeups hasta recibir el ChildExit.
    #[test]
    fn child_exit_notifica_status() {
        let (tx, rx) = mpsc::channel();
        let mut term = spawn_with_events(CoreDimensions::new(80, 24), "/bin/sh", move |event| {
            let _ = tx.send(event);
        })
        .expect("spawn /bin/sh en PTY");

        let deadline = Instant::now() + Duration::from_secs(15);
        term.write_input(b"exit 3\r").expect("write_input exit");

        let status = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!("timeout esperando ChildExit");
            }
            match rx.recv_timeout(remaining) {
                Ok(TerminalEvent::ChildExit(status)) => break status,
                Ok(TerminalEvent::Wakeup) => {}
                Err(_) => panic!("el canal de eventos se cerró antes de ChildExit"),
            }
        };

        term.shutdown();
        assert_eq!(status.code(), Some(3));
    }

    /// Fixture determinista sin PTY: alimenta un `Term` real con bytes VT.
    fn feed(dims: CoreDimensions, history: usize, input: &[u8]) -> Term<EventListener> {
        let mut term = Term::new(
            term::Config {
                scrolling_history: history,
                ..Default::default()
            },
            &dims,
            EventListener::empty(),
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, input);
        term
    }

    #[test]
    fn osc_metadata_reaches_the_listener_through_the_real_parser() {
        let shell = Arc::new(Mutex::new(ShellTracker::default()));
        let mut term = Term::new(
            term::Config::default(),
            &CoreDimensions::new(20, 2),
            EventListener {
                callback: None,
                shell: Some(shell.clone()),
                palette: None,
                reply_writer: None,
            },
        );
        let mut vte: Processor = Processor::new();
        for part in [
            b"\x1b]7;file:///tmp/flux%20".as_slice(),
            b"project\x1b\\\x1b]133;A\x07\x1b]133;B\x07",
            b"\x1b]133;C\x07output\x1b]133;D;5\x07",
        ] {
            vte.advance(&mut term, part);
        }
        let snapshot = shell.lock().unwrap().snapshot();
        assert_eq!(snapshot.cwd, Some("/tmp/flux project".into()));
        assert_eq!(snapshot.recent.len(), 1);
        assert_eq!(snapshot.recent[0].exit_code, Some(5));
        assert_eq!(row_text(&visible_snapshot_of(&term).rows[0]), "output");
    }

    fn row_text(cells: &[SnapshotCell]) -> String {
        cells
            .iter()
            .map(|c| c.base)
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// Estilos ANSI: bold, fg/bg indexados (0..15 y 256 colores) y
    /// truecolor, más reset a default.
    #[test]
    fn snapshot_celdas_estilos_ansi_indexados_y_rgb() {
        let dims = CoreDimensions::new(20, 3);
        // R (bold + rojo), reset, N (default), bg verde + fg 200, I, reset,
        // T truecolor.
        let term = feed(
            dims,
            0,
            b"\x1b[1;31mR\x1b[0mN\x1b[42m\x1b[38;5;200mI\x1b[0m\x1b[38;2;10;20;30mT",
        );
        let snap = visible_snapshot_of(&term);
        assert_eq!(snap.rows.len(), 3);
        let row = &snap.rows[0];

        // 'R': bold + fg ANSI rojo (índice 1), bg default.
        assert_eq!(row[0].base, 'R');
        assert_eq!(row[0].fg, CellColor::Indexed(1));
        assert_eq!(row[0].bg, CellColor::Default);
        assert!(row[0].style.bold);
        assert!(!row[0].style.italic);

        // 'N' tras reset: default sin estilo.
        assert_eq!(row[1].base, 'N');
        assert_eq!(row[1].fg, CellColor::Default);
        assert_eq!(row[1].bg, CellColor::Default);
        assert_eq!(row[1].style, CellStyle::default());

        // 'I': fg 256 colores (200) + bg ANSI verde (2).
        assert_eq!(row[2].base, 'I');
        assert_eq!(row[2].fg, CellColor::Indexed(200));
        assert_eq!(row[2].bg, CellColor::Indexed(2));

        // 'T': truecolor 24 bits tras reset (bg default).
        assert_eq!(row[3].base, 'T');
        assert_eq!(row[3].fg, CellColor::Rgb(10, 20, 30));
        assert_eq!(row[3].bg, CellColor::Default);
    }

    /// CJK (ancho doble + espaciador) y combinantes (zero-width unidos al
    /// carácter base).
    #[test]
    fn snapshot_celdas_cjk_y_combinantes() {
        let dims = CoreDimensions::new(20, 3);
        let term = feed(dims, 0, "世界e\u{301}".as_bytes());
        let snap = visible_snapshot_of(&term);
        let row = &snap.rows[0];

        assert_eq!(row[0].base, '世');
        assert!(row[0].wide);
        assert!(!row[0].wide_spacer);
        assert_eq!(row[0].combining, None);

        assert!(row[1].wide_spacer);
        assert!(!row[1].wide);

        assert_eq!(row[2].base, '界');
        assert!(row[2].wide);
        assert!(row[3].wide_spacer);

        // 'e' + U+0301 en una sola celda, de ancho normal.
        assert_eq!(row[4].base, 'e');
        assert_eq!(row[4].combining.as_deref(), Some(&['\u{301}'][..]));
        assert!(!row[4].wide);
        assert!(!row[4].wide_spacer);

        // Celda vacía: espacio base, sin combinantes, colores default.
        assert_eq!(row[5].base, ' ');
        assert_eq!(row[5].combining, None);
        assert_eq!(row[5].fg, CellColor::Default);
    }

    /// Cursor (posición, forma, ocultar/mostrar) y scrollback acotado.
    ///
    /// Con 5 filas visibles y 16 líneas escritas (incluida la fila actual
    /// del cursor), el histórico tiene 11 líneas: las 5 visibles más el
    /// cursor no cuentan como histórico.
    #[test]
    fn snapshot_cursor_y_scrollback() {
        let dims = CoreDimensions::new(10, 5);
        let mut term = Term::new(
            term::Config {
                scrolling_history: 100,
                ..Default::default()
            },
            &dims,
            EventListener::empty(),
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"AAAA\r\nBBBB\r\nCCCC\r\n");

        let snap = visible_snapshot_of(&term);
        assert!(snap.mode.show_cursor);
        assert_eq!(
            snap.cursor,
            Some(SnapshotCursor {
                row: 3,
                column: 0,
                shape: CursorShape::Block,
            })
        );
        assert_eq!(snap.scrollback_offset, 0);

        // Ocultar y volver a mostrar el cursor.
        parser.advance(&mut term, b"\x1b[?25l");
        assert_eq!(visible_snapshot_of(&term).cursor, None);
        parser.advance(&mut term, b"\x1b[?25h");
        assert_eq!(
            visible_snapshot_of(&term).cursor.map(|c| c.shape),
            Some(CursorShape::Block)
        );

        // 12 líneas más: 16 totales (incluida la fila del cursor) => 11 de
        // histórico; el viewport muestra L8..L11 y la fila actual vacía.
        let mut input = Vec::new();
        for i in 0..12 {
            input.extend_from_slice(format!("L{i}\r\n").as_bytes());
        }
        parser.advance(&mut term, &input);

        let snap = visible_snapshot_of(&term);
        assert_eq!(snap.rows.len(), 5);
        assert_eq!(row_text(&snap.rows[0]), "L8");
        assert_eq!(row_text(&snap.rows[3]), "L11");
        assert_eq!(row_text(&snap.rows[4]), "");
        assert_eq!(
            snap.cursor,
            Some(SnapshotCursor {
                row: 4,
                column: 0,
                shape: CursorShape::Block,
            })
        );

        let sb = scrollback_snapshot_of(&term, 100);
        assert_eq!(sb.len(), 11);
        assert_eq!(row_text(&sb[0]), "AAAA");
        assert_eq!(row_text(&sb[2]), "CCCC");
        assert_eq!(row_text(&sb[10]), "L7");

        // Acotado: pide 3 y recibe las 3 más recientes.
        let sb3 = scrollback_snapshot_of(&term, 3);
        assert_eq!(sb3.len(), 3);
        assert_eq!(row_text(&sb3[0]), "L5");
        assert_eq!(row_text(&sb3[2]), "L7");

        // Sin histórico que dar: límite 0.
        assert!(scrollback_snapshot_of(&term, 0).is_empty());

        // Pantalla alternativa.
        parser.advance(&mut term, b"\x1b[?1049h");
        assert!(visible_snapshot_of(&term).mode.alt_screen);
    }

    /// `scroll_display` / `scroll_to_bottom` sobre la VT: el viewport se
    /// desplaza sin materializar el histórico, el cursor queda donde la VT
    /// lo deje y al volver al final se restaura la vista.
    #[test]
    fn scroll_display_y_scroll_to_bottom() {
        let dims = CoreDimensions::new(10, 5);
        let mut term = Term::new(
            term::Config {
                scrolling_history: 100,
                ..Default::default()
            },
            &dims,
            EventListener::empty(),
        );
        let mut parser: Processor = Processor::new();
        for i in 0..12 {
            parser.advance(&mut term, format!("L{i}\r\n").as_bytes());
        }

        // Al final: viewport L8..L11 + fila actual; cursor en la fila actual.
        let snap = visible_snapshot_of(&term);
        assert_eq!(snap.scrollback_offset, 0);
        assert_eq!(row_text(&snap.rows[0]), "L8");
        assert_eq!(row_text(&snap.rows[4]), "");

        // Subir 3: el viewport muestra L5..L9.
        let offset = scroll_display_of(&mut term, 3);
        assert_eq!(offset, 3);
        let snap = visible_snapshot_of(&term);
        assert_eq!(snap.scrollback_offset, 3);
        assert_eq!(row_text(&snap.rows[0]), "L5");
        assert_eq!(row_text(&snap.rows[4]), "L9");
        // El cursor de output (punto del grid) queda fuera del viewport tras
        // subir: fila del grid 4 + offset 3 = 7 >= 5 filas => oculto.
        assert_eq!(snap.cursor, None);

        // El histórico sigue accesible sin desplazarse: 13 líneas totales
        // (12 escritas + fila actual) - 5 visibles = 8 de histórico.
        let sb = scrollback_snapshot_of(&term, 100);
        assert_eq!(sb.len(), 8);

        // `delta` extremo desde offset no cero: se acota antes de sumar y el
        // offset se queda en el histórico (8), sin desborde i32.
        let offset = scroll_display_of(&mut term, i32::MAX);
        assert_eq!(offset, 8);
        let offset = scroll_display_of(&mut term, i32::MIN);
        assert_eq!(offset, 0);

        // Volver al final restaura la vista.
        scroll_to_bottom_of(&mut term);
        let snap = visible_snapshot_of(&term);
        assert_eq!(snap.scrollback_offset, 0);
        assert_eq!(row_text(&snap.rows[0]), "L8");
        assert_eq!(row_text(&snap.rows[4]), "");
        assert_eq!(
            snap.cursor,
            Some(SnapshotCursor {
                row: 4,
                column: 0,
                shape: CursorShape::Block,
            })
        );
    }
    #[test]
    fn terminal_palette_resolves_foreground_background_palette_and_cursor() {
        let palette = TerminalPalette::default();
        assert_eq!(
            palette
                .resolve(NamedColor::Foreground as usize)
                .map(|c| (c.r, c.g, c.b)),
            Some((0xd9, 0xdb, 0xe1))
        );
        assert_eq!(
            palette
                .resolve(NamedColor::Background as usize)
                .map(|c| (c.r, c.g, c.b)),
            Some((0x11, 0x12, 0x14))
        );
        assert_eq!(
            palette.resolve(4).map(|c| (c.r, c.g, c.b)),
            Some((0x89, 0xa7, 0xe0))
        );
        assert_eq!(
            palette
                .resolve(NamedColor::Cursor as usize)
                .map(|c| (c.r, c.g, c.b)),
            Some((0xa9, 0xa0, 0xf7))
        );
        assert!(palette.resolve(999).is_none());
    }
}
