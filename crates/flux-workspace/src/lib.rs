//! Modelo puro del multiplexer de Flux (P2.1): tabs, sesiones y splits sin
//! UI, sin PTYs y sin procesos.
//!
//! ## IDs tipados estables
//!
//! [`TabId`], [`SessionId`] y [`SplitId`] son newtypes de `u64` entregados
//! por un contador monótono único del [`Workspace`]: nunca se reutilizan.
//! Cambiar la topología (split, cerrar hoja, colapsar rama, mover tab) no
//! reemplaza IDs existentes.
//!
//! ## Árbol Leaf/Split
//!
//! Cada tab tiene un árbol [`Node`]: hojas con una sesión y nudos [`Node::Split`]
//! con dirección ([`Direction`]) y `ratio` entero por mil validado
//! (1..=`MAX_RATIO`). `split_focused` conserva la sesión original en la
//! primera rama y crea una sesión nueva (mismo `cwd`) en la segunda.
//!
//! ## Límites
//!
//! [`MAX_TABS`], [`MAX_LEAVES`] y [`MAX_DEPTH`] acotan tabs, hojas por tab y
//! profundidad de splits; excederlos es un error, no un clamp silencioso.
//!
//! ## Lectura para el frontend
//!
//! El frontend derive rectángulos y foco sin duplicar estado: [`Workspace`]
//! expone tabs/árbol/foco y [`layout`] calcula los rectángulos puros de cada
//! hoja a partir del árbol y un tamaño.
//!
//! ## Persistencia
//!
//! Ver [`persist`]: JSON versionado con validación al cargar y escritura
//! atómica. No se persisten procesos, scrollback ni secretos: solo IDs,
//! topología, ratio, foco y `cwd` explícito.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub mod persist;

/// Tabs máximas por workspace.
pub const MAX_TABS: usize = 32;

/// Máximo global de sesiones (hojas) del workspace: acota el número de PTYs
/// vivos al restaurar (32 tabs × 64 hojas permitiría 2048).
pub const MAX_SESSIONS: usize = 32;
/// Hojas máximas por tab.
pub const MAX_LEAVES: usize = 64;
/// Profundidad máxima de splits por tab.
pub const MAX_DEPTH: usize = 8;
/// Ratio máximo por mil (el ratio válido es 1..=MAX_RATIO).
pub const MAX_RATIO: u16 = 999;
/// Ratio por defecto de un split nuevo: mitad y mitad.
pub const DEFAULT_RATIO: u16 = 500;

macro_rules! typed_id {
    ($name:ident) => {
        /// ID tipado y estable: monótono, nunca reutilizado.
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        pub struct $name(u64);

        impl $name {
            /// Valor entero estable (para diagnósticos y pruebas).
            pub fn as_u64(self) -> u64 {
                self.0
            }
        }
    };
}

typed_id!(TabId);
typed_id!(SessionId);
typed_id!(SplitId);

/// Dirección de un split: `Horizontal` divide el ancho (hijos lado a lado),
/// `Vertical` divide el alto (hijos apilados).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Horizontal,
    Vertical,
}

/// Nodo del árbol de un tab: hoja con sesión o split con dirección y ratio
/// por mil.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Node {
    Leaf {
        session: SessionId,
    },
    Split {
        id: SplitId,
        direction: Direction,
        ratio: u16,
        first: Box<Node>,
        second: Box<Node>,
    },
}

/// Sesión de terminal del modelo: solo identidad y `cwd` explícito. Los
/// procesos reales, el scrollback y los secretos no viven aquí ni se
/// persisten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub cwd: PathBuf,
}

/// Tab: árbol de hojas, sesiones propias y hoja enfocada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    id: TabId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    sessions: Vec<Session>,
    root: Node,
    focused: SessionId,
}

impl Tab {
    pub fn id(&self) -> TabId {
        self.id
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Raíz del árbol. El frontend deriva rectángulos con [`Tab::layout`].
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Rectángulos de cada hoja en orden de preorden, relativos a (0, 0).
    pub fn layout(&self, width: u32, height: u32) -> Vec<(SessionId, Rect)> {
        let mut out = Vec::new();
        walk_layout(
            self.root(),
            Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
            &mut |session, rect| out.push((session, rect)),
            &mut |_| {},
        );
        out
    }

    /// Divisores en preorden, con el mismo corte en celdas que [`Tab::layout`].
    pub fn dividers(&self, width: u32, height: u32) -> Vec<SplitDivider> {
        let mut out = Vec::new();
        walk_layout(
            self.root(),
            Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
            &mut |_, _| {},
            &mut |divider| out.push(divider),
        );
        out
    }

    /// Sesión enfocada de esta tab; existe como hoja del árbol.
    pub fn focused_session(&self) -> SessionId {
        self.focused
    }

    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    pub fn session(&self, id: SessionId) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Hojas en orden de preorden (orden del ciclo de foco).
    pub fn leaves(&self) -> Vec<SessionId> {
        let mut out = Vec::new();
        collect_leaves(&self.root, &mut out);
        out
    }

    /// Constructor interno para la restauración validada (`persist`).
    pub(crate) fn new(
        id: TabId,
        title: Option<String>,
        sessions: Vec<Session>,
        root: Node,
        focused: SessionId,
    ) -> Self {
        Self {
            id,
            title,
            sessions,
            root,
            focused,
        }
    }
}

/// Rectángulo entero de framebuffer (x, y, ancho, alto).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Corte de un split y rectángulo de su nodo, en coordenadas de celdas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitDivider {
    pub split_id: SplitId,
    pub direction: Direction,
    pub parent: Rect,
    pub pos: u32,
}

fn valid_title(title: &str) -> bool {
    !title.trim().is_empty() && title.chars().count() <= 64 && !title.chars().any(char::is_control)
}

/// Errores del modelo: límites y referencias inexistentes, nunca clamps
/// silenciosos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    MaxTabs,
    MaxLeaves,
    MaxDepth,
    MaxSessions,
    IdExhausted,
    InvalidRatio,
    InvalidIndex,
    InvalidTitle,
    UnknownTab(TabId),
    UnknownSession,
    UnknownSplit,
    NoActiveTab,
}

/// Workspace: lista ordenada de tabs, tab activa y contador único de IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: u64,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            next_id: 1,
        }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        let id = self.active?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn active_tab_id(&self) -> Option<TabId> {
        self.active
    }

    /// Tab nueva con una hoja y sesión con `cwd` explícito; queda activa.
    pub fn create_tab(&mut self, cwd: PathBuf) -> Result<TabId, WorkspaceError> {
        if self.tabs.len() >= MAX_TABS {
            return Err(WorkspaceError::MaxTabs);
        }
        if self.session_count() >= MAX_SESSIONS {
            return Err(WorkspaceError::MaxSessions);
        }
        let (tab_id, session_id) = self.take_id_pair()?;
        let (tab_id, session_id) = (TabId(tab_id), SessionId(session_id));
        self.tabs.push(Tab {
            id: tab_id,
            title: None,
            sessions: vec![Session {
                id: session_id,
                cwd,
            }],
            root: Node::Leaf {
                session: session_id,
            },
            focused: session_id,
        });
        self.active = Some(tab_id);
        Ok(tab_id)
    }

    pub fn rename_tab(&mut self, id: TabId, title: Option<String>) -> Result<(), WorkspaceError> {
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(WorkspaceError::UnknownTab(id))?;
        let title = title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty());
        if title.is_some_and(|title| !valid_title(title)) {
            return Err(WorkspaceError::InvalidTitle);
        }
        tab.title = title.map(str::to_owned);
        Ok(())
    }

    pub fn activate_tab(&mut self, id: TabId) -> Result<(), WorkspaceError> {
        if !self.tabs.iter().any(|t| t.id == id) {
            return Err(WorkspaceError::UnknownTab(id));
        }
        self.active = Some(id);
        Ok(())
    }

    /// Mueve la tab a la posición `index` de la lista final.
    pub fn move_tab(&mut self, id: TabId, index: usize) -> Result<(), WorkspaceError> {
        let from = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or(WorkspaceError::UnknownTab(id))?;
        let tab = self.tabs.remove(from);
        if index > self.tabs.len() {
            self.tabs.insert(from, tab);
            return Err(WorkspaceError::InvalidIndex);
        }
        self.tabs.insert(index, tab);
        Ok(())
    }

    /// Elimina la tab con sus hojas y sesiones; si era la activa, la
    /// activa pasa a la primera restante (o `None`).
    pub fn close_tab(&mut self, id: TabId) -> Result<(), WorkspaceError> {
        let from = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or(WorkspaceError::UnknownTab(id))?;
        self.tabs.remove(from);
        if self.active == Some(id) {
            self.active = self.tabs.first().map(|t| t.id);
        }
        Ok(())
    }

    /// Split de la hoja enfocada: la sesión original se conserva en la
    /// primera rama y la segunda recibe una sesión nueva con el mismo `cwd`.
    /// Devuelve el ID de la sesión nueva.
    pub fn split_focused(&mut self, direction: Direction) -> Result<SessionId, WorkspaceError> {
        self.split_focused_in(direction, None)
    }

    /// Si el runtime conoce el directorio actual, guardarlo como cwd de
    /// arranque de la hoja nueva, sin cambiar la sesión original.
    pub fn split_focused_in(
        &mut self,
        direction: Direction,
        directory: Option<&std::path::Path>,
    ) -> Result<SessionId, WorkspaceError> {
        let (tab_id, focused, cwd) = {
            let tab = self.active_tab().ok_or(WorkspaceError::NoActiveTab)?;
            if tab.leaves().len() >= MAX_LEAVES {
                return Err(WorkspaceError::MaxLeaves);
            }
            let focused = tab.focused_session();
            if leaf_depth(tab.root(), focused).ok_or(WorkspaceError::UnknownSession)? >= MAX_DEPTH {
                return Err(WorkspaceError::MaxDepth);
            }
            if self.session_count() >= MAX_SESSIONS {
                return Err(WorkspaceError::MaxSessions);
            }
            let cwd = tab
                .session(focused)
                .map(|s| directory.unwrap_or(&s.cwd).to_owned())
                .ok_or(WorkspaceError::UnknownSession)?;
            (tab.id(), focused, cwd)
        };
        let (split_id, new_session) = self.take_id_pair()?;
        let (split_id, new_session) = (SplitId(split_id), SessionId(new_session));
        let new_node = Node::Split {
            id: split_id,
            direction,
            ratio: DEFAULT_RATIO,
            first: Box::new(Node::Leaf { session: focused }),
            second: Box::new(Node::Leaf {
                session: new_session,
            }),
        };
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == tab_id)
            .ok_or(WorkspaceError::UnknownTab(tab_id))?;
        let root =
            replace_leaf(tab.root(), focused, &new_node).ok_or(WorkspaceError::UnknownSession)?;
        tab.root = root;
        tab.sessions.push(Session {
            id: new_session,
            cwd,
        });
        Ok(new_session)
    }

    /// Cierra la hoja de la sesión: la rama split se colapsa al hijo
    /// supervivente y la sesión desaparece. Si la tab se queda sin hojas, la
    /// tab vacía se elimina.
    pub fn close_leaf(&mut self, session: SessionId) -> Result<(), WorkspaceError> {
        let from = self
            .tabs
            .iter()
            .position(|t| t.leaves().contains(&session))
            .ok_or(WorkspaceError::UnknownSession)?;
        let root = match close_leaf_in(&self.tabs[from].root, session) {
            Some(root) => root,
            None => {
                // Cerrar la hoja única: la tab vacía se elimina; si era la
                // activa, la activa pasa a la primera restante (o `None`).
                let removed = self.tabs.remove(from);
                if self.active == Some(removed.id())
                    || self
                        .active
                        .is_some_and(|id| !self.tabs.iter().any(|t| t.id == id))
                {
                    self.active = self.tabs.first().map(|t| t.id);
                }
                return Ok(());
            }
        };
        self.tabs[from].root = root;
        self.tabs[from].sessions.retain(|s| s.id != session);
        // Cerrar la hoja enfocada reasigna el foco a una hoja sobreviviente.
        if !self.tabs[from].leaves().contains(&self.tabs[from].focused) {
            self.tabs[from].focused = self.tabs[from]
                .leaves()
                .first()
                .copied()
                .expect("hojas no vacías tras colapso");
        }
        Ok(())
    }

    /// Enfoca una hoja existente de la tab activa.
    pub fn focus_session(&mut self, session: SessionId) -> Result<(), WorkspaceError> {
        let tab = self
            .active_tab()
            .ok_or(WorkspaceError::NoActiveTab)?
            .clone();
        if !tab.leaves().contains(&session) {
            return Err(WorkspaceError::UnknownSession);
        }
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == tab.id)
            .ok_or(WorkspaceError::UnknownTab(tab.id))?;
        tab.focused = session;
        Ok(())
    }

    /// Ciclo de foco por hojas en preorden de la tab activa.
    pub fn focus_next(&mut self, forward: bool) -> Result<(), WorkspaceError> {
        let tab = self
            .active_tab()
            .ok_or(WorkspaceError::NoActiveTab)?
            .clone();
        let leaves = tab.leaves();
        if leaves.is_empty() {
            return Err(WorkspaceError::UnknownSession);
        }
        let pos = leaves
            .iter()
            .position(|s| *s == tab.focused)
            .ok_or(WorkspaceError::UnknownSession)?;
        let next = if forward {
            (pos + 1) % leaves.len()
        } else {
            (pos + leaves.len() - 1) % leaves.len()
        };
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == tab.id)
            .ok_or(WorkspaceError::UnknownTab(tab.id))?;
        tab.focused = leaves[next];
        Ok(())
    }

    /// Cambia el ratio de un split (1..=MAX_RATIO).
    pub fn set_ratio(&mut self, split: SplitId, ratio: u16) -> Result<(), WorkspaceError> {
        if ratio == 0 || ratio > MAX_RATIO {
            return Err(WorkspaceError::InvalidRatio);
        }
        let tab = self.active_tab().ok_or(WorkspaceError::NoActiveTab)?.id();
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == tab)
            .ok_or(WorkspaceError::UnknownTab(tab))?;
        if !set_ratio_in(&mut tab.root, split, ratio) {
            return Err(WorkspaceError::UnknownSplit);
        }
        Ok(())
    }

    /// Hoja enfocada de la tab activa.
    pub fn focused_session(&self) -> Option<SessionId> {
        self.active_tab().map(|t| t.focused)
    }

    /// Partes internas para la persistencia (`persist`).
    pub(crate) fn parts(&self) -> (&[Tab], Option<TabId>, u64) {
        (&self.tabs, self.active, self.next_id)
    }

    /// Total de sesiones (hojas) del workspace.
    fn session_count(&self) -> usize {
        self.tabs.iter().map(|t| t.sessions.len()).sum()
    }

    /// Reserva ambos IDs de la operación, sin cambios si no caben.
    fn take_id_pair(&mut self) -> Result<(u64, u64), WorkspaceError> {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(2)
            .ok_or(WorkspaceError::IdExhausted)?;
        Ok((id, id + 1))
    }

    /// Construcción interna para la restauración validada (`persist`).
    pub(crate) fn from_parts(tabs: Vec<Tab>, active: Option<TabId>, next_id: u64) -> Self {
        Self {
            tabs,
            active,
            next_id,
        }
    }
}

/// Hojas de un árbol en preorden (API de lectura para `persist` y frontend).
pub fn leaves_of(node: &Node) -> Vec<SessionId> {
    let mut out = Vec::new();
    collect_leaves(node, &mut out);
    out
}

/// Profundidad de un árbol (hoja = 0; API de lectura para `persist`).
pub fn depth_of(node: &Node) -> usize {
    depth(node)
}

/// Hojas en preorden.
fn collect_leaves(node: &Node, out: &mut Vec<SessionId>) {
    match node {
        Node::Leaf { session } => out.push(*session),
        Node::Split { first, second, .. } => {
            collect_leaves(first, out);
            collect_leaves(second, out);
        }
    }
}

/// Profundidad del árbol (hoja = 0).
fn depth(node: &Node) -> usize {
    match node {
        Node::Leaf { .. } => 0,
        Node::Split { first, second, .. } => 1 + depth(first).max(depth(second)),
    }
}

fn leaf_depth(node: &Node, target: SessionId) -> Option<usize> {
    match node {
        Node::Leaf { session } => (*session == target).then_some(0),
        Node::Split { first, second, .. } => leaf_depth(first, target)
            .or_else(|| leaf_depth(second, target))
            .map(|depth| depth + 1),
    }
}

/// Reemplaza la hoja `session` por `new_node`.
fn replace_leaf(node: &Node, session: SessionId, new_node: &Node) -> Option<Node> {
    match node {
        Node::Leaf { session: s } if *s == session => Some(new_node.clone()),
        Node::Leaf { .. } => Some(node.clone()),
        Node::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            let f = replace_leaf(first, session, new_node)?;
            let s = replace_leaf(second, session, new_node)?;
            Some(Node::Split {
                id: *id,
                direction: *direction,
                ratio: *ratio,
                first: Box::new(f),
                second: Box::new(s),
            })
        }
    }
}

/// Cierra la hoja `session`: el split que la contenía colapsa al hijo
/// supervivente; `None` si la tab se queda sin hojas.
fn close_leaf_in(node: &Node, session: SessionId) -> Option<Node> {
    match node {
        Node::Leaf { session: s } if *s == session => None,
        Node::Leaf { .. } => Some(node.clone()),
        Node::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            let f = close_leaf_in(first, session);
            let s = close_leaf_in(second, session);
            match (f, s) {
                (None, Some(survivor)) => Some(survivor),
                (Some(first), None) => Some(first),
                (Some(first), Some(second)) => Some(Node::Split {
                    id: *id,
                    direction: *direction,
                    ratio: *ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (None, None) => None,
            }
        }
    }
}

/// Cambia el ratio del split `id` en el árbol.
fn set_ratio_in(node: &mut Node, split: SplitId, ratio: u16) -> bool {
    match node {
        Node::Leaf { .. } => false,
        Node::Split {
            id,
            ratio: r,
            first,
            second,
            ..
        } => {
            if *id == split {
                *r = ratio;
                return true;
            }
            set_ratio_in(first, split, ratio) || set_ratio_in(second, split, ratio)
        }
    }
}

/// Rectángulos puros de cada hoja: el frontend deriva el layout sin
/// duplicar estado. `first` recibe `ratio/1000` de la dimensión dividida.
fn walk_layout(
    node: &Node,
    rect: Rect,
    leaf: &mut impl FnMut(SessionId, Rect),
    divider: &mut impl FnMut(SplitDivider),
) {
    match node {
        Node::Leaf { session } => leaf(*session, rect),
        Node::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            // Aritmética en u64: el producto del tamaño por el ratio no desborda.
            let first_size = |size| (u64::from(size) * u64::from(*ratio) / 1000) as u32;
            let (pos, first_rect, second_rect) = match direction {
                Direction::Horizontal => {
                    let w = first_size(rect.w);
                    let x = rect.x + w;
                    (
                        x,
                        Rect { w, ..rect },
                        Rect {
                            x,
                            w: rect.w - w,
                            ..rect
                        },
                    )
                }
                Direction::Vertical => {
                    let h = first_size(rect.h);
                    let y = rect.y + h;
                    (
                        y,
                        Rect { h, ..rect },
                        Rect {
                            y,
                            h: rect.h - h,
                            ..rect
                        },
                    )
                }
            };
            divider(SplitDivider {
                split_id: *id,
                direction: *direction,
                parent: rect,
                pos,
            });
            walk_layout(first, first_rect, leaf, divider);
            walk_layout(second, second_rect, leaf, divider);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cwd() -> PathBuf {
        PathBuf::from("/tmp/flux-p2-test")
    }

    #[test]
    fn renombra_y_limpia_titulo_de_tab() {
        let mut ws = Workspace::new();
        let id = ws.create_tab(cwd()).unwrap();
        assert_eq!(ws.tabs()[0].title(), None);
        let title = "á".repeat(64);
        ws.rename_tab(id, Some(format!(" {title} "))).unwrap();
        for invalid in ["á".repeat(65), "uno\u{7}dos".to_owned()] {
            assert_eq!(
                ws.rename_tab(id, Some(invalid)),
                Err(WorkspaceError::InvalidTitle)
            );
            assert_eq!(ws.tabs()[0].title(), Some(title.as_str()));
        }
        ws.rename_tab(id, Some("   ".into())).unwrap();
        assert_eq!(ws.tabs()[0].title(), None);
        ws.rename_tab(id, Some("Tab".into())).unwrap();
        ws.rename_tab(id, None).unwrap();
        assert_eq!(ws.tabs()[0].title(), None);
        let missing = TabId(9999);
        assert_eq!(
            ws.rename_tab(missing, None),
            Err(WorkspaceError::UnknownTab(missing))
        );
    }

    #[test]
    fn divisores_coinciden_con_layout_incluso_en_ramas_anidadas() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        assert!(ws.tabs()[0].dividers(101, 41).is_empty());
        let right = ws.split_focused(Direction::Horizontal).unwrap();
        let horizontal = ws.tabs()[0].dividers(101, 41)[0];
        assert_eq!(horizontal.direction, Direction::Horizontal);
        assert_eq!(
            horizontal.parent,
            Rect {
                x: 0,
                y: 0,
                w: 101,
                h: 41
            }
        );
        assert_eq!(horizontal.pos, 50);
        ws.set_ratio(horizontal.split_id, 333).unwrap();
        ws.focus_session(right).unwrap();
        let bottom = ws.split_focused(Direction::Vertical).unwrap();
        let tab = &ws.tabs()[0];
        let dividers = tab.dividers(101, 41);
        assert_eq!(dividers.len(), 2);
        assert_eq!(
            dividers[0],
            SplitDivider {
                pos: 33,
                ..horizontal
            }
        );
        let nested = dividers[1];
        assert_ne!(nested.split_id, horizontal.split_id);
        assert_eq!(nested.direction, Direction::Vertical);
        assert_eq!(
            nested.parent,
            Rect {
                x: 33,
                y: 0,
                w: 68,
                h: 41
            }
        );
        assert_eq!(nested.pos, 20);
        let leaves = tab.layout(101, 41);
        assert_eq!(
            leaves[1],
            (
                right,
                Rect {
                    x: dividers[0].pos,
                    y: 0,
                    w: 68,
                    h: 20
                }
            )
        );
        assert_eq!(
            leaves[2],
            (
                bottom,
                Rect {
                    x: 33,
                    y: nested.pos,
                    w: 68,
                    h: 21
                }
            )
        );
    }

    /// Invariantes básicas: crear/activar/mover tab y foco por hojas.
    #[test]
    fn invariantes_tabs_y_foco() {
        let mut ws = Workspace::new();
        let t1 = ws.create_tab(cwd()).unwrap();
        let t2 = ws.create_tab(cwd()).unwrap();
        assert_eq!(ws.tabs().len(), 2);
        assert_eq!(ws.active_tab_id(), Some(t2));
        ws.activate_tab(t1).unwrap();
        assert_eq!(ws.active_tab_id(), Some(t1));
        assert_eq!(
            ws.activate_tab(TabId(9999)),
            Err(WorkspaceError::UnknownTab(TabId(9999)))
        );
        ws.move_tab(t1, 1).unwrap();
        assert_eq!(ws.tabs()[0].id(), t2);
        assert_eq!(ws.tabs()[1].id(), t1);
        assert_eq!(ws.move_tab(t1, 5), Err(WorkspaceError::InvalidIndex));
        // Límite de tabs.
        let mut full = Workspace::new();
        for _ in 0..MAX_TABS {
            full.create_tab(cwd()).unwrap();
        }
        assert_eq!(full.create_tab(cwd()), Err(WorkspaceError::MaxTabs));
    }

    /// Split conserva la sesión original y los IDs existentes; cerrar hoja
    /// colapsa la rama y elimina la tab vacía.
    #[test]
    fn split_conserva_sesion_y_colapso() {
        let mut ws = Workspace::new();
        let tab = ws.create_tab(cwd()).unwrap();
        let original = ws.focused_session().unwrap();
        let new = ws.split_focused(Direction::Horizontal).unwrap();
        assert_ne!(original, new);
        let tab_id = tab;
        let tab = ws.tabs().iter().find(|t| t.id == tab_id).unwrap();
        assert_eq!(tab.leaves(), vec![original, new]);
        // Cambios de topología sin reemplazar IDs.
        ws.close_leaf(new).unwrap();
        let tab = ws.tabs().iter().find(|t| t.id == tab_id).unwrap();
        assert_eq!(tab.leaves(), vec![original]);
        assert_eq!(tab.focused_session(), original);
        // Cerrar la última hoja elimina la tab vacía.
        ws.close_leaf(original).unwrap();
        assert!(ws.tabs().is_empty());
        assert_eq!(ws.active_tab_id(), None);
    }

    /// Ciclo de foco por hojas y foco inexistente.
    #[test]
    fn ciclo_de_foco() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        let a = ws.focused_session().unwrap();
        let b = ws.split_focused(Direction::Vertical).unwrap();
        ws.focus_next(true).unwrap();
        assert_eq!(ws.focused_session(), Some(b));
        ws.focus_next(true).unwrap();
        assert_eq!(ws.focused_session(), Some(a), "el ciclo vuelve al inicio");
        ws.focus_next(false).unwrap();
        assert_eq!(ws.focused_session(), Some(b), "ciclo inverso");
        assert_eq!(
            ws.focus_session(SessionId(4242)),
            Err(WorkspaceError::UnknownSession)
        );
    }

    /// Ratio validado: 0 y >MAX_RATIO rechazan; 1 y MAX_RATIO aceptan.
    #[test]
    fn ratio_validado() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        ws.split_focused(Direction::Horizontal).unwrap();
        let split_id = match ws.tabs()[0].root() {
            Node::Split { id, .. } => *id,
            _ => panic!("esperaba split"),
        };
        assert_eq!(ws.set_ratio(split_id, 0), Err(WorkspaceError::InvalidRatio));
        assert_eq!(
            ws.set_ratio(split_id, MAX_RATIO + 1),
            Err(WorkspaceError::InvalidRatio)
        );
        assert_eq!(ws.set_ratio(split_id, 1), Ok(()));
        assert_eq!(ws.set_ratio(split_id, MAX_RATIO), Ok(()));
        assert_eq!(
            ws.set_ratio(SplitId(4242), 500),
            Err(WorkspaceError::UnknownSplit)
        );
    }

    /// Colapso simétrico: cerrar cualquier hijo deja al superviviente como
    /// raíz; cerrar la hoja enfocada reasigna foco; cerrar la hoja única
    /// elimina la tab.
    #[test]
    fn colapso_simetrico_y_foco_al_cerrar() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        let a = ws.focused_session().unwrap();
        let b = ws.split_focused(Direction::Horizontal).unwrap();
        ws.close_leaf(b).unwrap();
        assert_eq!(ws.tabs()[0].root(), &Node::Leaf { session: a });
        assert_eq!(ws.tabs()[0].focused_session(), a);

        let mut ws2 = Workspace::new();
        ws2.create_tab(cwd()).unwrap();
        let c = ws2.focused_session().unwrap();
        let d = ws2.split_focused(Direction::Horizontal).unwrap();
        ws2.focus_session(d).unwrap();
        // Cerrar la hoja enfocada colapsa y reasigna el foco.
        ws2.close_leaf(d).unwrap();
        assert_eq!(ws2.tabs()[0].root(), &Node::Leaf { session: c });
        assert_eq!(ws2.tabs()[0].focused_session(), c);
        // Cerrar la hoja única elimina la tab y deja `active` en `None`.
        ws2.close_leaf(c).unwrap();
        assert!(ws2.tabs().is_empty());
        assert_eq!(ws2.active_tab_id(), None);
    }

    /// Cap global de sesiones: crear tab y dividir más allá de
    /// [`MAX_SESSIONS`] rechazan.
    #[test]
    fn cap_global_sesiones() {
        let mut ws = Workspace::new();
        for _ in 0..4 {
            ws.create_tab(cwd()).unwrap();
        }
        for t in 0..4 {
            ws.activate_tab(ws.tabs()[t].id()).unwrap();
            for _ in 0..7 {
                ws.split_focused(Direction::Horizontal).unwrap();
            }
        }
        // 4 tabs × 8 sesiones = 32 = MAX_SESSIONS.
        assert_eq!(ws.create_tab(cwd()), Err(WorkspaceError::MaxSessions));
        assert_eq!(
            ws.split_focused(Direction::Horizontal),
            Err(WorkspaceError::MaxSessions)
        );
    }

    /// Asignación de IDs con `checked_add`: sin panic ni wrap.
    #[test]
    fn id_exhausted_sin_panic() {
        let mut ws = Workspace::new();
        ws.next_id = u64::MAX;
        assert_eq!(ws.create_tab(cwd()), Err(WorkspaceError::IdExhausted));
        assert_eq!(ws.next_id, u64::MAX);

        let mut ws2 = Workspace::new();
        ws2.create_tab(cwd()).unwrap();
        ws2.next_id = u64::MAX - 1;
        let before = ws2.clone();
        assert_eq!(
            ws2.split_focused(Direction::Horizontal),
            Err(WorkspaceError::IdExhausted)
        );
        assert_eq!(ws2, before);
    }

    /// El layout usa aritmética u64: productos enormes sin desbordar.
    #[test]
    fn layout_aritmetica_sin_desbordar() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        ws.split_focused(Direction::Horizontal).unwrap();
        let split = match ws.tabs()[0].root() {
            Node::Split { id, .. } => *id,
            _ => panic!("esperaba split"),
        };
        ws.set_ratio(split, MAX_RATIO).unwrap();
        let rects = ws.tabs()[0].layout(u32::MAX, u32::MAX);
        assert_eq!(rects.len(), 2);
        let total_w: u64 = rects.iter().map(|(_, r)| r.w as u64).sum();
        assert_eq!(total_w, u32::MAX as u64);
        // El split horizontal no divide la altura: cada hoja la conserva.
        let total_h: u64 = rects.iter().map(|(_, r)| r.h as u64).sum();
        assert_eq!(total_h, 2 * (u32::MAX as u64));
    }

    /// Límites de profundidad: exceder es error, no clamp. `MAX_LEAVES` se
    /// valida al cargar y en `split_focused` (defensivo); con el ciclo de
    /// foco actual la profundidad crece antes, así que ese es el límite que
    /// dispara primero.
    #[test]
    fn limites_profundidad() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        let shallow = ws.split_focused(Direction::Horizontal).unwrap();
        for _ in 1..MAX_DEPTH {
            assert!(ws.split_focused(Direction::Horizontal).is_ok());
        }
        assert_eq!(
            ws.split_focused(Direction::Horizontal),
            Err(WorkspaceError::MaxDepth)
        );
        ws.focus_session(shallow).unwrap();
        assert!(ws.split_focused(Direction::Vertical).is_ok());
        assert_eq!(depth(ws.active_tab().unwrap().root()), MAX_DEPTH);
    }

    /// `layout` deriva rectángulos puros: mitad y mitad, cuarto y tres
    /// cuartos, y apilado vertical.
    #[test]
    fn layout_rectangulos_puros() {
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        let a = ws.focused_session().unwrap();
        let b = ws.split_focused(Direction::Horizontal).unwrap();
        let rects = ws.tabs()[0].layout(100, 40);
        assert_eq!(rects.len(), 2);
        assert_eq!(
            rects[0],
            (
                a,
                Rect {
                    x: 0,
                    y: 0,
                    w: 50,
                    h: 40
                }
            )
        );
        assert_eq!(
            rects[1],
            (
                b,
                Rect {
                    x: 50,
                    y: 0,
                    w: 50,
                    h: 40
                }
            )
        );
        // Ratio 250: cuarto y resto.
        let split = match ws.tabs()[0].root() {
            Node::Split { id, .. } => *id,
            _ => panic!("esperaba split"),
        };
        ws.set_ratio(split, 250).unwrap();
        let rects = ws.tabs()[0].layout(100, 40);
        assert_eq!(rects[0].1.w, 25);
        assert_eq!(rects[1].1.x, 25);
        // Vertical: apilado por alto.
        let mut ws2 = Workspace::new();
        ws2.create_tab(cwd()).unwrap();
        let c = ws2.focused_session().unwrap();
        let d = ws2.split_focused(Direction::Vertical).unwrap();
        let rects = ws2.tabs()[0].layout(30, 100);
        assert_eq!(
            rects[0],
            (
                c,
                Rect {
                    x: 0,
                    y: 0,
                    w: 30,
                    h: 50
                }
            )
        );
        assert_eq!(
            rects[1],
            (
                d,
                Rect {
                    x: 0,
                    y: 50,
                    w: 30,
                    h: 50
                }
            )
        );
    }

    /// Operaciones sin tab activa: error explícito, no pánico.
    #[test]
    fn sin_tab_activa() {
        let mut ws = Workspace::new();
        assert_eq!(
            ws.split_focused(Direction::Horizontal),
            Err(WorkspaceError::NoActiveTab)
        );
        assert_eq!(ws.focus_next(true), Err(WorkspaceError::NoActiveTab));
        assert_eq!(ws.focused_session(), None);
    }
}
