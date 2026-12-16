//! Geometría compartida entre pintado y resolución de clics: layout del
//! chrome, área de paneles, rejilla del workspace y rectángulos de overlays.

use std::num::NonZeroU32;

use crate::{blocks, chrome, drawer, palette, panes, renderer, settings};

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn chrome_layout(&self) -> chrome::ChromeLayout {
        chrome::compute_layout_with(
            self.view.width(),
            self.view.height(),
            self.typography.scale_factor(),
            &self.typography.metrics,
            &self.config.ui,
        )
    }

    /// Confirma tamaño y escala juntos; si ninguno cambia no hay reflow.
    pub(super) fn apply_size(&mut self, width: u32, height: u32) {
        let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            return;
        };
        let size_changed = self.view.needs_frame_size(width, height);
        let scale = self.view.take_pending_scale(self.typography.scale_factor());
        if !size_changed && scale.is_none() {
            return;
        }
        if let Some(scale) = scale {
            self.apply_scale(scale);
        }
        if size_changed && let Some(surface) = self.surface.as_mut() {
            surface.resize(w, h).expect("resize de la superficie");
        }
        self.view.commit_frame_size(width, height);
        self.reset_input_context();
        self.reflow_grid();
    }

    pub(super) fn search_bar(&self, workspace: panes::PixelRect) -> Option<panes::PixelRect> {
        if !self.search.is_open() {
            return None;
        }
        let row_h = self.typography.metrics.cell_height.max(1.0) as i32;
        crate::search::bar_rect(workspace, row_h).filter(|bar| bar.y0 - workspace.y0 >= row_h)
    }

    pub(super) fn rename_bar(&self, workspace: panes::PixelRect) -> Option<panes::PixelRect> {
        self.renaming_tab.as_ref()?;
        let row_h = self.typography.metrics.cell_height.max(1.0).ceil() as i32;
        Some(panes::PixelRect {
            y1: workspace.y0.saturating_add(row_h).min(workspace.y1),
            ..workspace
        })
    }

    pub(super) fn content_rect(&self, mut workspace: panes::PixelRect) -> panes::PixelRect {
        if let Some(bar) = self.rename_bar(workspace) {
            workspace.y0 = bar.y1;
        }
        if let Some(bar) = self.search_bar(workspace) {
            workspace.y1 = bar.y0;
        }
        workspace
    }

    /// Área de tarjetas: el workspace con un margen exterior igual a
    /// `pane_gap` en los cuatro lados, recortado por el cajón abierto (el
    /// margen separa las tarjetas del borde del workspace y del cajón).
    pub(super) fn panel_area(&self, workspace: panes::PixelRect) -> panes::PixelRect {
        let gap = i32::from(self.config.ui.pane_gap);
        let (drawer_rect, _) =
            drawer::drawer_rect_in_width(workspace, self.drawer.open(), self.drawer.width_px());
        let x1 = match drawer_rect {
            Some(drawer) => (drawer.x0 - gap).max(workspace.x0 + gap),
            None => workspace.x1 - gap,
        };
        panes::PixelRect {
            x0: workspace.x0 + gap,
            y0: workspace.y0 + gap,
            x1: x1.min(workspace.x1),
            y1: workspace.y1 - gap,
        }
    }

    pub(super) fn workspace_grid(
        &self,
        workspace: panes::PixelRect,
    ) -> (panes::PixelRect, usize, usize) {
        let content = self.content_rect(self.panel_area(workspace));
        let width = (content.x1 - content.x0).max(0) as u32;
        let height = (content.y1 - content.y0).max(0) as u32;
        let (cols, rows) = renderer::grid_geometry(width, height, &self.typography.metrics);
        (content, cols, rows)
    }

    pub(super) fn reflow_grid(&mut self) {
        self.input.drag.set_dragging_split(None);
        let chrome_layout = self.chrome_layout();
        let (_, cols, rows) = self.workspace_grid(chrome_layout.workspace);
        if self.view.grid_changed(cols, rows) {
            // Geometría nueva: el contenido de todos los paneles de la tab
            // activa se relee en el próximo frame; el resize por panel lo
            // hace `sync_pane_sizes` (solo hojas visibles y tamaño nuevo).
            self.panels.mark_all_dirty(self.tabs.active_leaves());
        }
        self.ensure_visible_focus(&self.active_panes());
    }

    pub(super) fn blocks_rect(&self) -> Option<panes::PixelRect> {
        blocks::overlay_rect(
            self.view.width(),
            self.view.height(),
            self.typography.metrics.cell_height.max(1.0) as i32,
        )
    }

    pub(super) fn palette_rect(&self) -> Option<panes::PixelRect> {
        palette::overlay_rect(
            self.view.width(),
            self.view.height(),
            self.typography.metrics.cell_height.max(1.0) as i32,
        )
    }

    pub(super) fn settings_rect(&self) -> Option<panes::PixelRect> {
        settings::overlay_rect(
            self.view.width(),
            self.view.height(),
            self.typography.metrics.cell_height.max(1.0) as i32,
        )
    }

    /// Paneles de la tab activa en píxeles: el layout en celdas que entrega
    /// `Workspace` (fuente del layout) convertido por `panes`.
    pub(super) fn active_panes(&self) -> Vec<panes::Pane> {
        let Some(tab) = self.tabs.workspace().active_tab() else {
            return Vec::new();
        };
        let chrome_layout = self.chrome_layout();
        let (content, cols, rows) = self.workspace_grid(chrome_layout.workspace);
        let (w, h) = (cols as u32, rows as u32);
        let layout = if self.view.zoomed() {
            vec![(
                tab.focused_session(),
                flux_workspace::Rect { x: 0, y: 0, w, h },
            )]
        } else {
            tab.layout(w, h)
        };
        let mut panes = panes::panes_from_layout_in_rect(
            &layout,
            content.x0,
            content.y0,
            chrome_layout.pane_header_h,
            &self.typography.metrics,
        );
        panes::apply_spacing(
            &mut panes,
            &layout,
            w,
            h,
            self.config.padding,
            self.config.ui.pane_gap,
            &self.typography.metrics,
        );
        panes
    }

    pub(super) fn split_divider_at(
        &self,
        workspace: panes::PixelRect,
        x: i32,
        y: i32,
    ) -> Option<panes::PixelDivider> {
        if self.view.zoomed() || !workspace.contains(x, y) {
            return None;
        }
        let tab = self.tabs.workspace().active_tab()?;
        let (content, cols, rows) = self.workspace_grid(workspace);
        let dividers = tab.dividers(cols as u32, rows as u32);
        let dividers =
            panes::dividers_in_rect(&dividers, content.x0, content.y0, &self.typography.metrics);
        panes::divider_at(&dividers, x, y)
    }
}
