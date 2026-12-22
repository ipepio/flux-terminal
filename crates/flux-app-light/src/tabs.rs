//! Registro de pestañas P2.2a: [`flux_workspace::Workspace`] es la fuente
//! única de IDs, foco y topología; cada `SessionId` tiene una PTY real.
//!
//! - `new_tab` crea la tab en el workspace con `cwd` explícito (jamás
//!   inferido) y spawnea su PTY; si el spawn falla la tab se revierte
//!   (`close_tab`): ni arranque ni pestaña nueva dejan estado fantasma.
//! - Enrutado de eventos de sesión puro y probado sin PTY:
//!   [`TabStore::route_wakeup`] y [`TabStore::route_shell_exit`] ignoran
//!   sesiones retiradas y Wakeups de sesiones no visibles; el `ChildExit`
//!   preserva el `ExitStatus` de su sesión sin cerrar las otras (incluidas
//!   tabs inactivas).
//! - Cierre de tab: `shutdown` de sus PTY (no bloqueante, sin join en el hilo
//!   de UI) y borrado del registro.
//! - Ciclo de pestañas: [`TabStore::activate_neighbor`] activa anterior o
//!   siguiente con vuelta circular.
//!
//! Los callbacks de spawn son de fábrica por sesión (`SessionId` + flag de
//! coalescencia): el Wakeup se coalesce por sesión con un
//! `Arc<AtomicBool>` propio y el `ChildExit` identifica su sesión.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use flux_terminal::{CoreDimensions, SessionCwd, TerminalEvent, TerminalHandle};
use flux_workspace::{Direction, SessionId, TabId, Workspace, WorkspaceError};

/// Geometría inicial de la PTY hasta el primer resize real.
const INITIAL_COLUMNS: usize = 107;
const INITIAL_ROWS: usize = 35;

/// Callback de eventos de una sesión (no bloqueante, `Send + Sync + 'static`).
pub type SessionNotify = Box<dyn Fn(TerminalEvent) + Send + Sync + 'static>;

/// Fábrica de callbacks de spawn por sesión: recibe el `SessionId` y el flag
/// de coalescencia de la sesión y devuelve su callback de eventos.
pub type NotifyFactory<'a> = &'a (dyn Fn(SessionId, Arc<AtomicBool>) -> SessionNotify + 'a);

/// PTY real de una sesión y su status de salida preservado.
pub struct SessionProc {
    pub handle: Box<dyn TerminalHandle>,
    /// `ExitStatus` preservado desde [`TerminalEvent::ChildExit`] hasta el
    /// cierre de la tab; `None` mientras la shell vive.
    pub exited: Option<ExitStatus>,
}

/// Resultado de enrutar un Wakeup de una sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeupRoute {
    /// Sesión retirada o no visible: no se pide redraw.
    Ignore,
    /// Sesión visible: se reinicia su flag de coalescencia y hay que redraw.
    Redraw,
}

/// Resultado de enrutar un ChildExit de una sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitRoute {
    /// Sesión retirada: el evento se ignora.
    Ignore,
    /// Sesión marcada como salida; `redraw` solo si es la visible.
    Handled { redraw: bool },
}

/// Registro de tabs: workspace (fuente única de IDs/foco) + una PTY real por
/// sesión + flag de coalescencia por sesión.
pub struct TabStore {
    workspace: Workspace,
    sessions: HashMap<SessionId, SessionProc>,
    pending: HashMap<SessionId, Arc<AtomicBool>>,
    shell_metadata: bool,
}

impl Default for TabStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TabStore {
    pub fn new() -> Self {
        Self {
            workspace: Workspace::new(),
            sessions: HashMap::new(),
            pending: HashMap::new(),
            shell_metadata: false,
        }
    }

    pub fn with_shell_metadata(mut self, enabled: bool) -> Self {
        self.shell_metadata = enabled;
        self
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Spawns fresh shells; no prior input or runtime state is restored.
    /// A partial failure drops all successfully opened handles. The caller
    /// must abort startup, not reuse IDs in the same event loop.
    pub fn restore(
        workspace: Workspace,
        shell: &str,
        shell_metadata: bool,
        factory: NotifyFactory<'_>,
    ) -> io::Result<Self> {
        let mut store = Self::new().with_shell_metadata(shell_metadata);
        for session in workspace.tabs().iter().flat_map(|tab| tab.sessions()) {
            store.spawn_session(session.id, SessionCwd::Path(&session.cwd), shell, factory)?;
        }
        store.workspace = workspace;
        Ok(store)
    }

    fn spawn_session(
        &mut self,
        sid: SessionId,
        cwd: SessionCwd<'_>,
        shell: &str,
        factory: NotifyFactory<'_>,
    ) -> io::Result<()> {
        let flag = Arc::new(AtomicBool::new(false));
        let handle = flux_terminal::spawn_session_in(
            CoreDimensions::new(INITIAL_COLUMNS, INITIAL_ROWS),
            shell,
            cwd,
            self.shell_metadata,
            factory(sid, Arc::clone(&flag)),
        )?;
        self.sessions.insert(
            sid,
            SessionProc {
                handle: Box::new(handle),
                exited: None,
            },
        );
        self.pending.insert(sid, flag);
        Ok(())
    }

    /// Mutable borrow of the workspace (used in tests to assemble mock
    /// stores; the app itself goes through `new_tab`/`close_tab`).
    #[cfg(test)]
    pub fn workspace_mut(&mut self) -> &mut Workspace {
        &mut self.workspace
    }

    /// Sesión visible: hoja enfocada de la tab activa; `None` sin tabs.
    pub fn visible(&self) -> Option<SessionId> {
        self.workspace.focused_session()
    }

    pub fn session(&self, sid: SessionId) -> Option<&SessionProc> {
        self.sessions.get(&sid)
    }

    pub fn session_mut(&mut self, sid: SessionId) -> Option<&mut SessionProc> {
        self.sessions.get_mut(&sid)
    }

    /// ¿La sesión visible ya terminó su shell?
    #[cfg(test)]
    fn visible_exited(&self) -> bool {
        self.visible().is_some_and(|sid| {
            self.sessions
                .get(&sid)
                .is_some_and(|proc| proc.exited.is_some())
        })
    }

    /// Crea una tab con `cwd` explícito y spawnea su PTY real.
    ///
    /// `factory` recibe el `SessionId` y el flag de coalescencia de la sesión
    /// y devuelve el callback de eventos (debe ser no bloqueante). Si el
    /// spawn falla, la tab se cierra en el workspace: no queda estado
    /// fantasma.
    pub fn new_tab(
        &mut self,
        cwd: &Path,
        shell: &str,
        factory: NotifyFactory<'_>,
    ) -> Result<SessionId, io::Error> {
        let previous = self.workspace.active_tab_id();
        let tab = self
            .workspace
            .create_tab(cwd.to_path_buf())
            .map_err(|err| io::Error::other(format!("workspace: {err:?}")))?;
        let sid = self
            .workspace
            .focused_session()
            .expect("tab nueva con una hoja enfocada");
        if let Err(err) = self.spawn_session(sid, SessionCwd::Path(cwd), shell, factory) {
            // Reversión: preservar la sesión enfocada, incluso para
            // operaciones de clipboard aún pendientes de respuesta.
            let _ = self.workspace.close_tab(tab);
            if let Some(previous) = previous {
                let _ = self.workspace.activate_tab(previous);
            }
            return Err(err);
        }
        Ok(sid)
    }

    /// Cierra una tab: `shutdown` de sus PTY (no bloqueante, sin join) y
    /// borrado de su registro.
    pub fn close_tab(&mut self, id: TabId) -> Result<(), WorkspaceError> {
        let leaves: Vec<SessionId> = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.id() == id)
            .map(|tab| tab.leaves())
            .unwrap_or_default();
        self.workspace.close_tab(id)?;
        for sid in leaves {
            if let Some(mut proc) = self.sessions.remove(&sid) {
                proc.handle.shutdown();
            }
            self.pending.remove(&sid);
        }
        Ok(())
    }

    /// Actualiza la paleta de consultas de color en todas las sesiones.
    pub fn set_palette(&self, palette: flux_terminal::TerminalPalette) {
        for proc in self.sessions.values() {
            proc.handle.set_palette(palette.clone());
        }
    }

    /// Suelta todos los handles sin join (cierre de ventana / salida).
    pub fn shutdown_all(&mut self) {
        for proc in self.sessions.values_mut() {
            proc.handle.shutdown();
        }
    }

    /// Libera la coalescencia solo al consumir el evento encolado. Un
    /// cambio de tab no implica que ese evento ya se haya entregado.
    /// El redraw solo si la sesión pertenece a la tab activa (sin redraw
    /// para otras tabs).
    pub fn route_wakeup(&mut self, sid: SessionId) -> WakeupRoute {
        let Some(flag) = self.pending.get(&sid) else {
            return WakeupRoute::Ignore;
        };
        flag.store(false, Ordering::SeqCst);
        if self.in_active_tab(sid) {
            WakeupRoute::Redraw
        } else {
            WakeupRoute::Ignore
        }
    }

    /// ¿La sesión pertenece a la tab activa (alguna hoja de su layout)?
    fn in_active_tab(&self, sid: SessionId) -> bool {
        self.workspace
            .active_tab()
            .is_some_and(|tab| tab.leaves().contains(&sid))
    }

    /// Enruta un ChildExit: ignorado si la sesión fue retirada; si existe,
    /// preserva su status, suelta su PTY y marca redraw solo si pertenece a
    /// la tab activa (las otras sesiones no se cierran, ni se repinta nada
    /// de otras tabs).
    pub fn route_shell_exit(&mut self, sid: SessionId, status: ExitStatus) -> ExitRoute {
        let Some(proc) = self.sessions.get_mut(&sid) else {
            return ExitRoute::Ignore;
        };
        proc.exited = Some(status);
        proc.handle.shutdown();
        ExitRoute::Handled {
            redraw: self.in_active_tab(sid),
        }
    }

    /// Hojas de la tab activa en preorden (orden del ciclo y de la caché).
    pub fn active_leaves(&self) -> Vec<SessionId> {
        self.workspace
            .active_tab()
            .map(|tab| tab.leaves())
            .unwrap_or_default()
    }

    /// Split de la hoja enfocada: la sesión nueva recibe su propia PTY real
    /// con el cwd vivo de la shell local (o el de arranque si no está disponible).
    ///
    /// Si el spawn falla, la topología se revierte (`close_leaf` colapsa la
    /// rama) y el foco no cambia: no queda estado fantasma. Los IDs del
    /// intento fallido quedan consumidos (contador monótono): no se
    /// reutilizan.
    pub fn split_focused(
        &mut self,
        direction: Direction,
        shell: &str,
        factory: NotifyFactory<'_>,
    ) -> Result<SessionId, io::Error> {
        let source = self
            .workspace
            .active_tab()
            .and_then(|tab| tab.session(tab.focused_session()))
            .ok_or_else(|| io::Error::other("workspace: sesión enfocada sin cwd"))?;
        let directory = self
            .session(source.id)
            .filter(|proc| proc.exited.is_none())
            .and_then(|proc| proc.handle.shell_directory());
        let fallback = source.cwd.clone();
        let cwd = directory
            .as_ref()
            .map_or(SessionCwd::Path(&fallback), SessionCwd::Captured);
        let new = self
            .workspace
            .split_focused_in(direction, directory.as_ref().map(|dir| dir.path()))
            .map_err(|err| io::Error::other(format!("workspace: {err:?}")))?;
        if let Err(err) = self.spawn_session(new, cwd, shell, factory) {
            // Reversión de topología: la rama colapsa y se conserva el foco.
            let _ = self.workspace.close_leaf(new);
            return Err(err);
        }
        let _ = self.workspace.focus_session(new);
        Ok(new)
    }

    /// Cierra el panel enfocado: la rama colapsa al superviviente (sin
    /// cerrar las otras hojas) y la sesión sale del registro con `shutdown`
    /// no bloqueante.
    pub fn close_focused(&mut self) -> Result<(), WorkspaceError> {
        let sid = self
            .workspace
            .focused_session()
            .ok_or(WorkspaceError::NoActiveTab)?;
        self.workspace.close_leaf(sid)?;
        if let Some(mut proc) = self.sessions.remove(&sid) {
            proc.handle.shutdown();
        }
        self.pending.remove(&sid);
        Ok(())
    }

    /// Enfoca una sesión (clic y ciclo de paneles).
    pub fn focus_session(&mut self, sid: SessionId) -> Result<(), WorkspaceError> {
        self.workspace.focus_session(sid)
    }

    /// Ciclo de foco entre paneles visibles (preorden de la tab activa);
    /// devuelve el nuevo foco. `None` con menos de dos paneles visibles.
    pub fn cycle_focus(&mut self, forward: bool, visible: &[SessionId]) -> Option<SessionId> {
        if visible.len() < 2 {
            return None;
        }
        let current = self.workspace.focused_session()?;
        let pos = visible.iter().position(|s| *s == current).unwrap_or(0);
        let next = if forward {
            (pos + 1) % visible.len()
        } else {
            (pos + visible.len() - 1) % visible.len()
        };
        let target = visible[next];
        self.workspace.focus_session(target).ok()?;
        Some(target)
    }

    pub fn set_split_ratio(&mut self, split: flux_workspace::SplitId, ratio: u16) -> bool {
        self.workspace.set_ratio(split, ratio).is_ok()
    }

    pub fn rename_active_tab(&mut self, title: Option<String>) -> bool {
        self.workspace
            .active_tab_id()
            .is_some_and(|id| self.workspace.rename_tab(id, title).is_ok())
    }

    pub fn move_active_tab(&mut self, forward: bool) -> bool {
        let Some(id) = self.workspace.active_tab_id() else {
            return false;
        };
        let tabs = self.workspace.tabs();
        let Some(index) = tabs.iter().position(|tab| tab.id() == id) else {
            return false;
        };
        let next = if forward {
            (index + 1 < tabs.len()).then_some(index + 1)
        } else {
            index.checked_sub(1)
        };
        next.is_some_and(|next| self.workspace.move_tab(id, next).is_ok())
    }

    /// Activa la tab por ID y devuelve su sesión enfocada.
    pub fn activate_tab(&mut self, id: TabId) -> Option<SessionId> {
        self.workspace.activate_tab(id).ok()?;
        self.visible()
    }

    /// Activa la tab anterior (`forward = false`) o siguiente (`true`) con
    /// vuelta circular; devuelve la nueva sesión visible.
    pub fn activate_neighbor(&mut self, forward: bool) -> Option<SessionId> {
        let ids: Vec<TabId> = self.workspace.tabs().iter().map(|tab| tab.id()).collect();
        if ids.is_empty() {
            return None;
        }
        let current = self.workspace.active_tab_id()?;
        let pos = ids.iter().position(|id| *id == current)?;
        let next = if forward {
            (pos + 1) % ids.len()
        } else {
            (pos + ids.len() - 1) % ids.len()
        };
        self.activate_tab(ids[next])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flux_terminal::{SnapshotCell, TerminalMode, VisibleSnapshot};
    use std::os::unix::process::ExitStatusExt;
    use std::path::PathBuf;
    use std::time::Duration;

    /// Handle simulado: el enrutado puro no necesita PTY.
    struct MockTerm;

    impl TerminalHandle for MockTerm {
        fn write_input(&self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }
        fn resize(&mut self, _: usize, _: usize) {}
        fn grid_snapshot(&self) -> Vec<String> {
            vec![]
        }
        fn visible_snapshot(&self) -> VisibleSnapshot {
            VisibleSnapshot {
                dimensions: CoreDimensions::new(2, 1),
                scrollback_offset: 0,
                rows: vec![],
                cursor: None,
                mode: TerminalMode::default(),
            }
        }
        fn mode(&self) -> TerminalMode {
            TerminalMode::default()
        }
        fn scrollback_snapshot(&self, _: usize) -> Vec<Vec<SnapshotCell>> {
            vec![]
        }
        fn scroll_display(&self, _: i32) -> usize {
            0
        }
        fn scroll_to_bottom(&self) {}
        fn shutdown(&mut self) {}
    }

    /// Store con `n` tabs simuladas; devuelve sus sesiones en orden.
    fn mock_store(n: usize) -> (TabStore, Vec<SessionId>) {
        let mut store = TabStore::new();
        let mut sids = Vec::new();
        for i in 0..n {
            store
                .workspace_mut()
                .create_tab(PathBuf::from(format!("/tmp/flux-mock-{i}")))
                .unwrap();
            let sid = store.workspace().focused_session().unwrap();
            sids.push(sid);
            store.sessions.insert(
                sid,
                SessionProc {
                    handle: Box::new(MockTerm),
                    exited: None,
                },
            );
            store.pending.insert(sid, Arc::new(AtomicBool::new(false)));
        }
        (store, sids)
    }

    #[test]
    fn reordena_tab_sin_envolver_ni_cambiar_el_foco() {
        let (mut store, sids) = mock_store(3);
        let active = store.workspace().active_tab_id().unwrap();
        assert!(!store.move_active_tab(true));
        assert!(store.move_active_tab(false));
        assert_eq!(store.workspace().tabs()[1].id(), active);
        assert!(store.move_active_tab(false));
        assert!(!store.move_active_tab(false));
        assert_eq!(store.workspace().tabs()[0].id(), active);
        assert!(store.move_active_tab(true));
        assert_eq!(store.workspace().tabs()[1].id(), active);
        assert_eq!(store.visible(), Some(sids[2]));
    }

    /// Wakeup de sesión retirada o de tab inactiva se ignora; el de la
    /// sesión visible reinicia su flag y pide redraw.
    #[test]
    fn enrutado_wakeup_caducado_y_retirado() {
        let (mut store, sids) = mock_store(2);
        let visible = store.visible().unwrap();
        let other = *sids.iter().find(|sid| **sid != visible).unwrap();
        // Sesión de otro store: ID válido pero retirado de este (el contador
        // es por store, así que se toma un ID por encima de los presentes).
        let (_removed_store, removed_sids) = mock_store(3);
        let removed = removed_sids[2];

        // Otra tab: sin redraw, pero sí se consumió su evento.
        store.pending[&other].store(true, Ordering::SeqCst);
        store.activate_neighbor(true);
        store.activate_neighbor(false);
        assert!(store.pending[&other].load(Ordering::SeqCst));
        assert_eq!(store.route_wakeup(other), WakeupRoute::Ignore);
        assert!(!store.pending[&other].load(Ordering::SeqCst));
        // Sesión retirada: ignorado.
        assert_eq!(store.route_wakeup(removed), WakeupRoute::Ignore);
        // Sesión visible: redraw y flag reiniciado.
        store
            .pending
            .get(&visible)
            .unwrap()
            .store(true, Ordering::SeqCst);
        assert_eq!(store.route_wakeup(visible), WakeupRoute::Redraw);
        assert!(!store.pending.get(&visible).unwrap().load(Ordering::SeqCst));
    }

    #[test]
    fn error_de_spawn_preserva_tab_activa_y_no_deja_sesion() {
        let (mut store, _) = mock_store(2);
        let before = store.visible();
        let factory = |_, _| -> SessionNotify { Box::new(|_| {}) };
        let err = store.new_tab(Path::new("/"), "/", &factory).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(store.visible(), before);
        assert_eq!(store.sessions.len(), 2);
        assert_eq!(store.workspace().tabs().len(), 2);
    }

    /// ChildExit de sesión retirada se ignora; el de una sesión preserva su
    /// status sin cerrar las otras (incluida la visible).
    #[test]
    fn enrutado_child_exit_retirado_y_status_preservado() {
        let (mut store, sids) = mock_store(2);
        let visible = store.visible().unwrap();
        let other = *sids.iter().find(|sid| **sid != visible).unwrap();
        let (_removed_store, removed_sids) = mock_store(3);
        let removed = removed_sids[2];
        let status = ExitStatus::from_raw(3);

        assert_eq!(store.route_shell_exit(removed, status), ExitRoute::Ignore);
        // Sesión no visible: se marca y preserva status, sin redraw.
        assert_eq!(
            store.route_shell_exit(other, status),
            ExitRoute::Handled { redraw: false }
        );
        assert_eq!(store.session(other).unwrap().exited, Some(status));
        // La sesión visible sigue viva hasta su propio ChildExit.
        assert_eq!(store.session(visible).unwrap().exited, None);
        assert!(!store.visible_exited());
        // ChildExit de la visible: redraw y `visible_exited`.
        assert_eq!(
            store.route_shell_exit(visible, status),
            ExitRoute::Handled { redraw: true }
        );
        assert!(store.visible_exited());
        // Las sesiones siguen registradas (no se cierran por el exit).
        assert_eq!(store.sessions.len(), 2);
    }

    /// Ciclo anterior/siguiente con vuelta circular y cierre de la tab
    /// activa: la sesión visible pasa a una restante; la última cierra limpia.
    #[test]
    fn ciclo_de_tabs_y_cierre_de_la_activa() {
        let (mut store, sids) = mock_store(3);
        let v0 = store.visible().unwrap();
        let v1 = store.activate_neighbor(true).unwrap();
        assert_ne!(v1, v0);
        let v2 = store.activate_neighbor(true).unwrap();
        assert_ne!(v2, v1);
        // Vuelta circular al inicio.
        assert_eq!(store.activate_neighbor(true).unwrap(), v0);
        // Vuelta atrás.
        assert_eq!(store.activate_neighbor(false).unwrap(), v2);

        // Cerrar la tab activa: queda una visible entre las restantes.
        let active = store.workspace().active_tab_id().unwrap();
        store.close_tab(active).unwrap();
        assert_eq!(store.workspace().tabs().len(), 2);
        assert!(store.visible().is_some());

        // Cerrar todas: sin sesiones ni tab activa.
        for id in store
            .workspace()
            .tabs()
            .iter()
            .map(|tab| tab.id())
            .collect::<Vec<_>>()
        {
            store.close_tab(id).unwrap();
        }
        assert_eq!(store.visible(), None);
        assert!(store.sessions.is_empty());
        assert_eq!(store.workspace().tabs().len(), 0);
        // Las sesiones cerradas ya no enrutan.
        assert_eq!(store.route_wakeup(sids[0]), WakeupRoute::Ignore);
    }

    /// PTY real con `cwd` explícito: la shell arranca en ese directorio (la
    /// salida de `pwd` lo confirma) y el workspace guarda el cwd explícito.
    #[test]
    fn pty_real_con_cwd_explicito() {
        let dir = std::env::temp_dir().join(format!("flux-p2-tabs-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel::<TerminalEvent>();
        let mut store = TabStore::new();
        let sid = store
            .new_tab(&dir, "/bin/sh", &|_sid: SessionId,
                                        _flag: Arc<AtomicBool>|
             -> Box<
                dyn Fn(TerminalEvent) + Send + Sync + 'static,
            > {
                let tx = tx.clone();
                Box::new(move |event: TerminalEvent| {
                    let _ = tx.send(event);
                })
            })
            .unwrap();

        let proc = store.session_mut(sid).unwrap();
        proc.handle.write_input(b"pwd\r").unwrap();
        // Sondeo del snapshot hasta que el cwd explícito aparezca (≤ 2 s).
        let needle = dir.to_string_lossy().into_owned();
        let found = (0..200).any(|_| {
            let text: String = store
                .session(sid)
                .unwrap()
                .handle
                .visible_snapshot()
                .rows
                .iter()
                .flatten()
                .map(|cell: &SnapshotCell| cell.base)
                .collect();
            if text.contains(&needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
            false
        });
        assert!(
            found,
            "el cwd explícito debe aparecer en la salida de la PTY"
        );
        assert_eq!(store.workspace().tabs()[0].session(sid).unwrap().cwd, dir);

        store.shutdown_all();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// PTY real que muere sola (`/bin/true`): su `ChildExit` preserva el
    /// status y no cierra la otra sesión (tab inactiva incluida).
    #[test]
    fn child_exit_real_no_cierra_otras_sesiones() {
        let dir = std::env::temp_dir().join(format!("flux-p2-tabs-exit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<TerminalEvent>();
        let mut store = TabStore::new();
        let factory = |_: SessionId,
                       _: Arc<AtomicBool>|
         -> Box<dyn Fn(TerminalEvent) + Send + Sync + 'static> {
            let tx = tx.clone();
            Box::new(move |event: TerminalEvent| {
                let _ = tx.send(event);
            })
        };
        // macOS no trae `/bin/true`; el equivalente está en `/usr/bin/true`.
        #[cfg(target_os = "macos")]
        let true_shell = "/usr/bin/true";
        #[cfg(not(target_os = "macos"))]
        let true_shell = "/bin/true";
        let exiting = store.new_tab(&dir, true_shell, &factory).unwrap();
        let alive = store.new_tab(&dir, "/bin/sh", &factory).unwrap();
        assert_ne!(exiting, alive);

        // El ChildExit de `/bin/true` llega con su status (≤ 5 s).
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut status = None;
        while status.is_none() && std::time::Instant::now() < deadline {
            if let Ok(TerminalEvent::ChildExit(st)) = rx.recv_timeout(Duration::from_millis(100)) {
                status = Some(st);
            }
        }
        let status = status.expect("ChildExit de /bin/true en 5 s");
        assert_eq!(
            store.route_shell_exit(exiting, status),
            ExitRoute::Handled {
                redraw: store.visible() == Some(exiting)
            }
        );
        assert_eq!(store.session(exiting).unwrap().exited, Some(status));
        // La otra sesión (tab inactiva) sigue viva y sin exit.
        assert_eq!(store.session(alive).unwrap().exited, None);
        assert_eq!(store.sessions.len(), 2);

        store.shutdown_all();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn split_hereda_cd_real_sin_hooks_y_no_confia_en_osc() {
        // El kernel de macOS informa /private/var aunque TMPDIR use /var.
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("flux-cwd-{}", std::process::id()));
        let nested = dir.join("con espacios");
        std::fs::create_dir_all(&nested).unwrap();
        let factory = |_: SessionId,
                       _: Arc<AtomicBool>|
         -> Box<dyn Fn(TerminalEvent) + Send + Sync> { Box::new(|_| {}) };
        let mut store = TabStore::new().with_shell_metadata(true);
        let first = store.new_tab(&dir, "/bin/sh", &factory).unwrap();
        let handle = &store.session(first).unwrap().handle;
        handle
            .write_input(b"cd 'con espacios' && printf '\\033]7;file:///tmp\\007'\n")
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while handle.shell_snapshot().unwrap().cwd.as_deref() != Some(Path::new("/tmp")) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let second = store
            .split_focused(Direction::Vertical, "/bin/sh", &factory)
            .unwrap();
        assert_eq!(
            store
                .workspace
                .active_tab()
                .unwrap()
                .session(second)
                .unwrap()
                .cwd,
            nested
        );
        assert_eq!(
            store
                .session(second)
                .unwrap()
                .handle
                .shell_directory()
                .unwrap()
                .path(),
            nested
        );
        std::fs::remove_dir(&nested).unwrap();
        store.focus_session(first).unwrap();
        let fallback = store
            .split_focused(Direction::Horizontal, "/bin/sh", &factory)
            .unwrap();
        assert_eq!(
            store
                .session(fallback)
                .unwrap()
                .handle
                .shell_directory()
                .unwrap()
                .path(),
            dir
        );
        store.shutdown_all();
        std::fs::remove_dir(&dir).unwrap();
    }

    /// Split real: el panel nuevo recibe su PTY y el foco; un fallo de spawn
    /// revierte topología y foco sin reutilizar IDs de un spawn previo.
    #[test]
    fn split_real_foco_y_reversion_sin_ids_reutilizados() {
        let dir = std::env::temp_dir().join(format!("flux-p2-splits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel::<TerminalEvent>();
        let factory = |_: SessionId,
                       _: Arc<AtomicBool>|
         -> Box<dyn Fn(TerminalEvent) + Send + Sync + 'static> {
            let tx = tx.clone();
            Box::new(move |event: TerminalEvent| {
                let _ = tx.send(event);
            })
        };
        let mut store = TabStore::new();
        let first = store.new_tab(&dir, "/bin/sh", &factory).unwrap();
        let second = store
            .split_focused(Direction::Horizontal, "/bin/sh", &factory)
            .unwrap();
        assert_ne!(first, second);
        // Foco del panel nuevo.
        assert_eq!(store.visible(), Some(second));
        assert_eq!(store.active_leaves(), vec![first, second]);

        // Fallo de spawn: topología y foco revierten; IDs consumidos no se
        // reutilizan.
        let err = store.split_focused(Direction::Vertical, "/bin/sh-no-existe", &factory);
        assert!(err.is_err());
        assert_eq!(store.active_leaves(), vec![first, second]);
        assert_eq!(store.visible(), Some(second));

        // Un split posterior obtiene IDs frescos (contador monótono).
        let third = store
            .split_focused(Direction::Vertical, "/bin/sh", &factory)
            .unwrap();
        assert_ne!(third, first);
        assert_ne!(third, second);
        assert_eq!(store.active_leaves(), vec![first, second, third]);

        store.shutdown_all();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Cerrar el panel enfocado colapsa la rama al superviviente sin cerrar
    /// las otras hojas.
    #[test]
    fn close_panel_colapsa_sin_cerrar_otras() {
        let mut store = TabStore::new();
        store
            .workspace_mut()
            .create_tab(PathBuf::from("/tmp/flux-mock"))
            .unwrap();
        let a = store.workspace().focused_session().unwrap();
        let b = store
            .workspace_mut()
            .split_focused(Direction::Horizontal)
            .unwrap();
        assert_ne!(a, b);
        store.workspace_mut().focus_session(b).unwrap();
        for sid in [a, b] {
            store.sessions.insert(
                sid,
                SessionProc {
                    handle: Box::new(MockTerm),
                    exited: None,
                },
            );
            store.pending.insert(sid, Arc::new(AtomicBool::new(false)));
        }

        store.close_focused().unwrap();
        // La rama colapsa: queda `a` enfocada y registrada; `b` fuera.
        assert_eq!(store.visible(), Some(a));
        assert_eq!(store.active_leaves(), vec![a]);
        assert!(store.session(a).is_some());
        assert!(store.session(b).is_none());
        // El ciclo con un solo panel visible no mueve el foco.
        assert_eq!(store.cycle_focus(true, &[a]), None);
    }

    /// Ciclo de foco entre paneles visibles con vuelta circular.
    #[test]
    fn ciclo_de_foco_entre_paneles_visibles() {
        let mut store = TabStore::new();
        store
            .workspace_mut()
            .create_tab(PathBuf::from("/tmp/flux-mock"))
            .unwrap();
        let a = store.workspace().focused_session().unwrap();
        let b = store
            .workspace_mut()
            .split_focused(Direction::Horizontal)
            .unwrap();
        store.workspace_mut().focus_session(b).unwrap();
        let c = store
            .workspace_mut()
            .split_focused(Direction::Vertical)
            .unwrap();
        // El split no mueve el foco: queda en `b`.
        let visible = [a, b, c];
        assert_eq!(store.cycle_focus(true, &visible), Some(c));
        assert_eq!(store.cycle_focus(true, &visible), Some(a));
        // Vuelta circular al inicio.
        assert_eq!(store.cycle_focus(true, &visible), Some(b));
        assert_eq!(store.cycle_focus(false, &visible), Some(a));
    }

    #[test]
    fn store_vacio_y_foco_ajeno_no_mutan_estado() {
        let (mut store, _) = mock_store(0);
        assert_eq!(store.visible(), None);
        assert!(store.active_leaves().is_empty());
        assert_eq!(store.activate_neighbor(true), None);
        assert_eq!(store.activate_neighbor(false), None);
        assert!(!store.move_active_tab(true));
        assert!(!store.move_active_tab(false));
        assert!(!store.rename_active_tab(Some("t".into())));
        assert!(store.close_focused().is_err());
        assert_eq!(store.cycle_focus(true, &[]), None);

        let (mut store, _) = mock_store(2);
        let (_other, foreign) = mock_store(3);
        let focused = store.visible().unwrap();
        assert!(store.focus_session(foreign[2]).is_err());
        assert_eq!(store.visible(), Some(focused));
        assert_eq!(store.cycle_focus(true, &[focused]), None);
    }
}
