//! Capa de chrome: tabbar, crumbbar y statusbar.

use std::borrow::Cow;

use flux_files::GitState;
use flux_terminal::ShellSnapshot;

use crate::app::state::ViewState;
use crate::config::AppConfig;
use crate::drawer::Drawer;
use crate::tabs::TabStore;
use crate::theme::Theme;
use crate::{chrome, panes};

use super::super::present::Canvas;
use super::super::short_cwd;
use crate::app::state::Typography;

pub(in crate::app::frames) struct Scene<'a> {
    pub(in crate::app::frames) layout: &'a chrome::ChromeLayout,
    pub(in crate::app::frames) config: &'a AppConfig,
    pub(in crate::app::frames) tabs: &'a TabStore,
    pub(in crate::app::frames) panes: &'a [panes::Pane],
    pub(in crate::app::frames) drawer: &'a Drawer,
    pub(in crate::app::frames) view: &'a ViewState,
    pub(in crate::app::frames) shell: Option<&'a ShellSnapshot>,
}

pub(in crate::app::frames) fn render(
    canvas: &mut Canvas<'_>,
    typography: &mut Typography,
    theme: &Theme,
    scene: &Scene<'_>,
) {
    let layout = scene.layout;
    if layout.tabbar.is_none()
        && layout.titlebar.is_none()
        && layout.crumbbar.is_none()
        && layout.statusbar.is_none()
    {
        return;
    }
    let workspace = scene.tabs.workspace();
    let active_tab = workspace.active_tab();
    let cwd = active_tab
        .and_then(|tab| tab.session(tab.focused_session()))
        .map(|session| session.cwd.to_string_lossy());
    let git_branch = match scene.drawer.git() {
        GitState::Branch(name) => Some(name.as_str()),
        _ => None,
    };
    let status = chrome::StatusInfo {
        cwd: cwd.as_deref().unwrap_or("—"),
        git_branch,
        sessions: workspace
            .tabs()
            .iter()
            .map(|tab| tab.sessions().len())
            .sum(),
        panes: scene.panes.iter().filter(|pane| pane.visible()).count(),
        drawer_open: scene.drawer.open(),
        zoomed: scene.view.zoomed(),
        osc_exit: scene
            .shell
            .and_then(|snap| snap.recent.last())
            .and_then(|block| block.exit_code)
            .map(i32::from),
        osc_blocks: scene.shell.map_or(0, |snap| snap.recent.len()),
        agent_ui: cfg!(feature = "agent-ui"),
    };
    let labels: Vec<_> = workspace
        .tabs()
        .iter()
        .map(|tab| {
            tab.title().map(Cow::Borrowed).unwrap_or_else(|| {
                tab.session(tab.focused_session())
                    .map(|session| short_cwd(&session.cwd))
                    .unwrap_or_default()
            })
        })
        .collect();
    let tabs: Vec<_> = workspace
        .tabs()
        .iter()
        .zip(&labels)
        .map(|(tab, label)| chrome::TabItem {
            id: tab.id(),
            label,
            active: workspace.active_tab_id() == Some(tab.id()),
        })
        .collect();
    let mut painter = canvas.painter(theme, typography);
    if let Some(tabbar) = layout.tabbar {
        chrome::render_tabbar(&mut painter, tabbar, &tabs, scene.config.ui.show_topbar);
    }
    // macOS sin tabbar: la franja de los botones de ventana conserva el fondo
    // de chrome para que no aparezca el terminal debajo.
    if let Some(titlebar) = layout.titlebar {
        let theme = painter.theme;
        painter.fill(titlebar, theme.chrome_bg);
    }
    if let Some(crumbbar) = layout.crumbbar {
        chrome::render_crumbbar(&mut painter, crumbbar, &status);
    }
    if let Some(statusbar) = layout.statusbar {
        chrome::render_statusbar(&mut painter, statusbar, &status, &scene.config.ui);
    }
}
