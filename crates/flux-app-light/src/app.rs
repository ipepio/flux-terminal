//! Aplicación ligera: estado de ventana/superficie y módulos privados por
//! responsabilidad (ciclo de vida, configuración/acciones, geometría,
//! frames, paneles, overlays, ratón, scroll y entrada).

mod actions;
mod clipboard_actions;
mod config;
mod events;
mod frames;
mod layout;
mod lifecycle;
#[cfg(target_os = "macos")]
mod macos_titlebar;
mod mouse;
mod overlays;
mod panels;
mod scroll;
mod searchbar;
mod state;

pub(crate) use lifecycle::run;

use std::path::PathBuf;
use std::process::ExitStatus;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::{Duration, Instant};

use flux_workspace::SessionId;
use softbuffer::{Context, Surface};
#[cfg(feature = "agent-ui")]
use winit::event_loop::EventLoopProxy;
use winit::keyboard::ModifiersState;
use winit::window::Window;

use crate::blocks;
use crate::chrome;
use crate::clipboard;
#[cfg(feature = "agent-ui")]
use crate::composer;
use crate::config::AppConfig;
use crate::drawer;
use crate::palette;
use crate::search;
use crate::settings;
use crate::tabs;
use crate::tabs::TabStore;
use state::{InteractionState, PanelCache, Typography, ViewState};

/// Ventana temporal para iniciar el renombrado en línea con doble clic en
/// la tabbar.
pub(super) const DOUBLE_CLICK: Duration = Duration::from_millis(450);

/// Eventos de usuario del event loop (enviados por el proxy desde el hilo
/// PTY). Cada evento de sesión identifica su `SessionId`: los de sesiones
/// retiradas o de tabs inactivas se ignoran en el enrutado de `tabs`.
#[derive(Debug)]
pub(super) enum UiEvent {
    /// Wakeup coalescido por sesión: solo marca `dirty` si la sesión es la
    /// visible.
    Wakeup(SessionId),
    /// La shell de ESA sesión terminó; se preserva su status.
    ShellExited(SessionId, ExitStatus),
    /// Resultado del hilo de clipboard: pegado con nonce vigente o fin de
    /// una copia (errores sin texto de clipboard).
    Clip(clipboard::ClipEvent),
    /// El worker del drawer encoló un resultado: drena y reintenta pendientes
    /// (sin timer ni polling).
    DrawerReady,
    /// Despertar del compositor del agente etiquetado con su id de pedido:
    /// drena texto o cierra el resultado definitivo una sola vez de ESA
    /// petición (sin timer ni polling).
    #[cfg(feature = "agent-ui")]
    AgentNotify(u64, flux_agent::AgentNotify),
}

struct App<D> {
    context: Context<D>,
    // La superficie debe soltarse antes que la ventana (orden de campos).
    surface: Option<Surface<D, Rc<Window>>>,
    window: Option<Rc<Window>>,
    /// Geometría/frame, foco, título y zoom.
    view: ViewState,
    /// Métricas, buffers y escala DPI/fuente.
    typography: Typography,
    /// Selección, pegado, ratón/rueda y arrastres.
    input: InteractionState,
    /// Snapshots de la tab activa, dirty y geometría de PTY por sesión.
    panels: PanelCache,
    config: AppConfig,
    config_path: Option<PathBuf>,
    shell: String,
    shell_metadata: bool,
    /// `cwd` explícito de arranque (jamás inferido): lo usan las pestañas
    /// nuevas.
    startup_cwd: PathBuf,
    /// Registro de pestañas: `flux_workspace::Workspace` como fuente única
    /// de IDs/foco y una PTY real por sesión.
    tabs: TabStore,
    /// Fábrica de callbacks de spawn por sesión (proxy + flag de coalescencia).
    tab_notify: Box<dyn Fn(SessionId, Arc<AtomicBool>) -> tabs::SessionNotify>,
    /// Estado de modificadores para los combos de control.
    modifiers: ModifiersState,
    search: search::SearchState,
    palette: palette::PaletteState,
    palette_listing_revision: u64,
    blocks: blocks::BlocksOverlay,
    /// Cajón derecho (P3.2): modelo puro y worker de I/O con canales
    /// acotados; la raíz es el `cwd` explícito del panel enfocado.
    drawer: drawer::Drawer,
    drawer_tx: drawer::CmdSink,
    drawer_rx: Receiver<drawer::Outcome>,
    /// Modal de configuración (tema, terminal, interfaz, agente, atajos).
    settings: settings::SettingsState,
    /// Toast flotante con expiración automática (`ControlFlow::WaitUntil`).
    toast: Option<chrome::Toast>,
    /// Pestaña en renombrado en línea.
    renaming_tab: Option<String>,
    /// Último clic de la tabbar (índice + instante) para el doble clic que
    /// inicia el renombrado en línea.
    tab_click: Option<(usize, Instant)>,
    #[cfg(target_os = "macos")]
    titlebar: macos_titlebar::Titlebar,
    /// Cola acotada hacia el hilo de clipboard (push no bloqueante).
    clip_queue: SyncSender<clipboard::ClipCmd>,
    /// Compositor de texto solo de agente (opt-in `agent-ui`).
    #[cfg(feature = "agent-ui")]
    composer: composer::Composer,
    /// Proxy del compositor: los avisos del worker llevan su request_id.
    #[cfg(feature = "agent-ui")]
    agent_proxy: EventLoopProxy<UiEvent>,
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Invalida el contexto de entrada del terminal (selección, ratón/rueda,
    /// nonce de pegado y preedit) sin tocar los arrastres de cajón/divisor.
    fn reset_input_context(&mut self) {
        self.input.reset_input();
    }

    /// Toast flotante breve (~2.2 s): el bucle lo oculta solo con
    /// `ControlFlow::WaitUntil`, sin polling continuo.
    fn show_toast(&mut self, message: &str) {
        self.toast = Some(chrome::Toast::new(message));
        self.request_redraw();
    }
}
