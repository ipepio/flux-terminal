//! Flux U3: cajón derecho de archivos (drawer) con árbol jerárquico
//! expandible y preview completo, modelo puro + un worker de I/O acotado.
//!
//! El cajón navega el `cwd` explícito del panel a través de la única interfaz
//! de lectura de [`flux_files::Root`] (raíz fijada, aperturas relativas con
//! `openat2`, preview de regulares del mismo objeto fijado). La UI nunca
//! inspecciona el filesystem directamente: el worker es quien abre, escanea y
//! previewa, y cada resultado lleva `generation` + id de pedido, de modo que
//! los tardíos (cambio de panel/raíz) se ignoran.
//!
//! El listado es un árbol perezoso: una caché acotada de directorios
//! (`BTreeMap<PathBuf, Vec<Entry>>`, ≤ [`MAX_CACHED_DIRS`] y profundidad ≤
//! [`MAX_TREE_DEPTH`]) más el conjunto de directorios expandidos. La lista
//! visible (`rows`) se deriva en orden DFS determinista; expandir un
//! directorio sin caché encola un `Cmd::Scan` lazy sin bloquear la UI. Los
//! symlinks nunca se expanden ni se previewan.
//!
//! El render es texto literal con cosmic-text e iconos vectoriales bajo clip
//! sobre el canvas compartido: el preview jamás se envía al parser de VT y el
//! render se acota al viewport (no se itera el límite de 64 KiB por frame).
//!
//! Módulos: [`model`] (modelo y árbol), [`geometry`] (layout y hit),
//! [`worker`] (E/S confinada y worker), [`view`] (pintado y preview).

mod geometry;
mod model;
mod view;
mod worker;

#[cfg(test)]
mod tests;

/// Ancho físico del cajón (pixel); se recorta a la mitad si la ventana es
/// estrecha (macrotabs).
pub const DRAWER_WIDTH_PX: u32 = 384;
pub const RESIZE_HANDLE_HALF_PX: i32 = 4;

pub use geometry::{
    DrawerHit, DrawerLayout, PreviewLayout, drawer_rect_in_width, hit_at, resize_handle_contains,
};
#[cfg(test)]
pub use geometry::{drawer_rect, drawer_rect_in};
pub use model::{Drawer, Focus, MAX_FILE_ITEMS, PreviewState, Row, raw_to_terminal};
pub(crate) use view::file_icon;
pub use view::render;
pub use worker::{Cmd, CmdSink, Outcome, spawn_worker};
