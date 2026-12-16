//! Renderer VT por celdas del candidato ligero: consume
//! [`flux_terminal::VisibleSnapshot`] y pinta cada celda en su posición
//! fija de fila/columna.
//!
//! Separación: la resolución de paleta, el texto de celda, la geometría
//! (bordes enteros por `floor`, columnas, cursor, DPI) son funciones puras
//! y probables; el raster usa softbuffer (píxeles `0x00RRGGBB`) y
//! cosmic-text para glifos.
//!
//! Módulos: [`colors`] (paleta y colores de celda), [`metrics`] (métricas,
//! geometría de rejilla y cursor), [`pixels`] (relleno/mezcla), [`glyph`]
//! (texto, atributos y caché de shaping), [`grid`] (pases de fila y
//! cursor) y [`border`] (bordes de panel).
//!
//! Reglas:
//! - No se envuelven ni realinean las líneas entregadas por la VT: cada
//!   celda se dibuja en su posición absoluta. Bordes con `floor` en ambos
//!   extremos (`x0 = floor(col*w)`, `x1 = floor((col+span)*w)`, análogo en
//!   y) para evitar huecos con anchos fraccionarios.
//! - Las espaciadoras de caracteres anchos (`WIDE_CHAR_SPACER`) no se
//!   dibujan y no desplazan las columnas posteriores.
//! - Los combinantes (zero-width) se dibujan en la celda base (van unidos
//!   al texto de esa celda).
//! - Fondo, decoración y cursor de celda ancha: 2 celdas de ancho,
//!   recortados en el borde derecho de la superficie.
//! - `hidden` nunca pinta glifo, ni siquiera bajo cursor de bloque.
//! - Decoración (subrayado/tachado) válida también sobre espacios; nunca si
//!   `hidden`; con el ancho de la base ancha.
//! - Avance/altura monoespaciados medidos con cosmic-text
//!   ([`measure_metrics`]), sin hardcode; la geometría se recalcula con
//!   `ScaleFactorChanged` (DPI).
//!
//! Convenciones ANSI NO implementadas (pendientes, no simuladas):
//! - `dim` se aproxima con alfa 50 % sobre el fg (no hay paleta dim).
//! - `bold` = peso de fuente 700 (si la fuente no tiene peso, el fallback
//!   de cosmic-text decide).
//! - Variantes de subrayado (curly/dotted/dashed) se aproximan a una barra;
//!   `double_underline` dibuja dos barras. Sin overline ni parpadeo.
//! - Color de cursor: fg por defecto (sin paleta OSC 4).
//! - Sin hipervínculos, sin clipboard del sistema (la selección de celdas
//!   sí existe: resaltado y extracción de texto pura en `selection`), sin
//!   personalización de la paleta de 256 (se usa la paleta xterm por
//!   defecto).
//! - Glifos de celda ancha se recortan a su rectángulo de 2 celdas; glifos
//!   normales solo se limitan al framebuffer (los derrames de itálica o
//!   combinantes no se recortan a la celda: límite explícito).

mod border;
mod colors;
mod glyph;
mod grid;
mod metrics;
mod pixels;
#[cfg(test)]
mod tests;

#[cfg(test)]
use crate::theme::{
    ACCENT as FOCUS_COLOR, ANSI16, BG as DEFAULT_BG, SEL_BG, SEL_FG, TEXT as DEFAULT_FG,
};
#[cfg(test)]
use crate::{config::CursorStyleConfig, theme::Theme};

#[cfg(test)]
pub use border::draw_focus_border;
pub use border::draw_pane_border;
#[cfg(test)]
use colors::packed;
pub use colors::{DIM_ALPHA, ansi_indexed_color_with, resolve_color_with};
#[cfg(test)]
pub use colors::{ansi_indexed_color, cell_colors, resolve_color};
pub use glyph::{cell_has_text, cell_text};
#[cfg(test)]
pub use grid::render_snapshot;
#[cfg(test)]
use grid::row_highlight_cols;
pub use grid::{cell_bg_span, render_snapshot_in_rect};
#[cfg(test)]
pub use metrics::physical_size;
pub use metrics::{
    BAR_THICKNESS, CellMetrics, CursorDraw, FONT_SIZE_LOGICAL, LINE_HEIGHT_RATIO, cell_edges,
    cursor_draw, grid_geometry, measure_metrics, measure_metrics_with,
};
pub use pixels::{blend_pixel, clear_surface, dim_rect, fill_rect};
