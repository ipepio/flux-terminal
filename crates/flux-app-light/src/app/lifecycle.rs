//! Arranque y ciclo de vida: construcción de `App`, bucle de eventos de
//! winit, eventos de usuario (wakeups, clipboard, drawer, agente), título y
//! sincronización del worker del cajón.

use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use flux_terminal::{TerminalEvent, shell_from_env};
use flux_workspace::{SessionId, Workspace, persist};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
#[cfg(target_os = "macos")]
use winit::platform::macos::WindowAttributesExtMacOS;
#[cfg(all(unix, not(target_os = "macos")))]
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};

use crate::{blocks, clipboard, config, drawer, layout_file, palette, search, settings, tabs};

#[cfg(feature = "agent-ui")]
use crate::composer;

use super::state::{InteractionState, PanelCache, Typography, ViewState};
use super::{App, UiEvent};

/// Directorio de arranque: el cwd real, salvo macOS-lanzado-desde-Finder.
fn startup_directory() -> PathBuf {
    let cwd = std::env::current_dir().expect("cwd de arranque explícito");
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    startup_directory_from(cwd, home)
}

/// Decisión pura: un cwd de raíz no es un directorio de trabajo útil cuando
/// el `.app` se lanza desde Finder, así que se prefiere `$HOME`.
#[cfg(target_os = "macos")]
fn startup_directory_from(cwd: PathBuf, home: Option<PathBuf>) -> PathBuf {
    if cwd == std::path::Path::new("/")
        && let Some(home) = home
    {
        return home;
    }
    cwd
}

#[cfg(not(target_os = "macos"))]
fn startup_directory_from(cwd: PathBuf, home: Option<PathBuf>) -> PathBuf {
    let _ = home;
    cwd
}

/// Arranque completo de la interfaz ligera: argumentos, restauración de
/// layout, configuración inicial, bucle de eventos y persistencia final.
pub(crate) fn run() -> ExitCode {
    let (mut layout_path, config_path) = match layout_file::parse(std::env::args_os().skip(1)) {
        Ok(layout_file::Args::Run { layout, config }) => (layout, config),
        Ok(layout_file::Args::Help) => {
            println!("{}", layout_file::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    let restored = match layout_path.as_deref().map(layout_file::open).transpose() {
        Ok(value) => value.flatten(),
        Err(err) => {
            eprintln!("layout: restore and save disabled: {err}");
            layout_path = None;
            None
        }
    };
    let config = config::load_startup(config_path.as_deref());
    let event_loop = EventLoop::<UiEvent>::with_user_event()
        .build()
        .expect("event loop");
    let proxy = event_loop.create_proxy();
    // Handle dueño del display (winit 0.30.13 / softbuffer 0.4.8): `D` se
    // infiere aquí, sin nombrar tipos de raw-window-handle.
    let context = Context::new(event_loop.owned_display_handle()).expect("contexto softbuffer");
    // Cwd explícito de arranque: jamás inferido; lo usan la primera pestaña
    // y las nuevas. En macOS lanzado desde Finder el cwd del proceso es `/`,
    // que no sirve como directorio de trabajo: se usa `$HOME`.
    let startup_cwd = startup_directory();
    let mut app = match App::new(context, proxy, startup_cwd, restored, config, config_path) {
        Ok(app) => app,
        Err(err) => {
            eprintln!("PTY startup failed: {err}");
            return ExitCode::FAILURE;
        }
    };
    app.apply_terminal_palette();
    event_loop.run_app(&mut app).expect("run_app");
    if let Some(path) = layout_path
        && let Err(err) = persist::save(&path, app.tabs.workspace())
    {
        eprintln!("layout: save failed: {err:?}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    fn new(
        context: Context<D>,
        proxy: EventLoopProxy<UiEvent>,
        startup_cwd: PathBuf,
        restored: Option<Workspace>,
        config: config::AppConfig,
        config_path: Option<PathBuf>,
    ) -> std::io::Result<Self> {
        let typography = Typography::new(&config);
        let mut drawer = drawer::Drawer::new();
        drawer.configure(config.ui.drawer_open, config.ui.drawer_width);

        // Fábrica de callbacks por sesión: el Wakeup se coalesce con el flag
        // propio de la sesión y el ChildExit identifica su sesión. El
        // callback corre en el hilo PTY: no bloquea, no reentra en el núcleo
        // y solo notifica vía proxy.
        let notify_proxy = proxy.clone();
        let tab_notify: Box<dyn Fn(SessionId, Arc<AtomicBool>) -> tabs::SessionNotify> =
            Box::new(move |sid: SessionId, flag: Arc<AtomicBool>| {
                let proxy = notify_proxy.clone();
                Box::new(move |event: TerminalEvent| match event {
                    TerminalEvent::Wakeup => {
                        // Solo encola cuando no hay un Wakeup pendiente.
                        if !flag.swap(true, Ordering::SeqCst) {
                            let _ = proxy.send_event(UiEvent::Wakeup(sid));
                        }
                    }
                    TerminalEvent::ChildExit(status) => {
                        let _ = proxy.send_event(UiEvent::ShellExited(sid, status));
                    }
                })
            });

        // Proxy propio del worker del drawer: despierta el bucle de eventos
        // justo después de encolar cada resultado.
        let drawer_proxy = proxy.clone();
        // Hilo propietario de clipboard: el I/O vive fuera del hilo de UI y
        // del hilo PTY; los resultados vuelven vía proxy. La UI nunca hace
        // `join`/`wait`.
        // Proxy del compositor (antes de que `proxy` se mueva al de clipboard).
        #[cfg(feature = "agent-ui")]
        let agent_proxy = proxy.clone();
        let clip_queue = clipboard::spawn_worker(move |event| {
            let _ = proxy.send_event(UiEvent::Clip(event));
        });

        // Worker único de I/O del drawer: canales acotados, `try_send` en la
        // UI y resultados con generation + id de pedido. Cada resultado
        // despierta el bucle de eventos vía proxy (sin timer ni polling).
        let (drawer_tx, drawer_rx) = drawer::spawn_worker(move || {
            let _ = drawer_proxy.send_event(UiEvent::DrawerReady);
        });

        let shell = config.shell.clone().unwrap_or_else(shell_from_env);
        let shell_metadata = std::env::var_os("FLUX_SHELL_INTEGRATION").is_some_and(|s| s == "1");
        let mut tabs = if let Some(workspace) = restored {
            tabs::TabStore::restore(workspace, &shell, shell_metadata, &tab_notify)?
        } else {
            tabs::TabStore::new().with_shell_metadata(shell_metadata)
        };
        if tabs.workspace().tabs().is_empty() {
            tabs.new_tab(&startup_cwd, &shell, &tab_notify)?;
        }
        let view = ViewState::new();
        let panels = PanelCache::new(tabs.active_leaves());

        Ok(Self {
            context,
            surface: None,
            window: None,
            view,
            typography,
            input: InteractionState::new(),
            panels,
            config,
            config_path,
            shell,
            shell_metadata,
            startup_cwd,
            tabs,
            tab_notify,
            modifiers: ModifiersState::empty(),
            search: search::SearchState::default(),
            palette: palette::PaletteState::default(),
            palette_listing_revision: 0,
            blocks: blocks::BlocksOverlay::default(),
            drawer,
            drawer_tx,
            drawer_rx,
            settings: settings::SettingsState::new(),
            toast: None,
            renaming_tab: None,
            tab_click: None,
            #[cfg(target_os = "macos")]
            titlebar: Default::default(),
            clip_queue,
            #[cfg(feature = "agent-ui")]
            composer: composer::Composer::new(),
            #[cfg(feature = "agent-ui")]
            agent_proxy,
        })
    }

    /// Drena resultados del worker del drawer y reintenta los pedidos
    /// encolados (canal acotado, `try_send`). Devuelve si algo cambió.
    pub(super) fn pump_drawer(&mut self) -> bool {
        let mut changed = false;
        while let Ok(out) = self.drawer_rx.try_recv() {
            changed |= self.drawer.accept(out);
        }
        self.drawer.pump(&mut self.drawer_tx);
        // Con la paleta abierta, los resultados del worker refrescan la lista
        // de archivos preservando la consulta escrita.
        if self.palette.is_open() && self.palette_listing_revision != self.drawer.listing_revision()
        {
            self.palette_listing_revision = self.drawer.listing_revision();
            let files = self.drawer.loaded_files();
            self.palette
                .set_items(palette::default_items(&files, &self.config.keybindings));
            changed = true;
        }
        changed
    }

    /// Sincroniza la raíz del drawer con el `cwd` del panel enfocado; al
    /// cambiar la raíz (generación nueva) se invalida el pegado.
    pub(super) fn sync_drawer_root(&mut self) {
        let root = self
            .tabs
            .workspace()
            .active_tab()
            .and_then(|tab| tab.session(tab.focused_session()))
            .map(|session| session.cwd.clone());
        if let Some(root) = root
            && self.drawer.on_panel_changed(root)
        {
            self.input.paste.invalidate();
        }
    }

    /// Present only numbers and flags from untrusted OSC hints. No cwd,
    /// command text or agent credentials can enter the window title.
    pub(super) fn update_title(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let workspace = self.tabs.workspace();
        let mut title = match workspace.active_tab_id() {
            Some(active) => {
                let index = workspace
                    .tabs()
                    .iter()
                    .position(|tab| tab.id() == active)
                    .map(|pos| pos + 1)
                    .unwrap_or(1);
                format!("flux · {index}/{}", workspace.tabs().len())
            }
            None => "flux".to_string(),
        };
        if self.shell_metadata
            && let Some(proc) = self.tabs.visible().and_then(|sid| self.tabs.session(sid))
        {
            if proc.exited.is_some() {
                title.push_str(" · PTY exited");
            } else if let Some(summary) = proc.handle.shell_summary() {
                if summary.running {
                    title.push_str(" · OSC running");
                } else if let Some((elapsed, status)) = summary.last {
                    use std::fmt::Write as _;
                    if let Some(code) = status {
                        let _ = write!(title, " · OSC exit {code} · {} ms", elapsed.as_millis());
                    } else {
                        let _ = write!(title, " · OSC done · {} ms", elapsed.as_millis());
                    }
                } else if summary.at_prompt {
                    title.push_str(" · OSC prompt");
                }
            }
        }
        if title != self.view.title() {
            window.set_title(&title);
            self.view.set_title(title);
        }
    }
}

impl<D: winit::raw_window_handle::HasDisplayHandle> ApplicationHandler<UiEvent> for App<D> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        // Coincide con packaging/com.flux.Flux.desktop: app_id en Wayland
        // y WM_CLASS en X11 comparten platform_specific.name en winit 0.30.
        // En macOS no hay `app_id`: el bundle lo define el Info.plist.
        let base = Window::default_attributes()
            .with_title("flux-app-light")
            .with_inner_size(LogicalSize::new(900.0, 600.0));
        #[cfg(all(unix, not(target_os = "macos")))]
        let attrs = WindowAttributesExtWayland::with_name(base, "com.flux.Flux", "com.flux.Flux");
        // macOS: barra de título integrada. El contenido llega hasta arriba y
        // los botones de ventana flotan sobre nuestra tabbar (el layout les
        // reserva el hueco); sin barra blanca ni título del sistema.
        #[cfg(target_os = "macos")]
        let attrs = WindowAttributesExtMacOS::with_fullsize_content_view(
            WindowAttributesExtMacOS::with_titlebar_transparent(
                WindowAttributesExtMacOS::with_title_hidden(base, true),
                true,
            ),
            true,
        );
        #[cfg(not(any(target_os = "macos", all(unix, not(target_os = "macos")))))]
        let attrs = base;
        let window = Rc::new(event_loop.create_window(attrs).expect("crear ventana"));
        window.set_ime_allowed(true);
        // Scale factor real al crear la ventana: no depender de recibir un
        // ScaleFactorChanged inicial.
        let scale = window.scale_factor();
        self.view.set_focused(window.has_focus());
        let surface = Surface::new(&self.context, Rc::clone(&window)).expect("surface softbuffer");

        self.window = Some(window);
        self.surface = Some(surface);
        self.apply_scale(scale);
        self.panels.mark_all_dirty(self.tabs.active_leaves());
        self.update_title();
        // Pedir el primer frame al iniciar.
        self.request_redraw();
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UiEvent) {
        match event {
            UiEvent::Wakeup(sid) => {
                // Enrutado puro por sesión: Wakeups de sesiones retiradas o
                // de tabs inactivas se ignoran; el de la visible marca dirty
                // (el snapshot se toma una vez por frame en `RedrawRequested`).
                if self.tabs.route_wakeup(sid) == tabs::WakeupRoute::Redraw {
                    self.panels.mark_dirty(sid);
                    if !self.pane_is_visible(sid) {
                        return;
                    }
                } else {
                    return;
                }
            }
            UiEvent::DrawerReady => {
                // Drena resultados del worker y reintenta pedidos pendientes;
                // solo repinta si algo cambió.
                if self.pump_drawer() {
                    self.request_redraw();
                }
            }
            #[cfg(feature = "agent-ui")]
            UiEvent::AgentNotify(req_id, agent) => {
                // El compositor drena texto o toma el resultado definitivo
                // una sola vez para ESE pedido; los eventos tardíos de otros
                // pedidos se ignoran. Sin timer ni polling.
                let changed = match agent {
                    flux_agent::AgentNotify::Text => self.composer.drain_text(req_id),
                    flux_agent::AgentNotify::Done => self.composer.finish(req_id),
                };
                if changed {
                    self.request_redraw();
                }
            }
            UiEvent::Clip(clipboard::ClipEvent::PasteReady(nonce, paste)) => {
                // Vigencia del resultado: nonce actual, foco y PTY visible
                // viva. Un pegado tardío, tras perder foco, con la shell de
                // la sesión visible muerta o tras un cambio de pestaña (nonce
                // ida y vuelta) se descarta.
                let Some(sid) = self.focused_input() else {
                    return;
                };
                if !self.input.paste.accepts(nonce, self.view.focused()) {
                    return;
                }
                if let Some(proc) = self.tabs.session(sid)
                    && let Some(bytes) = paste.input(proc.handle.mode().bracketed_paste)
                {
                    let _ = proc.handle.write_input(&bytes);
                }
                return;
            }
            UiEvent::Clip(clipboard::ClipEvent::Failed(message)) => {
                eprintln!("clipboard: {message}");
                self.show_toast(&format!("Portapapeles: {message}"));
                return;
            }
            UiEvent::ShellExited(sid, status) => {
                // La shell de ESA sesión terminó: se preserva su status y se
                // suelta su PTY (`shutdown` encola `Msg::Shutdown`; la
                // recolección, el join y el SIGHUP al hijo corren fuera del
                // hilo de UI). Las otras sesiones (tabs inactivas incluidas)
                // no se cierran; los eventos de sesiones retiradas se
                // ignoran. No es un error ni un cierre pedido.
                if let tabs::ExitRoute::Handled { redraw } = self.tabs.route_shell_exit(sid, status)
                    && redraw
                {
                    self.input.selection.invalidate_session(sid);
                    self.panels.mark_dirty(sid);
                } else {
                    return;
                }
            }
        }
        self.request_redraw();
    }

    /// El timer del toast (`ControlFlow::WaitUntil`) despierta el bucle una
    /// sola vez al expirar: se retira el toast y se repinta (sin polling).
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. })
            && self
                .toast
                .as_ref()
                .is_some_and(|toast| !toast.active(Instant::now()))
        {
            self.toast = None;
            self.request_redraw();
        }
    }

    /// Dormir hasta el próximo vencimiento; sin toast ni arrastre no hay timer.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let deadline = self
            .toast
            .as_ref()
            .filter(|toast| toast.active(now))
            .map(|toast| toast.expires_at);
        #[cfg(target_os = "macos")]
        let deadline = deadline
            .into_iter()
            .chain(
                self.window
                    .as_ref()
                    .and_then(|window| self.titlebar.update(window, now)),
            )
            .min();
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.dispatch_window_event(event_loop, event);
    }
}

#[cfg(test)]
mod tests {
    use super::startup_directory_from;
    use std::path::{Path, PathBuf};

    #[test]
    fn cwd_de_arranque_usa_home_solo_en_la_raiz_de_macos() {
        let home = PathBuf::from("/Users/dev");
        let root = PathBuf::from("/");
        let project = PathBuf::from("/Users/dev/proj");
        assert_eq!(
            startup_directory_from(project.clone(), Some(home.clone())),
            project
        );
        if cfg!(target_os = "macos") {
            assert_eq!(
                startup_directory_from(root.clone(), Some(home)),
                Path::new("/Users/dev")
            );
            // Sin HOME válido se mantiene el cwd real.
            assert_eq!(startup_directory_from(root.clone(), None), root);
        } else {
            assert_eq!(startup_directory_from(root.clone(), Some(home)), root);
        }
    }
}
