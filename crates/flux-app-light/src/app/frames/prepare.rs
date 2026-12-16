//! Preparación del frame: datos, geometría, sincronización y snapshots.

use crate::{chrome, drawer, panes};

use super::super::App;

/// Datos y geometría calculados antes de tocar la superficie.
pub(in crate::app::frames) struct FramePlan {
    pub(in crate::app::frames) width: u32,
    pub(in crate::app::frames) height: u32,
    pub(in crate::app::frames) chrome_layout: chrome::ChromeLayout,
    pub(in crate::app::frames) panes: Vec<panes::Pane>,
    pub(in crate::app::frames) search_bar: Option<panes::PixelRect>,
    pub(in crate::app::frames) rename_bar: Option<panes::PixelRect>,
    pub(in crate::app::frames) drawer_rect: Option<panes::PixelRect>,
    pub(in crate::app::frames) palette_rect: Option<panes::PixelRect>,
    pub(in crate::app::frames) blocks_rect: Option<panes::PixelRect>,
    pub(in crate::app::frames) settings_rect: Option<panes::PixelRect>,
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    fn ensure_sized(&mut self) {
        if self.view.is_sized() {
            return;
        }
        if let Some(window) = self.window.as_ref() {
            let size = window.inner_size();
            self.apply_size(size.width, size.height);
        }
    }

    /// Resuelve layout, sincroniza geometría/estado y refresca los
    /// snapshots dirty antes de abrir la superficie para pintar.
    pub(super) fn prepare_frame(&mut self) -> Option<FramePlan> {
        self.ensure_sized();
        let (width, height) = self.view.frame_size();
        if width == 0 || height == 0 {
            return None;
        }

        let chrome_layout = self.chrome_layout();
        let panes = self.active_panes();
        self.ensure_visible_focus(&panes);
        // La raíz del drawer sigue al `cwd` explícito del panel enfocado
        // (nueva generación al alternar tabs/paneles; lazy hasta activar).
        self.sync_drawer_root();
        let search_bar = self.search_bar(chrome_layout.workspace);
        let rename_bar = self.rename_bar(chrome_layout.workspace);
        let (drawer_rect, _) = drawer::drawer_rect_in_width(
            chrome_layout.workspace,
            self.drawer.open(),
            self.drawer.width_px(),
        );
        let palette_rect = if self.palette.is_open() {
            self.palette_rect()
        } else {
            None
        };
        let blocks_rect = self.blocks.is_open().then(|| self.blocks_rect()).flatten();
        let settings_rect = if self.settings.is_open() {
            self.settings_rect()
        } else {
            None
        };
        if let Some(rect) = drawer_rect {
            let layout = self.drawer.layout(
                rect,
                &self.typography.metrics,
                self.typography.scale_factor(),
            );
            self.drawer.set_list_rows(layout.list_rows);
        }

        if self.sync_pane_sizes(&panes) && self.search.is_open() && !self.search.query().is_empty()
        {
            self.update_search(None);
        }
        if self.shell_metadata {
            self.update_title();
        }

        // Un snapshot por panel dirty por frame (caché solo de la tab
        // activa).
        for pane in panes.iter().filter(|p| p.visible()) {
            self.refresh_snapshot(pane.session);
        }

        Some(FramePlan {
            width,
            height,
            chrome_layout,
            panes,
            search_bar,
            rename_bar,
            drawer_rect,
            palette_rect,
            blocks_rect,
            settings_rect,
        })
    }
}
