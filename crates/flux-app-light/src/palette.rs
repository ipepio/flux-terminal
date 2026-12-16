use std::path::{Path, PathBuf};

#[cfg(test)]
use crate::theme;
use crate::{
    config::Keybindings,
    drawer::{MAX_FILE_ITEMS, file_icon},
    icons::{self, IconKind},
    painter::{Painter, pack},
    panes::PixelRect,
    renderer,
};

pub const MAX_QUERY_CHARS: usize = 64;
pub const MAX_VISIBLE_ROWS: usize = 10;
/// Borde, radios y márgenes compartidos por pintado, `row_at` y `overlay_rect`.
const BORDER: i32 = 1;
/// Alpha sutil de negro para el backdrop del modal (~45%).
const BACKDROP_ALPHA: u8 = 115;
/// Radio de las esquinas de la tarjeta modal redondeada.
const CARD_RADIUS: i32 = 14;
/// Fila de búsqueda alta, con padding horizontal amplio y texto centrado.
const SEARCH_PAD_X: i32 = 12;
const SEARCH_EXTRA_H: i32 = 24;
const SEARCH_ICON_GAP: i32 = 8;
/// Lista con padding propio, filas altas y selección redondeada con inset.
const LIST_PAD_X: i32 = 6;
const LIST_PAD_Y: i32 = 6;
const ROW_PAD_X: i32 = 6;
const LIST_ROW_EXTRA_H: i32 = 14;
const LIST_ROW_MIN_H: i32 = 30;
const ROW_TEXT_GAP: i32 = 8;
const SELECT_RADIUS: i32 = 7;
const SELECT_INSET_X: i32 = 2;
const SELECT_INSET_Y: i32 = 2;

/// Medidas verticales derivadas de la altura de celda, únicas para pintado,
/// `row_at`, `overlay_rect` y pruebas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PaletteMetrics {
    search_h: i32,
    row_h: i32,
    icon_size: i32,
}

impl PaletteMetrics {
    fn new(cell_height: i32) -> Self {
        let cell = cell_height.max(1);
        Self {
            search_h: cell.saturating_add(SEARCH_EXTRA_H),
            row_h: cell.saturating_add(LIST_ROW_EXTRA_H).max(LIST_ROW_MIN_H),
            icon_size: cell.saturating_sub(4).clamp(6, cell.max(6)),
        }
    }

    fn card_height(&self) -> i32 {
        let surround = (2 * BORDER)
            .saturating_add(1)
            .saturating_add(2 * LIST_PAD_Y);
        surround
            .saturating_add(self.search_h)
            .saturating_add(self.row_h.saturating_mul(MAX_VISIBLE_ROWS as i32))
    }
}

/// Geometría resuelta de la tarjeta: una sola cuenta para render, hit-test y
/// límites de filas.
struct PaletteGeometry {
    inner: PixelRect,
    search: PixelRect,
    search_icon: PixelRect,
    search_text_x: i32,
    search_right: i32,
    separator: Option<PixelRect>,
    rows_top: i32,
    rows: usize,
    list_x0: i32,
    list_x1: i32,
    content_x: i32,
    content_right: i32,
    metrics: PaletteMetrics,
}

impl PaletteGeometry {
    fn new(rect: PixelRect, cell_height: i32) -> Option<Self> {
        if rect.x1 - rect.x0 < 3 || rect.y1 - rect.y0 < 3 {
            return None;
        }
        let metrics = PaletteMetrics::new(cell_height);
        let inner = PixelRect {
            x0: rect.x0 + BORDER,
            y0: rect.y0 + BORDER,
            x1: rect.x1 - BORDER,
            y1: rect.y1 - BORDER,
        };
        let search_y1 = inner.y0.saturating_add(metrics.search_h).min(inner.y1);
        let search = PixelRect {
            x0: inner.x0,
            y0: inner.y0,
            x1: inner.x1,
            y1: search_y1,
        };
        let (separator, list_start) = if search_y1 < inner.y1 {
            let y = search_y1;
            (
                Some(PixelRect {
                    x0: inner.x0,
                    y0: y,
                    x1: inner.x1,
                    y1: y.saturating_add(1),
                }),
                y.saturating_add(1),
            )
        } else {
            (None, inner.y1)
        };
        let rows_top = list_start.saturating_add(LIST_PAD_Y);
        let rows_bottom = inner.y1.saturating_sub(LIST_PAD_Y).max(inner.y0);
        let available = rows_bottom.saturating_sub(rows_top).max(0);
        let capacity = (available / metrics.row_h.max(1)).max(0) as usize;
        let rows = MAX_VISIBLE_ROWS.min(capacity);
        let list_x0 = inner.x0.saturating_add(LIST_PAD_X).min(inner.x1);
        let list_x1 = inner.x1.saturating_sub(LIST_PAD_X).max(list_x0);
        let content_x = list_x0.saturating_add(ROW_PAD_X).min(list_x1);
        let content_right = list_x1.saturating_sub(ROW_PAD_X).max(content_x);
        let search_icon_x0 = inner.x0.saturating_add(SEARCH_PAD_X).min(inner.x1);
        let search_icon_x1 = search_icon_x0
            .saturating_add(metrics.icon_size)
            .min(inner.x1);
        let search_icon = PixelRect {
            x0: search_icon_x0,
            x1: search_icon_x1,
            ..search
        };
        let search_text_x = search_icon_x1.saturating_add(SEARCH_ICON_GAP).min(inner.x1);
        let search_right = inner.x1.saturating_sub(SEARCH_PAD_X).max(search_text_x);
        Some(Self {
            inner,
            search,
            search_icon,
            search_text_x,
            search_right,
            separator,
            rows_top,
            rows,
            list_x0,
            list_x1,
            content_x,
            content_right,
            metrics,
        })
    }

    fn row_band(&self, offset: usize) -> PixelRect {
        let offset = i32::try_from(offset).unwrap_or(i32::MAX);
        let y0 = self
            .rows_top
            .saturating_add(offset.saturating_mul(self.metrics.row_h));
        PixelRect {
            x0: self.list_x0,
            y0,
            x1: self.list_x1,
            y1: y0.saturating_add(self.metrics.row_h),
        }
    }

    fn selected_rect(&self, band: PixelRect) -> PixelRect {
        PixelRect {
            x0: band.x0.saturating_add(SELECT_INSET_X),
            x1: band.x1.saturating_sub(SELECT_INSET_X),
            y0: band.y0.saturating_add(SELECT_INSET_Y),
            y1: band.y1.saturating_sub(SELECT_INSET_Y),
        }
    }

    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.rows == 0 || x < self.list_x0 || x >= self.list_x1 || y < self.rows_top {
            return None;
        }
        let offset = ((y - self.rows_top) / self.metrics.row_h.max(1)) as usize;
        (offset < self.rows).then_some(offset)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewTab,
    SplitRight,
    SplitDown,
    ToggleZoom,
    RenameTab,
    ClosePane,
    CloseTab,
    ToggleDrawer,
    RefreshDrawer,
    SearchScrollback,
    ToggleBlocks,
    #[cfg(feature = "agent-ui")]
    OpenComposer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    Command(Command),
    /// Archivo del workspace por ruta relativa confinada (nunca un índice de
    /// fila frágil): abrir siempre es seguro aunque el árbol cambie.
    OpenFile(PathBuf),
    CycleTheme,
    OpenSettings,
    ReloadConfig,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub label: String,
    pub shortcut: String,
    pub action: PaletteAction,
}

pub fn default_items(files: &[PathBuf], keys: &Keybindings) -> Vec<PaletteItem> {
    use self::Command::*;
    let mut items = [
        ("New tab", keys.new_tab, NewTab),
        ("Split right", keys.split_right, SplitRight),
        ("Split down", keys.split_down, SplitDown),
        ("Toggle zoom", keys.zoom_pane, ToggleZoom),
        ("Rename tab", keys.rename_tab, RenameTab),
        ("Close pane", keys.close_pane, ClosePane),
        ("Close tab", keys.close_tab, CloseTab),
        ("Toggle file drawer", keys.toggle_drawer, ToggleDrawer),
        ("Refresh files", keys.refresh_drawer, RefreshDrawer),
        ("Search scrollback", keys.search, SearchScrollback),
        ("Show command blocks", keys.blocks, ToggleBlocks),
        #[cfg(feature = "agent-ui")]
        ("Ask agent", keys.agent, OpenComposer),
    ]
    .into_iter()
    .map(|(label, shortcut, command)| PaletteItem {
        label: label.into(),
        shortcut: shortcut.to_string(),
        action: PaletteAction::Command(command),
    })
    .collect::<Vec<_>>();
    use PaletteAction::*;
    items.extend(
        [
            ("Cycle theme preset", String::new(), CycleTheme),
            ("Open settings", "Ctrl+,".into(), OpenSettings),
            (
                "Reload configuration",
                keys.reload_config.to_string(),
                ReloadConfig,
            ),
            ("Increase font size", "Ctrl+=".into(), ZoomIn),
            ("Decrease font size", "Ctrl+-".into(), ZoomOut),
            ("Reset font size", "Ctrl+0".into(), ZoomReset),
        ]
        .map(|(label, shortcut, action)| PaletteItem {
            label: label.into(),
            shortcut,
            action,
        }),
    );
    items.extend(files.iter().take(MAX_FILE_ITEMS).map(|path| PaletteItem {
        label: file_label(path),
        shortcut: String::new(),
        action: OpenFile(path.clone()),
    }));
    items
}

/// Etiqueta saneada de un ítem de archivo: `Open src/main.rs` con los
/// caracteres de control escapados (la ruta nunca es autorización).
fn file_label(rel_path: &Path) -> String {
    let joined = rel_path
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    format!("Open {}", flux_files::escape_controls(&joined))
}

/// Icono por ítem: `Code` para archivos de código, `File` para el resto,
/// `Sparkle` para el agente, `Settings` para comandos de configuración y
/// `Terminal` para el resto de comandos.
fn item_icon(action: &PaletteAction) -> IconKind {
    match action {
        PaletteAction::OpenFile(path) => file_icon(path),
        #[cfg(feature = "agent-ui")]
        PaletteAction::Command(Command::OpenComposer) => IconKind::Sparkle,
        PaletteAction::CycleTheme
        | PaletteAction::OpenSettings
        | PaletteAction::ReloadConfig
        | PaletteAction::ZoomIn
        | PaletteAction::ZoomOut
        | PaletteAction::ZoomReset => IconKind::Settings,
        PaletteAction::Command(_) => IconKind::Terminal,
    }
}

#[derive(Default)]
pub struct PaletteState {
    open: bool,
    items: Vec<PaletteItem>,
    query: String,
    matches: Vec<usize>,
    selected: usize,
}

impl PaletteState {
    pub fn open(&mut self, items: Vec<PaletteItem>) {
        *self = Self {
            open: true,
            items,
            ..Self::default()
        };
        self.refilter();
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Refresca los ítems cuando llegan resultados del worker (archivos que
    /// el árbol aún no conocía) preservando la consulta escrita y la
    /// selección si sigue siendo válida.
    pub fn set_items(&mut self, items: Vec<PaletteItem>) {
        if !self.open {
            return;
        }
        let selected = self.selected.min(self.filtered_count().saturating_sub(1));
        self.items = items;
        self.refilter();
        self.selected = selected;
    }

    pub fn push_str(&mut self, s: &str) -> bool {
        let remaining = MAX_QUERY_CHARS - self.query.chars().count();
        if !self.open
            || s.is_empty()
            || s.chars().take(remaining + 1).count() > remaining
            || s.chars().any(char::is_control)
        {
            return false;
        }
        self.query.push_str(s);
        self.refilter();
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.refilter();
        true
    }

    fn refilter(&mut self) {
        let query = self.query.to_lowercase();
        self.matches.clear();
        self.matches
            .extend(self.items.iter().enumerate().filter_map(|(index, item)| {
                (query.is_empty() || item.label.to_lowercase().contains(&query)).then_some(index)
            }));
        self.selected = 0;
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        if self.selected + 1 < self.filtered_count() {
            self.selected += 1;
        }
    }

    pub fn selected_action(&self) -> Option<PaletteAction> {
        self.matches
            .get(self.selected)
            .map(|&index| self.items[index].action.clone())
    }

    pub fn filtered_count(&self) -> usize {
        self.matches.len()
    }

    fn window_start(&self, rows: usize) -> usize {
        (self.selected + 1).saturating_sub(rows)
    }

    /// Índice en los resultados filtrados de la fila bajo `(x, y)`; `None` en
    /// la cabecera de búsqueda, el separador, fuera del modal o en filas
    /// vacías. Misma geometría que [`render`].
    pub fn row_at(
        &self,
        rect: PixelRect,
        metrics: &renderer::CellMetrics,
        x: i32,
        y: i32,
    ) -> Option<usize> {
        if !self.open {
            return None;
        }
        let geometry = PaletteGeometry::new(rect, metrics.cell_height.max(1.0) as i32)?;
        let offset = geometry.row_at(x, y)?;
        let filtered_index = self.window_start(geometry.rows) + offset;
        (filtered_index < self.filtered_count()).then_some(filtered_index)
    }

    /// Selecciona una fila del espacio filtrado (hover/clic); devuelve si la
    /// selección cambió.
    pub fn select_filtered(&mut self, filtered_index: usize) -> bool {
        if !self.open || filtered_index >= self.filtered_count() || filtered_index == self.selected
        {
            return false;
        }
        self.selected = filtered_index;
        true
    }
}

pub fn overlay_rect(width: u32, height: u32, row_h: i32) -> Option<PixelRect> {
    if width < 200 || height < 120 {
        return None;
    }
    let width = width.min(i32::MAX as u32) as i32;
    let w = 520.min(width.saturating_sub(32));
    let x0 = (width - w) / 2;
    let height = height.min(i32::MAX as u32) as i32;
    let y0 = (i64::from(height) * 15 / 100) as i32;
    let h = PaletteMetrics::new(row_h)
        .card_height()
        .min(height.saturating_sub(y0).saturating_sub(8))
        .max(0);
    Some(PixelRect {
        x0,
        y0,
        x1: x0 + w,
        y1: y0 + h,
    })
}

pub fn render(painter: &mut Painter<'_>, rect: PixelRect, palette: &PaletteState) {
    let theme = painter.theme;
    // Backdrop: negro sutil (~45%) sobre el framebuffer visible.
    renderer::dim_rect(
        painter.pixels,
        painter.width,
        painter.height,
        0,
        0,
        painter.width as i32,
        painter.height as i32,
        BACKDROP_ALPHA,
    );
    let cell_height = painter.metrics.cell_height.max(1.0) as i32;
    let Some(geometry) = PaletteGeometry::new(rect, cell_height) else {
        return;
    };
    paint_card(painter, rect);
    paint_search_row(painter, &geometry, palette);
    if let Some(separator) = geometry.separator {
        painter.fill(separator, theme.line);
    }
    if geometry.rows == 0 {
        return;
    }
    if palette.filtered_count() == 0 {
        let band = geometry.row_band(0);
        let x = geometry
            .content_x
            .saturating_add(geometry.metrics.icon_size)
            .saturating_add(ROW_TEXT_GAP)
            .min(geometry.content_right);
        painter.label(
            PixelRect {
                x0: x,
                x1: geometry.content_right,
                ..band
            },
            x,
            "No matching commands or files",
            theme.muted,
        );
        return;
    }
    paint_rows(painter, &geometry, palette);
}

fn paint_card(painter: &mut Painter<'_>, rect: PixelRect) {
    let theme = painter.theme;
    let clip = Some((0, 0, painter.width as i32, painter.height as i32));
    // Tarjeta modal redondeada: superficie y borde de foco.
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        CARD_RADIUS,
        pack(theme.surface),
        clip,
    );
    icons::stroke_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        CARD_RADIUS,
        1,
        pack(theme.focus_border),
        clip,
    );
}

fn paint_search_row(painter: &mut Painter<'_>, geometry: &PaletteGeometry, palette: &PaletteState) {
    let theme = painter.theme;
    // Fila de búsqueda: icono de búsqueda + consulta activa o placeholder,
    // ambos centrados verticalmente en la fila alta.
    let (prompt, color) = if palette.query().is_empty() {
        ("Search commands and files...".to_string(), theme.muted)
    } else {
        (palette.query().to_string(), theme.bright)
    };
    painter.icon(
        IconKind::Search,
        geometry.search_icon,
        geometry.metrics.icon_size,
        theme.muted,
    );
    painter.label(
        PixelRect {
            x0: geometry.search_text_x,
            x1: geometry.search_right,
            ..geometry.search
        },
        geometry.search_text_x,
        &prompt,
        color,
    );
}

fn paint_rows(painter: &mut Painter<'_>, geometry: &PaletteGeometry, palette: &PaletteState) {
    let rows = geometry.rows;
    let start = palette.window_start(rows);
    for (slot, &index) in palette.matches.iter().skip(start).take(rows).enumerate() {
        let band = geometry.row_band(slot);
        paint_row(
            painter,
            geometry,
            band,
            &palette.items[index],
            start + slot == palette.selected,
        );
    }
}

fn paint_row(
    painter: &mut Painter<'_>,
    geometry: &PaletteGeometry,
    band: PixelRect,
    item: &PaletteItem,
    selected: bool,
) {
    let theme = painter.theme;
    if selected {
        let selected_rect = geometry.selected_rect(band);
        if selected_rect.x1 > selected_rect.x0 && selected_rect.y1 > selected_rect.y0 {
            let clip = Some((
                geometry.inner.x0,
                geometry.inner.y0,
                geometry.inner.x1,
                geometry.inner.y1,
            ));
            icons::fill_rounded_rect(
                painter.pixels,
                painter.width,
                painter.height,
                selected_rect.x0,
                selected_rect.y0,
                selected_rect.x1,
                selected_rect.y1,
                SELECT_RADIUS,
                pack(theme.sel_bg),
                clip,
            );
        }
    }
    let text_x = geometry
        .content_x
        .saturating_add(geometry.metrics.icon_size)
        .saturating_add(ROW_TEXT_GAP)
        .min(geometry.content_right);
    painter.icon(
        item_icon(&item.action),
        PixelRect {
            x0: geometry.content_x,
            x1: geometry
                .content_x
                .saturating_add(geometry.metrics.icon_size)
                .min(geometry.content_right),
            y0: band.y0,
            y1: band.y1,
        },
        geometry.metrics.icon_size,
        if selected { theme.sel_fg } else { theme.muted },
    );
    // Diferencia semántica conservada: mide bytes (no escalares Unicode)
    // como el resto de esta vista; no usa `painter::text_width`.
    let shortcut_width =
        (item.shortcut.len() as f32 * painter.metrics.cell_width.max(1.0)).ceil() as i32;
    let shortcut_x = geometry.content_right.saturating_sub(shortcut_width);
    let show_shortcut = !item.shortcut.is_empty() && shortcut_x > text_x;
    if show_shortcut {
        painter.label(
            PixelRect {
                x0: shortcut_x,
                x1: geometry.content_right,
                ..band
            },
            shortcut_x,
            &item.shortcut,
            if selected { theme.sel_fg } else { theme.muted },
        );
    }
    let label_right = if show_shortcut {
        shortcut_x.saturating_sub(ROW_TEXT_GAP)
    } else {
        geometry.content_right
    };
    if text_x < label_right {
        painter.label(
            PixelRect {
                x0: text_x,
                x1: label_right,
                ..band
            },
            text_x,
            &item.label,
            if selected { theme.sel_fg } else { theme.text },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::{Buffer, Color, FontSystem, Metrics, SwashCache};

    #[allow(clippy::too_many_arguments)]
    fn painter_fixture<'a>(
        palette_theme: &'a crate::theme::Theme,
        pixels: &'a mut [u32],
        width: u32,
        height: u32,
        metrics: &'a renderer::CellMetrics,
        fonts: &'a mut FontSystem,
        cache: &'a mut SwashCache,
        buffer: &'a mut Buffer,
    ) -> Painter<'a> {
        Painter {
            theme: palette_theme,
            pixels,
            width,
            height,
            metrics,
            font_system: fonts,
            swash_cache: cache,
            buffer,
        }
    }

    #[test]
    fn filters_commands_and_unicode_filenames() {
        let files = [PathBuf::from("Árbol-世界.txt")];
        let mut palette = PaletteState::default();
        palette.open(default_items(&files, &Keybindings::default()));
        assert!(palette.push_str("sPLit"));
        assert_eq!(palette.filtered_count(), 2);
        palette.open(default_items(&files, &Keybindings::default()));
        assert!(palette.push_str("árBOL-世界"));
        assert_eq!(palette.filtered_count(), 1);
        assert_eq!(
            palette.selected_action(),
            Some(PaletteAction::OpenFile(PathBuf::from("Árbol-世界.txt")))
        );
        assert!(palette.push_str("!"));
        assert_eq!(palette.filtered_count(), 0);
        assert!(palette.backspace());
        assert_eq!(palette.filtered_count(), 1);
    }

    #[test]
    fn file_items_are_bounded_and_carry_relative_paths() {
        let files: Vec<PathBuf> = (0..(MAX_FILE_ITEMS + 8))
            .map(|index| PathBuf::from(format!("fixture-{index}.rs")))
            .collect();
        let items = default_items(&files, &Keybindings::default());
        let actions: Vec<PathBuf> = items
            .iter()
            .filter_map(|item| match &item.action {
                PaletteAction::OpenFile(path) => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(actions.len(), MAX_FILE_ITEMS);
        assert_eq!(actions[0], PathBuf::from("fixture-0.rs"));
        // La etiqueta muestra la ruta relativa completa, saneada.
        let open = items
            .iter()
            .find(|item| matches!(item.action, PaletteAction::OpenFile(_)))
            .expect("debe existir un ítem de archivo");
        assert_eq!(open.label, "Open fixture-0.rs");
        assert_eq!(file_label(Path::new("src/main.rs")), "Open src/main.rs");
        assert_eq!(
            file_label(Path::new("a\u{7f}b.rs")),
            format!("Open a{}b.rs", flux_files::escape_controls("\u{7f}"))
        );
    }

    #[test]
    fn navigation_clamps_and_query_edits_reset_selection() {
        let mut palette = PaletteState::default();
        palette.open(default_items(&[], &Keybindings::default()));
        palette.push_str("split");
        palette.move_up();
        assert_eq!(
            palette.selected_action(),
            Some(PaletteAction::Command(Command::SplitRight))
        );
        palette.move_down();
        palette.move_down();
        assert_eq!(
            palette.selected_action(),
            Some(PaletteAction::Command(Command::SplitDown))
        );
        palette.backspace();
        assert_eq!(
            palette.selected_action(),
            Some(PaletteAction::Command(Command::SplitRight))
        );
        palette.push_str("!");
        palette.move_down();
        assert_eq!(palette.selected_action(), None);
        palette.close();
        assert!(!palette.is_open());
        assert!(palette.query().is_empty());
    }

    #[test]
    fn query_rejects_controls_and_overflow_atomically() {
        let mut palette = PaletteState::default();
        palette.open(default_items(&[], &Keybindings::default()));
        assert!(!palette.push_str("a\u{7f}"));
        assert!(palette.query().is_empty());
        let full = "é".repeat(MAX_QUERY_CHARS);
        assert!(palette.push_str(&full));
        assert!(!palette.push_str("x"));
        assert_eq!(palette.query(), full);
        assert!(palette.backspace());
        assert!(palette.push_str("世"));
    }

    #[test]
    fn set_items_preserves_query_when_worker_files_arrive() {
        let mut palette = PaletteState::default();
        palette.open(default_items(&[], &Keybindings::default()));
        assert!(palette.push_str("main"));
        assert_eq!(palette.filtered_count(), 0);
        // Llegan archivos del worker mientras la paleta sigue abierta.
        palette.set_items(default_items(
            &[PathBuf::from("src/main.rs"), PathBuf::from("Cargo.toml")],
            &Keybindings::default(),
        ));
        assert_eq!(palette.query(), "main");
        assert_eq!(palette.filtered_count(), 1);
        assert_eq!(
            palette.selected_action(),
            Some(PaletteAction::OpenFile(PathBuf::from("src/main.rs")))
        );
        // Cerrada, la actualización se ignora.
        palette.close();
        palette.set_items(default_items(
            &[PathBuf::from("otro.rs")],
            &Keybindings::default(),
        ));
        assert!(!palette.is_open());
        assert_eq!(palette.filtered_count(), 0);
    }

    #[test]
    fn row_at_maps_rows_and_select_filtered_moves_selection() {
        let (width, height) = (900, 600);
        let rect = overlay_rect(width, height, 16).unwrap();
        let metrics = renderer::CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let files: Vec<PathBuf> = (0..30)
            .map(|index| PathBuf::from(format!("file-{index:02}.rs")))
            .collect();
        let mut palette = PaletteState::default();
        palette.open(default_items(&files, &Keybindings::default()));
        let geometry = PaletteGeometry::new(rect, 16).unwrap();
        assert_eq!(geometry.rows, MAX_VISIBLE_ROWS);
        let x = geometry.list_x0 + 40;
        let rows_top = geometry.rows_top;
        // Fuera del modal: nunca hay fila.
        assert_eq!(palette.row_at(rect, &metrics, rect.x0 - 1, rows_top), None);
        assert_eq!(palette.row_at(rect, &metrics, rect.x1, rows_top), None);
        assert_eq!(palette.row_at(rect, &metrics, x, rect.y0 - 1), None);
        // Borde inferior de la cabecera de búsqueda, separador y padding
        // superior de la lista no son filas.
        let search_bottom = geometry.search.y1;
        assert_eq!(palette.row_at(rect, &metrics, x, search_bottom - 1), None);
        assert_eq!(palette.row_at(rect, &metrics, x, search_bottom), None);
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top - 1), None);
        // Padding horizontal de la lista fuera de la banda pintada.
        assert_eq!(
            palette.row_at(rect, &metrics, geometry.list_x0 - 1, rows_top),
            None
        );
        assert_eq!(
            palette.row_at(rect, &metrics, geometry.list_x1, rows_top),
            None
        );
        // Filas visibles: primera banda [rows_top, rows_top + 30).
        assert_eq!(
            palette.row_at(rect, &metrics, geometry.list_x0, rows_top),
            Some(0)
        );
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top + 29), Some(0));
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top + 30), Some(1));
        assert_eq!(
            palette.row_at(rect, &metrics, x, rows_top + 9 * 30),
            Some(9)
        );
        // Debajo de la última fila visible está el padding inferior.
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top + 10 * 30), None);
        // Scroll: la ventana visible termina en la selección. El query
        // `file-` solo casa con los archivos (ningún comando lo contiene).
        palette.push_str("file-");
        assert_eq!(palette.filtered_count(), 30);
        for _ in 0..25 {
            palette.move_down();
        }
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top), Some(16));
        assert_eq!(
            palette.row_at(rect, &metrics, x, rows_top + 3 * 30),
            Some(19)
        );
        assert_eq!(
            palette.row_at(rect, &metrics, x, rows_top + 9 * 30),
            Some(25)
        );
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top + 10 * 30), None);
        // select_filtered: hover/clic mueve la selección solo si cambia.
        assert!(palette.select_filtered(22));
        assert!(!palette.select_filtered(22));
        assert!(!palette.select_filtered(30));
        // La ventana de scroll sigue a la selección: la primera fila visible
        // pasa a ser la posición filtrada 13.
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top), Some(13));
        // Cerrada, no hay filas.
        palette.close();
        assert_eq!(palette.row_at(rect, &metrics, x, rows_top), None);
        assert!(!palette.select_filtered(0));
    }

    #[test]
    fn geometry_shared_by_overlay_row_at_and_limits() {
        let metrics = PaletteMetrics::new(16);
        assert_eq!(metrics.search_h, 40);
        assert_eq!(metrics.row_h, 30);
        assert_eq!(metrics.card_height(), 355);
        assert_eq!(
            overlay_rect(900, 600, 16),
            Some(PixelRect {
                x0: 190,
                y0: 90,
                x1: 710,
                y1: 445
            })
        );
        // Tope de pantalla: la altura se recorta al espacio disponible bajo
        // el margen superior y el margen inferior de 8 px.
        let capped = overlay_rect(900, 600, 10_000).unwrap();
        assert_eq!(capped.y0, 90);
        assert_eq!(capped.y1, 600 - 8);
        assert!(capped.y1 - capped.y0 <= 600 - capped.y0 - 8);
        // Rect pequeño: la misma geometría da exactamente las filas que caben
        // (1 fila) y row_at no se sale de ella.
        let compact = overlay_rect(200, 120, 16).unwrap();
        assert_eq!(compact.x1 - compact.x0, 168);
        assert_eq!(compact.y1, 112);
        let geometry = PaletteGeometry::new(compact, 16).unwrap();
        assert_eq!(geometry.rows, 1);
        let cell = renderer::CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let mut palette = PaletteState::default();
        palette.open(default_items(&[], &Keybindings::default()));
        let x = geometry.list_x0 + 10;
        assert_eq!(
            palette.row_at(compact, &cell, x, geometry.rows_top),
            Some(0)
        );
        assert_eq!(
            palette.row_at(
                compact,
                &cell,
                x,
                geometry.rows_top + geometry.metrics.row_h
            ),
            None
        );
        // Rect degenerado (<3 px) no tiene geometría ni filas, sin pánico.
        let tiny = PixelRect {
            x0: 0,
            y0: 0,
            x1: 2,
            y1: 2,
        };
        assert!(PaletteGeometry::new(tiny, 16).is_none());
        assert_eq!(palette.row_at(tiny, &cell, 1, 1), None);
    }

    #[test]
    fn renders_backdrop_icons_and_empty_state_with_shared_geometry() {
        let (width, height) = (900, 600);
        let rect = overlay_rect(width, height, 16).unwrap();
        let geometry = PaletteGeometry::new(rect, 16).unwrap();
        let mut pixels = vec![0; (width * height) as usize];
        let mut fonts = FontSystem::new();
        let mut cache = SwashCache::new();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
        let palette_theme = crate::theme::Theme::default();
        let metrics = renderer::CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let mut painter = painter_fixture(
            &palette_theme,
            &mut pixels,
            width,
            height,
            &metrics,
            &mut fonts,
            &mut cache,
            &mut buffer,
        );
        let rgb = |color: Color| u32::from_be_bytes([0, color.r(), color.g(), color.b()]);
        let pixel = |x: i32, y: i32| (y * width as i32 + x) as usize;
        let inv = 255 - BACKDROP_ALPHA as u32;
        let dimmed = |packed: u32| -> u32 {
            let r = ((packed >> 16) & 0xFF) * inv / 255;
            let g = ((packed >> 8) & 0xFF) * inv / 255;
            let b = (packed & 0xFF) * inv / 255;
            (r << 16) | (g << 8) | b
        };

        let mut palette = PaletteState::default();
        palette.open(default_items(
            &[PathBuf::from("src/main.rs")],
            &Keybindings::default(),
        ));
        for _ in 0..MAX_VISIBLE_ROWS {
            palette.move_down();
        }
        painter.pixels[pixel(2, 2)] = rgb(theme::TEXT);
        render(&mut painter, rect, &palette);
        // Backdrop oscurecido ~45% negro sobre el framebuffer visible.
        assert_eq!(painter.pixels[pixel(2, 2)], dimmed(rgb(theme::TEXT)));
        // Tarjeta redondeada: borde de foco arriba, superficie interior y
        // separador en la geometría compartida.
        let mid_x = (rect.x0 + rect.x1) / 2;
        assert_eq!(
            painter.pixels[pixel(mid_x, rect.y0)],
            rgb(theme::FOCUS_BORDER)
        );
        assert_eq!(
            painter.pixels[pixel(mid_x, rect.y1 - 6)],
            rgb(theme::SURFACE)
        );
        let separator = geometry.separator.unwrap();
        assert_eq!(painter.pixels[pixel(mid_x, separator.y0)], rgb(theme::LINE));
        // Icono de búsqueda pintado en su rect compartido.
        let search_icon = geometry.search_icon;
        let icon_area = {
            let pixels: &[u32] = painter.pixels;
            (search_icon.x0..search_icon.x1)
                .flat_map(|x| (search_icon.y0..search_icon.y1).map(move |y| pixels[pixel(x, y)]))
                .filter(|packed| *packed != rgb(theme::SURFACE))
                .count()
        };
        assert!(icon_area > 0, "el icono de búsqueda debe pintarse");
        // Fila seleccionada resaltada con inset y esquinas redondeadas: la
        // ventana de scroll termina en la selección (slot 9).
        let band = geometry.row_band(MAX_VISIBLE_ROWS - 1);
        let selected = geometry.selected_rect(band);
        assert_eq!(
            painter.pixels[pixel((band.x0 + band.x1) / 2, band.y0)],
            rgb(theme::SURFACE)
        );
        assert_eq!(
            painter.pixels[pixel(selected.x0, selected.y0)],
            rgb(theme::SURFACE)
        );
        assert_eq!(
            painter.pixels[pixel((selected.x0 + selected.x1) / 2, selected.y0 + 1)],
            rgb(theme::SEL_BG)
        );

        // Estado vacío limpio tras una consulta sin coincidencias.
        painter.pixels[pixel(2, 2)] = rgb(theme::TEXT);
        palette.push_str("no fixture matches!");
        render(&mut painter, rect, &palette);
        assert_eq!(painter.pixels[pixel(2, 2)], dimmed(rgb(theme::TEXT)));
        assert_eq!(painter.pixels[pixel(mid_x, separator.y0)], rgb(theme::LINE));
        assert_eq!(
            painter.pixels[pixel(mid_x, rect.y1 - 6)],
            rgb(theme::SURFACE)
        );
    }

    #[test]
    fn render_tiny_rect_does_not_panic() {
        let (width, height) = (8, 8);
        let mut pixels = vec![0; (width * height) as usize];
        let mut fonts = FontSystem::new();
        let mut cache = SwashCache::new();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
        let palette_theme = crate::theme::Theme::default();
        let metrics = renderer::CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let mut painter = painter_fixture(
            &palette_theme,
            &mut pixels,
            width,
            height,
            &metrics,
            &mut fonts,
            &mut cache,
            &mut buffer,
        );
        let mut palette = PaletteState::default();
        palette.open(default_items(&[], &Keybindings::default()));
        for rect in [
            PixelRect {
                x0: 0,
                y0: 0,
                x1: 2,
                y1: 2,
            },
            PixelRect {
                x0: 1,
                y0: 1,
                x1: 5,
                y1: 5,
            },
            PixelRect {
                x0: 0,
                y0: 0,
                x1: 8,
                y1: 8,
            },
        ] {
            render(&mut painter, rect, &palette);
        }
    }
}
