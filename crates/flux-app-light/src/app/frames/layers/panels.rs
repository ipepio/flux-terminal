//! Capa de paneles: fondo, snapshot VT, scrollbar, cabecera y borde.

use std::path::Path;

use flux_workspace::SessionId;

use crate::app::state::{MouseState, PanelCache, SelectionState};
use crate::config::AppConfig;
use crate::tabs::TabStore;
use crate::theme::Theme;
use crate::{chrome, panes, renderer, scrollbar};

use super::super::present::Canvas;
use super::super::short_cwd;
use crate::app::state::Typography;

pub(in crate::app::frames) struct Scene<'a> {
    pub(in crate::app::frames) panes: &'a [panes::Pane],
    pub(in crate::app::frames) tabs: &'a TabStore,
    pub(in crate::app::frames) panels: &'a PanelCache,
    pub(in crate::app::frames) selection: &'a SelectionState,
    pub(in crate::app::frames) mouse: &'a MouseState,
    pub(in crate::app::frames) config: &'a AppConfig,
    pub(in crate::app::frames) shell: &'a str,
    pub(in crate::app::frames) focused: Option<SessionId>,
}

pub(in crate::app::frames) fn render(
    canvas: &mut Canvas<'_>,
    typography: &mut Typography,
    theme: &Theme,
    scene: &Scene<'_>,
) {
    let workspace = scene.tabs.workspace();
    let active_tab = workspace.active_tab();
    for pane in scene.panes.iter().filter(|p| p.visible()) {
        let outer = pane.outer_rect;
        renderer::fill_rect(
            canvas.pixels,
            canvas.width,
            canvas.height,
            outer.x0,
            outer.y0,
            outer.x1,
            outer.y1,
            theme.panel,
        );
        if let Some(snapshot) = scene.panels.snapshot(pane.session) {
            let sel = scene.selection.range_for(pane.session);
            renderer::render_snapshot_in_rect(
                canvas.pixels,
                canvas.width,
                canvas.height,
                snapshot,
                &typography.metrics,
                &mut typography.font_system,
                &mut typography.swash_cache,
                &mut typography.buffer,
                sel,
                Some(pane.rect),
                theme,
                scene.config.font_family.as_deref(),
                scene.config.cursor_style,
            );
        }
        if let Some((offset, history)) = scene.mouse.scroll_extent(pane.session) {
            scrollbar::render(
                canvas.pixels,
                canvas.width,
                canvas.height,
                pane.rect,
                &typography.metrics,
                offset,
                history,
                pane.rows,
                theme,
                scene.mouse.scrollbar_drag() == Some(pane.session),
            );
        }
        let focused = scene.focused == Some(pane.session);
        if let Some(rect) = pane.header_rect {
            let title = if scene.config.ui.compact && scene.panes.len() == 1 {
                Some(short_cwd(Path::new(scene.shell)))
            } else {
                active_tab
                    .and_then(|tab| tab.session(pane.session))
                    .map(|session| short_cwd(&session.cwd))
            };
            let exited = scene
                .tabs
                .session(pane.session)
                .and_then(|proc| proc.exited)
                .and_then(|status| status.code());
            let mut painter = canvas.painter(theme, typography);
            chrome::render_pane_header(
                &mut painter,
                rect,
                focused,
                title.as_deref().unwrap_or("Terminal"),
                exited,
            );
        }
        // El borde exterior se pinta después para enmarcar también la cabecera.
        renderer::draw_pane_border(
            canvas.pixels,
            canvas.width,
            canvas.height,
            pane.outer_rect,
            focused,
            theme,
        );
    }
}
