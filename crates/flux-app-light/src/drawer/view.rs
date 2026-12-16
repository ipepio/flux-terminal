//! Vistas del cajón: cabecera, fila de proyecto, filtro, árbol y preview con
//! su chrome (título, breadcrumb, codeview resaltado y pie). Todo se pinta
//! con las primitivas compartidas de [`crate::painter::Painter`] bajo clip y
//! acotado al viewport; el preview jamás se envía al parser de VT.

use std::path::Path;

use cosmic_text::{Attrs, Color, Family, Shaping};
use flux_files::EntryKind;

use crate::icons::IconKind;
use crate::painter::{Painter, draw_text, text_width};
use crate::panes::PixelRect;
use crate::renderer::{self, CellMetrics};
use crate::syntax::{self, Lang};
use crate::theme::Theme;

use super::geometry::PAD;
use super::{Drawer, DrawerLayout, Focus, PreviewLayout, PreviewState, Row};

/// Color de una entrada por tipo y extensión (semántica del concepto).
pub(super) fn kind_color(kind: EntryKind, name: &Path, theme: &Theme) -> Color {
    match kind {
        EntryKind::Directory => theme.cyan,
        EntryKind::Symlink => theme.yellow,
        EntryKind::File => match syntax::detect_lang(name) {
            Lang::Rust => theme.orange,
            Lang::Markdown => theme.blue,
            Lang::Toml | Lang::Json | Lang::Yaml => theme.yellow,
            Lang::Shell | Lang::Python => theme.green,
            Lang::CLike | Lang::Plain => theme.text,
        },
        EntryKind::Other => theme.muted,
    }
}

/// Icono de archivo: `Code` para los extensiones de código del concepto,
/// `File` para el resto.
pub(crate) fn file_icon(name: &Path) -> IconKind {
    let Some(ext) = name.extension() else {
        return IconKind::File;
    };
    match ext.as_encoded_bytes().to_ascii_lowercase().as_slice() {
        b"rs" | b"py" | b"sh" | b"js" | b"ts" | b"c" | b"h" => IconKind::Code,
        _ => IconKind::File,
    }
}

/// Breadcrumb `src / main.rs` de la ruta relativa del preview.
fn breadcrumb(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Pinta el cajón completo: cabecera `FILES` con botones, fila de proyecto,
/// árbol expandible con indentación por profundidad y preview con título,
/// breadcrumb, codeview y pie. Todo recortado al rectángulo del cajón y
/// acotado al viewport.
#[allow(clippy::too_many_arguments)]
pub fn render(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    rect: PixelRect,
    drawer: &Drawer,
    metrics: &CellMetrics,
    scale_factor: f64,
    font_system: &mut cosmic_text::FontSystem,
    swash_cache: &mut cosmic_text::SwashCache,
    buffer: &mut cosmic_text::Buffer,
    theme: &Theme,
) {
    let mut painter = Painter {
        theme,
        pixels,
        width,
        height,
        metrics,
        font_system,
        swash_cache,
        buffer,
    };
    let mut view = View::new(&mut painter, drawer, scale_factor);
    view.render(rect);
}

/// Vista con el pintor compartido y la geometría derivada de la escala DPI.
struct View<'a, 'p> {
    painter: &'a mut Painter<'p>,
    drawer: &'a Drawer,
    scale: f64,
    row_h: i32,
}

impl<'a, 'p> View<'a, 'p> {
    fn new(painter: &'a mut Painter<'p>, drawer: &'a Drawer, scale: f64) -> Self {
        let row_h = painter.metrics.cell_height.max(1.0) as i32;
        Self {
            painter,
            drawer,
            scale,
            row_h,
        }
    }

    fn scaled(&self, logical: f64, minimum: f64) -> i32 {
        ((logical * self.scale).round().max(minimum)) as i32
    }

    fn fill(&mut self, rect: PixelRect, color: Color) {
        self.painter.fill(rect, color);
    }

    fn icon(&mut self, kind: IconKind, rect: PixelRect, size: i32, color: Color) {
        self.painter.icon(kind, rect, size, color);
    }

    fn text(&mut self, x: i32, y: i32, text: &str, fg: Color, clip: (i32, i32, i32, i32)) -> i32 {
        let row_h = self.row_h;
        let painter = &mut *self.painter;
        draw_text(
            painter.pixels,
            painter.width,
            painter.height,
            x,
            y,
            row_h,
            text,
            fg,
            clip,
            painter.font_system,
            painter.swash_cache,
            painter.buffer,
        )
    }

    /// Dibuja una fila de spans ya saneados con un único shaping.
    fn spans(
        &mut self,
        x: i32,
        y: i32,
        spans: &[(Color, &str)],
        clip: (i32, i32, i32, i32),
        fallback: Color,
    ) -> i32 {
        let row_h = self.row_h;
        let painter = &mut *self.painter;
        let attrs = Attrs::new().family(Family::Monospace);
        painter.buffer.set_rich_text(
            spans
                .iter()
                .map(|&(color, text)| (text, attrs.clone().color(color))),
            &attrs,
            Shaping::Advanced,
            None,
        );
        painter
            .buffer
            .shape_until_scroll(painter.font_system, false);
        let top = clip.1.max(y);
        let bottom = clip.3.min(y + row_h);
        for run in painter.buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical((x as f32, y as f32 + run.line_y), 1.0);
                let fg = glyph.color_opt.unwrap_or(fallback);
                painter.swash_cache.with_pixels(
                    painter.font_system,
                    physical.cache_key,
                    fg,
                    |dx, dy, pixel| {
                        let px = physical.x + dx;
                        let py = physical.y + dy;
                        if px >= clip.0 && py >= top && px < clip.2 && py < bottom {
                            renderer::blend_pixel(
                                painter.pixels,
                                painter.width,
                                painter.height,
                                px,
                                py,
                                pixel,
                            );
                        }
                    },
                );
            }
        }
        y + row_h
    }

    fn render(&mut self, rect: PixelRect) {
        self.render_shell(rect);
        let layout = self.drawer.layout(rect, self.painter.metrics, self.scale);
        let filtering = self.drawer.filter_active() || !self.drawer.filter().is_empty();
        self.render_header(&layout, filtering);
        self.render_project(&layout);
        if filtering && layout.list.y0 > layout.project.y1 {
            self.render_filter(&layout);
        }
        self.render_tree(rect, &layout, filtering);
        match layout.preview {
            Some(preview) => self.render_preview_chrome(&preview),
            None => self.render_preview_empty(rect, &layout),
        }
    }

    fn render_shell(&mut self, rect: PixelRect) {
        let theme = self.painter.theme;
        self.fill(rect, theme.drawer_bg);
        let focused = self.drawer.focus_state() == Focus::Focused;
        let border = if focused { theme.accent } else { theme.line };
        self.fill(
            PixelRect {
                x0: rect.x0,
                y0: rect.y0,
                x1: rect.x1,
                y1: rect.y0 + 1,
            },
            border,
        );
        self.fill(
            PixelRect {
                x0: rect.x0,
                y0: rect.y1 - 1,
                x1: rect.x1,
                y1: rect.y1,
            },
            border,
        );
        self.fill(
            PixelRect {
                x0: rect.x0,
                y0: rect.y0,
                x1: rect.x0 + 1,
                y1: rect.y1,
            },
            border,
        );
        self.fill(
            PixelRect {
                x0: rect.x1 - 1,
                y0: rect.y0,
                x1: rect.x1,
                y1: rect.y1,
            },
            border,
        );
    }

    /// Cabecera: icono + FILES a la izquierda; Search/Refresh/Close a la
    /// derecha; borde inferior `theme.line`.
    fn render_header(&mut self, layout: &DrawerLayout, filtering: bool) {
        let theme = self.painter.theme;
        let drawer = self.drawer;
        let row_h = self.row_h;
        let header = layout.header;
        self.fill(
            PixelRect {
                y0: header.y1 - 1,
                y1: header.y1,
                ..header
            },
            theme.line,
        );
        let header_text_y = header.y0 + (header.y1 - header.y0 - row_h).max(0) / 2;
        let icon_sz = self.scaled(14.0, 10.0);
        let folder = PixelRect {
            x0: header.x0 + PAD,
            x1: header.x0 + PAD + icon_sz,
            y0: header.y0,
            y1: header.y1,
        };
        self.icon(IconKind::Folder, folder, icon_sz, theme.muted);
        let files_x = folder.x1 + 5;
        let suffix = if drawer.watch_failed() {
            " (auto-refresh unavailable)"
        } else if drawer.truncated() {
            "  (truncado)"
        } else {
            ""
        };
        let files_text = format!("FILES{suffix}");
        self.text(
            files_x,
            header_text_y,
            &files_text,
            theme.text,
            (
                files_x,
                header_text_y,
                layout.header_buttons[0].x0 - 4,
                header.y1,
            ),
        );
        let button_colors = [
            if filtering { theme.accent } else { theme.muted },
            theme.muted,
            theme.muted,
        ];
        let button_icons = [IconKind::Search, IconKind::Refresh, IconKind::Close];
        for (index, rect) in layout.header_buttons.iter().enumerate() {
            self.icon(button_icons[index], *rect, icon_sz, button_colors[index]);
        }
    }

    /// Fila de proyecto: chevron + carpeta abierta + nombre de la raíz +
    /// etiqueta WORKSPACE (muted).
    fn render_project(&mut self, layout: &DrawerLayout) {
        let theme = self.painter.theme;
        let drawer = self.drawer;
        let row_h = self.row_h;
        let project_y = layout.project.y0;
        let chev_sz = self.scaled(11.0, 8.0);
        let icon_sz = self.scaled(14.0, 10.0);
        let mut x = layout.project.x0 + PAD;
        let chev = PixelRect {
            x0: x,
            x1: x + chev_sz,
            y0: project_y,
            y1: project_y + row_h,
        };
        self.icon(IconKind::ChevronDown, chev, chev_sz, theme.muted);
        x = chev.x1 + 4;
        let open_folder = PixelRect {
            x0: x,
            x1: x + icon_sz,
            y0: project_y,
            y1: project_y + row_h,
        };
        self.icon(IconKind::FolderOpen, open_folder, icon_sz, theme.muted);
        x = open_folder.x1 + 6;
        let root = drawer
            .root_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "(sin raíz)".into());
        let workspace_label = "WORKSPACE";
        let workspace_w = text_width(workspace_label, self.painter.metrics.cell_width);
        let workspace_x = (layout.project.x1 - PAD - workspace_w).max(x);
        self.text(
            x,
            project_y,
            &root,
            theme.bright,
            (x, project_y, workspace_x - PAD, project_y + row_h),
        );
        self.text(
            workspace_x,
            project_y,
            workspace_label,
            theme.muted,
            (
                workspace_x,
                project_y,
                layout.project.x1 - PAD,
                project_y + row_h,
            ),
        );
    }

    /// Filtro rápido activo (solo en memoria sobre las filas visibles).
    fn render_filter(&mut self, layout: &DrawerLayout) {
        let theme = self.painter.theme;
        let filter = format!("filter: /{}", self.drawer.filter());
        self.text(
            layout.list.x0,
            layout.project.y1,
            &filter,
            theme.accent,
            (
                layout.list.x0,
                layout.project.y1,
                layout.list.x1,
                layout.list.y0,
            ),
        );
    }

    /// Árbol: solo se pinta el viewport de las filas visibles.
    fn render_tree(&mut self, rect: PixelRect, layout: &DrawerLayout, filtering: bool) {
        let drawer = self.drawer;
        let theme = self.painter.theme;
        let row_h = self.row_h;
        let indent = self.scaled(12.0, 8.0);
        let chev_sz = self.scaled(11.0, 8.0);
        let tree_icon_sz = self.scaled(13.0, 9.0);
        let indices: Option<Vec<usize>> = filtering.then(|| drawer.visible_indices());
        let count = indices.as_ref().map_or(drawer.rows().len(), Vec::len);
        for index in (drawer.scroll()..count).take(drawer.list_rows) {
            let row_index = indices.as_ref().map_or(index, |values| values[index]);
            let Some(row): Option<&Row> = drawer.rows().get(row_index) else {
                break;
            };
            let y = layout.list.y0 + (index - drawer.scroll()) as i32 * row_h;
            if y + row_h > layout.list.y1 {
                break;
            }
            let selected = index == drawer.cursor();
            if selected {
                self.fill(
                    PixelRect {
                        x0: layout.list.x0 - 2,
                        y0: y,
                        x1: rect.x1 - PAD,
                        y1: y + row_h,
                    },
                    theme.sel_bg,
                );
            }
            let row_rect = PixelRect {
                x0: layout.list.x0,
                y0: y,
                x1: rect.x1 - PAD,
                y1: y + row_h,
            };
            let indent_x = layout.list.x0 + (row.depth as i32).saturating_mul(indent);
            let fg = kind_color(row.kind, &row.rel_path, theme);
            let mut icon_x = indent_x;
            if row.kind == EntryKind::Directory {
                let chevron = if row.expanded {
                    IconKind::ChevronDown
                } else {
                    IconKind::ChevronRight
                };
                let slot = PixelRect {
                    x0: icon_x,
                    x1: icon_x + chev_sz,
                    ..row_rect
                };
                self.icon(chevron, slot, chev_sz, theme.muted);
                icon_x += chev_sz + 3;
            }
            let icon = match row.kind {
                EntryKind::Directory => {
                    if row.expanded {
                        IconKind::FolderOpen
                    } else {
                        IconKind::Folder
                    }
                }
                EntryKind::File => file_icon(&row.rel_path),
                _ => IconKind::File,
            };
            let icon_rect = PixelRect {
                x0: icon_x,
                x1: icon_x + tree_icon_sz,
                ..row_rect
            };
            self.icon(icon, icon_rect, tree_icon_sz, fg);
            let text_x = icon_rect.x1 + 5;
            let name = row.name().to_string_lossy();
            self.text(
                text_x,
                y,
                &name,
                if selected { theme.sel_fg } else { fg },
                (text_x, y, row_rect.x1, y + row_h),
            );
        }
    }

    /// Preview sin chrome (estado sin selección o entrada no abierta).
    fn render_preview_empty(&mut self, rect: PixelRect, layout: &DrawerLayout) {
        let top = layout.list.y1;
        if top >= rect.y1 - 1 {
            return;
        }
        let theme = self.painter.theme;
        self.fill(
            PixelRect {
                x0: layout.list.x0,
                y0: top,
                x1: rect.x1 - PAD,
                y1: top + 1,
            },
            theme.line,
        );
        let message = match self.drawer.preview() {
            PreviewState::Symlink => "symlink (no abierto)",
            PreviewState::Unknown => "tipo desconocido (no abierto)",
            PreviewState::Error(_) => "",
            _ => "(sin selección)",
        };
        if !message.is_empty() {
            self.text(
                layout.list.x0,
                top + 1 + PAD / 2,
                message,
                theme.muted,
                (layout.list.x0, top + 1, rect.x1 - PAD, rect.y1 - 1),
            );
        }
    }

    /// Chrome del preview: barra de título con pestaña y botón `Copy`,
    /// breadcrumb `src / main.rs`, codeview con resaltado y números de línea,
    /// y pie `Read only` + lenguaje/UTF-8.
    fn render_preview_chrome(&mut self, preview: &PreviewLayout) {
        self.render_preview_title(preview);
        self.render_preview_path(preview);
        self.render_preview_body(preview);
        self.render_preview_footer(preview);
    }

    fn render_preview_title(&mut self, preview: &PreviewLayout) {
        let theme = self.painter.theme;
        let drawer = self.drawer;
        let row_h = self.row_h;
        let icon_sz = self.scaled(13.0, 9.0);
        let name = drawer.preview_name().unwrap_or("");
        let path = drawer.preview_path().unwrap_or(Path::new(""));
        self.fill(preview.title, theme.header_bg);
        self.fill(
            PixelRect {
                x0: preview.title.x0,
                y0: preview.title.y1 - 1,
                x1: preview.title.x1,
                y1: preview.title.y1,
            },
            theme.line,
        );
        let title_y = preview.title.y0 + (preview.title.y1 - preview.title.y0 - row_h).max(0) / 2;
        let icon_x = preview.title.x0 + PAD;
        let tab_icon = PixelRect {
            x0: icon_x,
            x1: icon_x + icon_sz,
            y0: preview.title.y0,
            y1: preview.title.y1,
        };
        self.icon(file_icon(path), tab_icon, icon_sz, theme.muted);
        let name_x = tab_icon.x1 + 5;
        let tab_end = (name_x + text_width(name, self.painter.metrics.cell_width) + 6)
            .min(preview.title.x1 - PAD - icon_sz - 8);
        if tab_end > name_x {
            self.fill(
                PixelRect {
                    x0: preview.title.x0,
                    y0: preview.title.y1 - 2,
                    x1: tab_end,
                    y1: preview.title.y1,
                },
                theme.accent,
            );
        }
        self.text(
            name_x,
            title_y,
            name,
            theme.bright,
            (
                name_x,
                preview.title.y0,
                preview.copy_button.x0 - 4,
                preview.title.y1 - 2,
            ),
        );
        self.icon(IconKind::Copy, preview.copy_button, icon_sz, theme.muted);
    }

    /// Ruta breadcrumb en `theme.muted`.
    fn render_preview_path(&mut self, preview: &PreviewLayout) {
        if preview.path.y1 <= preview.path.y0 {
            return;
        }
        let theme = self.painter.theme;
        let row_h = self.row_h;
        let path = self.drawer.preview_path().unwrap_or(Path::new(""));
        let crumb = breadcrumb(path);
        let path_y = preview.path.y0 + (preview.path.y1 - preview.path.y0 - row_h).max(0) / 2;
        self.text(
            preview.path.x0 + PAD,
            path_y,
            &crumb,
            theme.muted,
            (
                preview.path.x0 + PAD,
                preview.path.y0,
                preview.path.x1 - PAD,
                preview.path.y1,
            ),
        );
    }

    /// Cuerpo: resaltado léxico O(n) con números de línea, acotado al
    /// viewport (jamás al límite completo por frame).
    fn render_preview_body(&mut self, preview: &PreviewLayout) {
        if preview.code.y1 <= preview.code.y0 {
            return;
        }
        let theme = self.painter.theme;
        let row_h = self.row_h;
        let drawer = self.drawer;
        let path = drawer.preview_path().unwrap_or(Path::new(""));
        let lang = syntax::detect_lang(path);
        let code_clip = (
            preview.code.x0,
            preview.code.y0,
            preview.code.x1,
            preview.code.y1,
        );
        let mut py = preview.code.y0 + PAD / 2;
        match drawer.preview() {
            PreviewState::Ready { lines, truncated } => {
                let preview_bottom = preview.code.y1 - PAD / 2;
                let visible = ((preview_bottom - py) / row_h).max(0) as usize;
                let code_rows = visible.saturating_sub(usize::from(*truncated));
                let number_width = lines.len().to_string().len();
                for (offset, line) in lines
                    .iter()
                    .enumerate()
                    .skip(drawer.preview_scroll())
                    .take(code_rows)
                {
                    let number = format!("{:>number_width$} | ", offset + 1);
                    let tokens = syntax::highlight_line(line, lang);
                    let mut spans = Vec::with_capacity(tokens.len() + 1);
                    spans.push((theme.line_num, number.as_str()));
                    spans.extend(
                        tokens
                            .iter()
                            .map(|(kind, text)| (syntax::token_color(*kind, theme), text.as_str())),
                    );
                    py = self.spans(preview.code.x0 + PAD / 2, py, &spans, code_clip, theme.text);
                }
                if *truncated && visible > 0 {
                    self.text(
                        preview.code.x0 + PAD / 2,
                        py,
                        "(truncado)",
                        theme.yellow,
                        code_clip,
                    );
                }
            }
            PreviewState::Loading => {
                self.text(
                    preview.code.x0 + PAD / 2,
                    py,
                    "cargando…",
                    theme.muted,
                    code_clip,
                );
            }
            PreviewState::Binary => {
                self.text(
                    preview.code.x0 + PAD / 2,
                    py,
                    "binario (no mostrado)",
                    theme.muted,
                    code_clip,
                );
            }
            PreviewState::Error(message) => {
                let text = format!("error: {message}");
                self.text(
                    preview.code.x0 + PAD / 2,
                    py,
                    &text,
                    theme.sel_fg,
                    code_clip,
                );
            }
            _ => {}
        }
    }

    /// Pie: borde superior, `Read only` con icono de candado a la izquierda y
    /// lenguaje + UTF-8 a la derecha.
    fn render_preview_footer(&mut self, preview: &PreviewLayout) {
        if preview.footer.y1 <= preview.footer.y0 {
            return;
        }
        let theme = self.painter.theme;
        let row_h = self.row_h;
        self.fill(
            PixelRect {
                x0: preview.footer.x0,
                y0: preview.footer.y0,
                x1: preview.footer.x1,
                y1: preview.footer.y0 + 1,
            },
            theme.line,
        );
        let footer_y =
            preview.footer.y0 + (preview.footer.y1 - preview.footer.y0 - row_h).max(0) / 2;
        let lock_sz = self.scaled(11.0, 8.0);
        let lock = PixelRect {
            x0: preview.footer.x0 + PAD - 2,
            x1: preview.footer.x0 + PAD - 2 + lock_sz,
            y0: preview.footer.y0,
            y1: preview.footer.y1,
        };
        self.icon(IconKind::Lock, lock, lock_sz, theme.muted);
        let read_only_x = lock.x1 + 4;
        let path = self.drawer.preview_path().unwrap_or(Path::new(""));
        let lang = syntax::detect_lang(path);
        let right_text = format!("{} · UTF-8", syntax::lang_label(lang));
        let right_w = text_width(&right_text, self.painter.metrics.cell_width);
        let right_x = (preview.footer.x1 - PAD - right_w).max(read_only_x + PAD);
        self.text(
            read_only_x,
            footer_y,
            "Read only",
            theme.muted,
            (
                read_only_x,
                preview.footer.y0,
                right_x - PAD,
                preview.footer.y1,
            ),
        );
        self.text(
            right_x,
            footer_y,
            &right_text,
            theme.muted,
            (
                right_x,
                preview.footer.y0,
                preview.footer.x1 - PAD,
                preview.footer.y1,
            ),
        );
    }
}
