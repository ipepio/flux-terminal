//! Pintado del chrome: tabbar, crumbbar, cabecera de panel, prompt en
//! línea, statusbar y toast.

use std::borrow::Cow;
use std::path::Path;

use cosmic_text::Color;
use flux_workspace::TabId;

use crate::config::UiConfig;
use crate::icons::{self, IconKind};
use crate::painter::{self, Painter, draw_text, pack};
use crate::panes::PixelRect;
use crate::theme::Theme;

use super::geometry::{
    CLOSE_WIDTH, MIN_CLOSE_SLOT, TOOL_RADIUS, drawer_button, new_tab_rect, tabbar_zones,
};
use super::{PANE_HEADER_BTN, tab_rect};

pub(super) const PAD: i32 = 8;
pub(super) const DOT_SIZE: i32 = 6;

pub struct TabItem<'a> {
    pub id: TabId,
    pub label: &'a str,
    pub active: bool,
}

/// Datos de pintado compartidos por las bandas; no posee estado de UI.
pub struct StatusInfo<'a> {
    pub cwd: &'a str,
    pub git_branch: Option<&'a str>,
    pub sessions: usize,
    pub panes: usize,
    pub drawer_open: bool,
    pub zoomed: bool,
    pub osc_exit: Option<i32>,
    pub osc_blocks: usize,
    pub agent_ui: bool,
}

/// Métodos especializados del chrome sobre el pintor compartido.
impl Painter<'_> {
    fn dot(&mut self, rect: PixelRect, color: Color) {
        let x0 = rect.x0 + PAD;
        let y0 = rect.y0 + (rect.y1 - rect.y0 - DOT_SIZE).max(0) / 2;
        self.fill(
            PixelRect {
                x0,
                y0,
                x1: (x0 + DOT_SIZE).min(rect.x1),
                y1: (y0 + DOT_SIZE).min(rect.y1),
            },
            color,
        );
    }

    /// Dibuja el texto en `x` y devuelve la posición tras él (flujo
    /// izquierda→derecha con la misma estimación de ancho que el resto).
    fn label_flow(&mut self, rect: PixelRect, x: i32, text: &str, color: Color) -> i32 {
        if text.is_empty() {
            return x;
        }
        self.label(rect, x, text, color);
        x + self.label_width(text)
    }

    /// Medida truncada al límite que pinta `draw_text`; distinta de
    /// `painter::text_width` sin cota.
    fn label_width(&self, text: &str) -> i32 {
        (text.chars().take(painter::TEXT_MAX_CHARS).count() as f32
            * self.metrics.cell_width.max(1.0))
        .ceil() as i32
    }

    fn right_label(&mut self, rect: PixelRect, right: i32, text: &str, color: Color) -> i32 {
        let left = right - self.label_width(text);
        if left < rect.x0 {
            return right;
        }
        self.label(PixelRect { x1: right, ..rect }, left, text, color);
        left - PAD
    }

    /// Icono + texto alineados a la izquierda; devuelve la posición tras el
    /// grupo.
    fn left_icon_label(
        &mut self,
        rect: PixelRect,
        x: i32,
        kind: IconKind,
        text: &str,
        color: Color,
    ) -> i32 {
        const ICON_W: i32 = 13;
        if text.is_empty() || x + ICON_W >= rect.x1 {
            return x;
        }
        let icon = PixelRect {
            x0: x,
            x1: x + ICON_W,
            ..rect
        };
        self.icon(kind, icon, 12, color);
        let text_x = x + ICON_W + 5;
        self.label(PixelRect { x0: text_x, ..rect }, text_x, text, color);
        text_x + self.label_width(text) + PAD
    }

    /// Botón de herramienta redondeado (~28×28, radio ~7) con superficie y
    /// borde suaves; el icono queda centrado en el mismo rect.
    fn tool_button(&mut self, rect: PixelRect, kind: IconKind, size: i32, color: Color) {
        let theme = self.theme;
        let clip = Some((0, 0, self.width as i32, self.height as i32));
        icons::fill_rounded_rect(
            self.pixels,
            self.width,
            self.height,
            rect.x0,
            rect.y0,
            rect.x1,
            rect.y1,
            TOOL_RADIUS,
            pack(theme.surface),
            clip,
        );
        icons::stroke_rounded_rect(
            self.pixels,
            self.width,
            self.height,
            rect.x0,
            rect.y0,
            rect.x1,
            rect.y1,
            TOOL_RADIUS,
            1,
            pack(theme.line),
            clip,
        );
        self.icon(kind, rect, size, color);
    }

    /// Icono + texto alineados a la derecha (terminan en `right`);
    /// devuelve la posición para el siguiente grupo.
    fn right_icon_label(
        &mut self,
        rect: PixelRect,
        right: i32,
        kind: IconKind,
        text: &str,
        color: Color,
    ) -> i32 {
        const ICON_W: i32 = 13;
        if text.is_empty() {
            return right;
        }
        let text_x = right - self.label_width(text);
        let icon_x0 = text_x - 5 - ICON_W;
        if icon_x0 < rect.x0 {
            return right;
        }
        let icon = PixelRect {
            x0: icon_x0,
            x1: icon_x0 + ICON_W,
            ..rect
        };
        self.icon(kind, icon, 12, color);
        self.label(
            PixelRect {
                x0: text_x,
                x1: right,
                ..rect
            },
            text_x,
            text,
            color,
        );
        icon_x0 - PAD
    }
}

pub fn render_tabbar(painter: &mut Painter<'_>, bar: PixelRect, tabs: &[TabItem<'_>], tools: bool) {
    let theme = painter.theme;
    // El fondo cubre también el hueco reservado a los botones de ventana
    // (macOS): es la misma banda de chrome, no un hueco vacío.
    painter.fill(PixelRect { x0: 0, ..bar }, theme.chrome_bg);
    let separator = bar.y1 - 1;
    let (tabs_area, buttons) = tabbar_zones(bar, tools);
    if let Some([palette, settings]) = buttons {
        painter.tool_button(palette, IconKind::Search, 15, theme.dim);
        painter.tool_button(settings, IconKind::Settings, 15, theme.dim);
    }
    for (index, tab) in tabs.iter().enumerate() {
        let Some(rect) = tab_rect(tabs_area, index, tabs.len()) else {
            break;
        };
        if tab.active {
            painter.fill(rect, theme.bg);
            active_tab_accent(painter, rect, separator);
        }
        painter.fill(
            PixelRect {
                x0: rect.x1 - 1,
                ..rect
            },
            theme.line,
        );
        if rect.x1 - rect.x0 < MIN_CLOSE_SLOT {
            painter.icon(
                IconKind::Terminal,
                rect,
                12,
                if tab.active {
                    theme.accent
                } else {
                    theme.muted
                },
            );
            continue;
        }
        let fallback;
        let label = if tab.label.is_empty() {
            fallback = format!("Tab {}", tab.id.as_u64());
            &fallback
        } else {
            tab.label
        };
        let icon = PixelRect {
            x0: rect.x0 + 6,
            x1: rect.x0 + 18,
            ..rect
        };
        painter.icon(
            IconKind::Terminal,
            icon,
            12,
            if tab.active {
                theme.accent
            } else {
                theme.muted
            },
        );
        let label_x = rect.x0 + 26;
        let close_x0 = rect.x1 - CLOSE_WIDTH;
        painter.label(
            PixelRect {
                x0: label_x,
                x1: (close_x0 - 4).max(label_x),
                ..rect
            },
            label_x,
            label,
            if tab.active { theme.bright } else { theme.dim },
        );
        let close = PixelRect {
            x0: close_x0,
            x1: rect.x1,
            ..rect
        };
        painter.icon(IconKind::Close, close, 10, theme.muted);
    }
    // La línea inferior cruza toda la banda, también el hueco de los botones
    // de ventana (macOS): la chrome se lee como una sola barra.
    painter.fill(
        PixelRect {
            x0: 0,
            y0: separator,
            ..bar
        },
        theme.line,
    );
    if let Some(plus) = new_tab_rect(tabs_area, tabs.len()) {
        painter.icon(IconKind::Plus, plus, 14, theme.muted);
    }
}

/// Indicador de la pestaña activa.
///
/// En Linux la tabbar vive bajo la decoración de la ventana, así que el acento
/// es una línea de ancho completo en el borde superior de la pestaña. En macOS
/// la chrome llega al canto de la ventana (barra de título integrada): la misma
/// línea en `y = 0` parece un neón pegado al borde, así que se dibuja una
/// cápsula corta, separada del canto y de los extremos de la pestaña.
#[cfg(target_os = "macos")]
fn active_tab_accent(painter: &mut Painter<'_>, rect: PixelRect, separator: i32) {
    /// Alto de la cápsula y separación con el canto superior de la ventana.
    const THICKNESS: i32 = 3;
    const OFFSET_Y: i32 = 6;
    /// Ancho máximo: un indicador corto, no una línea de lado a lado.
    const MAX_WIDTH: i32 = 56;
    /// Intensidad del acento: pleno sobre el canto se lee como un neón.
    const INTENSITY: f32 = 0.55;

    let theme = painter.theme;
    let tab_width = rect.x1 - rect.x0;
    let width = MAX_WIDTH.min(tab_width / 3);
    if width < 12 {
        return;
    }
    let x0 = rect.x0 + (tab_width - width) / 2;
    let y0 = rect.y0 + OFFSET_Y;
    let y1 = (y0 + THICKNESS).min(separator);
    if y1 <= y0 {
        return;
    }
    let color = painter::blend(theme.tab_accent, theme.bg, INTENSITY);
    let clip = Some((0, 0, painter.width as i32, painter.height as i32));
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        x0,
        y0,
        x0 + width,
        y1,
        THICKNESS / 2,
        pack(color),
        clip,
    );
}

#[cfg(not(target_os = "macos"))]
fn active_tab_accent(painter: &mut Painter<'_>, rect: PixelRect, separator: i32) {
    let theme = painter.theme;
    painter.fill(
        PixelRect {
            y1: (rect.y0 + 2).min(separator),
            ..rect
        },
        theme.tab_accent,
    );
}

pub fn render_crumbbar(painter: &mut Painter<'_>, bar: PixelRect, status: &StatusInfo<'_>) {
    let theme = painter.theme;
    painter.fill(bar, theme.crumb_bg);
    painter.fill(
        PixelRect {
            y0: bar.y1 - 1,
            ..bar
        },
        theme.line,
    );
    render_location(painter, bar, status);
}

/// Una sola ubicación para ruta, rama y estado de los paneles. Prioriza el
/// nombre de carpeta frente al padre si queda poco espacio.
fn render_location(painter: &mut Painter<'_>, bar: PixelRect, status: &StatusInfo<'_>) {
    if bar.x1 - bar.x0 < 2 * PAD + 20 {
        return;
    }
    let theme = painter.theme;
    let cwd = Path::new(status.cwd);
    let name = cwd
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or(Cow::Borrowed(status.cwd));
    // Carril derecho (de derecha a izquierda): pill ZOOM y recuento.
    let lane = PixelRect {
        x0: bar.x0 + (bar.x1 - bar.x0) / 3,
        ..bar
    };
    let mut right = render_location_status(painter, bar, lane, status);
    let mut x = bar.x0 + PAD;
    let folder = PixelRect {
        x0: x,
        x1: x + 13,
        ..bar
    };
    if folder.x1 >= right {
        return;
    }
    painter.icon(IconKind::Folder, folder, 13, theme.muted);
    x += 20;
    let name_width = painter.label_width(&name);
    if let Some(branch) = status.git_branch {
        let branch_lane = PixelRect {
            x0: x + name_width + PAD,
            ..bar
        };
        right = painter.right_icon_label(
            branch_lane,
            right,
            IconKind::GitBranch,
            branch,
            theme.magenta,
        );
    }
    let path = PixelRect { x1: right, ..bar };
    let x = render_location_parent(painter, path, x, right, cwd, name_width);
    painter.label(path, x, &name, theme.bright);
}

/// Estado compacto alineado a la derecha: pill ZOOM y recuento de paneles.
fn render_location_status(
    painter: &mut Painter<'_>,
    bar: PixelRect,
    lane: PixelRect,
    status: &StatusInfo<'_>,
) -> i32 {
    let theme = painter.theme;
    let mut right = bar.x1 - PAD;
    if status.zoomed {
        right = render_zoom_pill(painter, bar, lane, right);
    }
    if status.panes > 1 {
        right = painter.right_label(lane, right, &format!("{} panes", status.panes), theme.muted);
    }
    right
}

fn render_zoom_pill(painter: &mut Painter<'_>, bar: PixelRect, lane: PixelRect, right: i32) -> i32 {
    let theme = painter.theme;
    const TEXT: &str = "ZOOM";
    let text_w = painter.label_width(TEXT);
    let x0 = right - text_w - 12;
    if x0 < lane.x0 {
        return right;
    }
    let y0 = bar.y0 + 4;
    let y1 = (bar.y1 - 4).max(y0 + 1);
    let clip = (bar.x0, bar.y0, bar.x1, bar.y1);
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        x0,
        y0,
        right,
        y1,
        5,
        pack(theme.header_focused_bg),
        Some(clip),
    );
    icons::stroke_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        x0,
        y0,
        right,
        y1,
        5,
        1,
        pack(theme.accent),
        Some(clip),
    );
    painter.label(
        PixelRect {
            x0,
            x1: right,
            y0,
            y1,
        },
        x0 + 6,
        TEXT,
        theme.accent,
    );
    x0 - PAD
}

/// Antepasado de la ruta con chevron si cabe antes del nombre; devuelve la
/// posición siguiente para el nombre.
fn render_location_parent(
    painter: &mut Painter<'_>,
    path: PixelRect,
    mut x: i32,
    right: i32,
    cwd: &Path,
    name_width: i32,
) -> i32 {
    let theme = painter.theme;
    if let Some(parent) = cwd
        .parent()
        .and_then(Path::file_name)
        .map(|p| p.to_string_lossy())
        && x + painter.label_width(&parent) + 17 + name_width <= right
    {
        x = painter.label_flow(path, x, &parent, theme.muted);
        painter.icon(
            IconKind::ChevronRight,
            PixelRect {
                x0: x,
                x1: x + 11,
                ..path
            },
            11,
            theme.muted,
        );
        x += 17;
    }
    x
}

pub fn render_pane_header(
    painter: &mut Painter<'_>,
    rect: PixelRect,
    focused: bool,
    title: &str,
    exited: Option<i32>,
) {
    let theme = painter.theme;
    painter.fill(
        rect,
        if focused {
            theme.header_focused_bg
        } else {
            theme.header_bg
        },
    );
    painter.fill(
        PixelRect {
            y0: rect.y1 - 1,
            ..rect
        },
        theme.line,
    );
    painter.dot(rect, if focused { theme.accent } else { theme.muted });
    let mut x = rect.x0 + 2 * PAD + DOT_SIZE;
    let icon = PixelRect {
        x0: x,
        x1: x + 13,
        ..rect
    };
    painter.icon(
        IconKind::Terminal,
        icon,
        12,
        if focused { theme.accent } else { theme.muted },
    );
    x += 20;
    // Tres botones icono a la derecha: split der, split abajo, cerrar.
    let buttons_x0 = rect.x1 - 3 * PANE_HEADER_BTN;
    for (offset, kind) in [IconKind::SplitRight, IconKind::SplitDown, IconKind::Close]
        .into_iter()
        .enumerate()
    {
        let button = PixelRect {
            x0: buttons_x0 + offset as i32 * PANE_HEADER_BTN,
            x1: buttons_x0 + (offset as i32 + 1) * PANE_HEADER_BTN,
            ..rect
        };
        painter.icon(kind, button, 12, theme.muted);
    }
    let mut label_x1 = buttons_x0 - PAD;
    if let Some(code) = exited {
        label_x1 = painter.right_label(
            PixelRect {
                x0: x,
                x1: label_x1,
                ..rect
            },
            label_x1,
            &format!("exit {code}"),
            exit_color(code, theme),
        );
    }
    painter.label(
        PixelRect {
            x0: x,
            x1: label_x1.max(x),
            ..rect
        },
        x,
        title,
        if focused { theme.bright } else { theme.dim },
    );
}

pub fn render_inline_prompt(
    painter: &mut Painter<'_>,
    rect: PixelRect,
    label: &str,
    value: &str,
    hint: &str,
) {
    let theme = painter.theme;
    if rect.y0 >= rect.y1 {
        return;
    }
    painter.fill(rect, theme.header_focused_bg);
    painter.fill(
        PixelRect {
            y0: rect.y1 - 1,
            ..rect
        },
        theme.accent,
    );
    let x = rect.x0 + PAD;
    let value_x = x + painter.label_width(label) + PAD;
    let right = painter.right_label(
        PixelRect {
            x0: value_x + painter.label_width(value) + PAD,
            ..rect
        },
        rect.x1 - PAD,
        hint,
        theme.dim,
    );
    let text_rect = PixelRect {
        x1: right,
        y1: rect.y1 - 1,
        ..rect
    };
    painter.label(text_rect, x, label, theme.accent);
    painter.label(text_rect, value_x, value, theme.bright);
}

pub fn render_statusbar(
    painter: &mut Painter<'_>,
    bar: PixelRect,
    status: &StatusInfo<'_>,
    ui: &UiConfig,
) {
    let theme = painter.theme;
    painter.fill(bar, theme.chrome_bg);
    painter.fill(
        PixelRect {
            y1: bar.y0 + 1,
            ..bar
        },
        theme.line,
    );
    let bar = if let Some(button) = drawer_button(bar) {
        let color = if status.drawer_open {
            theme.accent
        } else {
            theme.dim
        };
        painter.icon(IconKind::PanelRight, button, 14, color);
        PixelRect {
            x1: button.x0,
            ..bar
        }
    } else {
        bar
    };
    // Carril derecho (de derecha a izquierda): UTF-8, aprobación/OSC, AGENT.
    let lane = PixelRect {
        x0: bar.x0 + (bar.x1 - bar.x0) / 2,
        ..bar
    };
    let mut right = bar.x1 - PAD;
    right = painter.right_label(lane, right, "UTF-8", theme.muted);
    if status.osc_blocks > 0 || status.osc_exit.is_some() {
        if let Some(code) = status.osc_exit {
            right = painter.right_label(
                lane,
                right,
                &format!("exit:{code}"),
                exit_color(code, theme),
            );
        }
        right = painter.right_label(
            lane,
            right,
            &format!("blk:{}", status.osc_blocks),
            theme.dim,
        );
    } else if status.agent_ui {
        right = painter.right_icon_label(
            lane,
            right,
            IconKind::Lock,
            "approval required",
            theme.muted,
        );
    }
    if status.agent_ui {
        right = painter.right_icon_label(lane, right, IconKind::Sparkle, "AGENT", theme.accent);
    }
    if ui.compact && ui.show_crumbbar {
        if status.sessions > 1 {
            right = painter.right_icon_label(
                lane,
                right,
                IconKind::Terminal,
                &format!("{} sessions", status.sessions),
                theme.muted,
            );
        }
        render_location(painter, PixelRect { x1: right, ..bar }, status);
        return;
    }
    // Sin ruta integrada, conserva el indicador local sin repetir la rama Git.
    let bar = PixelRect { x1: right, ..bar };
    let mut x = bar.x0 + PAD;
    if x + DOT_SIZE > bar.x1 {
        return;
    }
    let dot_y = bar.y0 + (bar.y1 - bar.y0 - DOT_SIZE).max(0) / 2;
    painter.fill(
        PixelRect {
            x0: x,
            x1: x + DOT_SIZE,
            y0: dot_y,
            y1: dot_y + DOT_SIZE,
        },
        theme.green,
    );
    x += DOT_SIZE + 6;
    x = painter.label_flow(bar, x, "Local workspace", theme.green);
    x += PAD;
    painter.left_icon_label(
        bar,
        x,
        IconKind::Terminal,
        &format!("{} sessions", status.sessions),
        theme.muted,
    );
}

/// Pinta el toast como píldora flotante (superficie, borde de foco y texto
/// brillante saneado), recortada a su rectángulo.
pub fn render_toast(painter: &mut Painter<'_>, rect: PixelRect, message: &str) {
    let theme = painter.theme;
    if rect.x1 <= rect.x0 || rect.y1 <= rect.y0 {
        return;
    }
    let clip = (rect.x0, rect.y0, rect.x1, rect.y1);
    icons::fill_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        8,
        pack(theme.surface),
        Some(clip),
    );
    icons::stroke_rounded_rect(
        painter.pixels,
        painter.width,
        painter.height,
        rect.x0,
        rect.y0,
        rect.x1,
        rect.y1,
        8,
        1,
        pack(theme.focus_border),
        Some(clip),
    );
    let text_x = rect.x0 + (rect.x1 - rect.x0 - painter.label_width(message)).max(0) / 2;
    let row_h = painter.metrics.cell_height.max(1.0) as i32;
    let y = rect.y0 + (rect.y1 - rect.y0 - row_h).max(0) / 2;
    // Clip interior propio y `y` centrado sobre el rect completo: no coincide
    // con `Painter::label`, que centra usando el mismo rect del clip.
    draw_text(
        painter.pixels,
        painter.width,
        painter.height,
        text_x,
        y,
        row_h,
        message,
        theme.bright,
        (rect.x0 + 1, rect.y0 + 1, rect.x1 - 1, rect.y1 - 1),
        painter.font_system,
        painter.swash_cache,
        painter.buffer,
    );
}

fn exit_color(code: i32, theme: &Theme) -> Color {
    if code == 0 { theme.green } else { theme.red }
}
