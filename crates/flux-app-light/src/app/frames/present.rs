//! Presentación del frame: abre la superficie, compone las capas y publica.

use flux_terminal::ShellSnapshot;

use crate::painter;
use crate::renderer;
use crate::theme::Theme;

use super::super::App;
use super::super::state::Typography;
use super::layers;
use super::prepare::FramePlan;
use crate::tabs::TabStore;

/// Superficie de píxeles con la construcción única de [`painter::Painter`].
pub(in crate::app::frames) struct Canvas<'a> {
    pub(in crate::app::frames) pixels: &'a mut [u32],
    pub(in crate::app::frames) width: u32,
    pub(in crate::app::frames) height: u32,
}

impl Canvas<'_> {
    pub(in crate::app::frames) fn painter<'a>(
        &'a mut self,
        theme: &'a Theme,
        typography: &'a mut Typography,
    ) -> painter::Painter<'a> {
        painter::Painter {
            theme,
            pixels: &mut *self.pixels,
            width: self.width,
            height: self.height,
            metrics: &typography.metrics,
            font_system: &mut typography.font_system,
            swash_cache: &mut typography.swash_cache,
            buffer: &mut typography.buffer,
        }
    }
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    fn shell_snapshot_for(
        shell_metadata: bool,
        tabs: &TabStore,
        plan: &FramePlan,
    ) -> Option<ShellSnapshot> {
        // Metadata OSC de la PTY enfocada, solo para pintar. La raíz del
        // drawer y las etiquetas siguen al cwd explícito del workspace.
        if !shell_metadata
            || !(plan.blocks_rect.is_some() || plan.chrome_layout.statusbar.is_some())
        {
            return None;
        }
        tabs.visible()
            .and_then(|sid| tabs.session(sid))
            .and_then(|proc| proc.handle.shell_snapshot())
    }

    /// Pinta el frame planificado: un panel por hoja visible de la tab
    /// activa, cada uno recortado a su rectángulo (canvas único con
    /// stride/clip, sin asignar uno por panel ni copiar por frame); el
    /// snapshot de cada panel solo se lee si está dirty y la caché es solo
    /// de la tab activa.
    pub(super) fn present_frame(&mut self, plan: FramePlan) {
        // El borrow de la superficie empieza sólo al pintar.
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let mut pixels = surface.buffer_mut().expect("buffer de píxeles");
        let theme = &self.config.theme;
        renderer::clear_surface(&mut pixels, theme.outer_bg);
        let shell = Self::shell_snapshot_for(self.shell_metadata, &self.tabs, &plan);
        let focused = self.tabs.visible();

        {
            let slice: &mut [u32] = &mut pixels;
            let mut canvas = Canvas {
                pixels: slice,
                width: plan.width,
                height: plan.height,
            };
            let panel_scene = layers::panels::Scene {
                panes: &plan.panes,
                tabs: &self.tabs,
                panels: &self.panels,
                selection: &self.input.selection,
                mouse: &self.input.mouse,
                config: &self.config,
                shell: &self.shell,
                focused,
            };
            layers::panels::render(&mut canvas, &mut self.typography, theme, &panel_scene);
            // Cajón derecho: texto literal bajo clip sobre el mismo canvas;
            // el preview nunca pasa por el parser de VT.
            if let Some(rect) = plan.drawer_rect {
                layers::modals::render_drawer(
                    &mut canvas,
                    theme,
                    &mut self.typography,
                    rect,
                    &self.drawer,
                );
            }
            let chrome_scene = layers::chrome::Scene {
                layout: &plan.chrome_layout,
                config: &self.config,
                tabs: &self.tabs,
                panes: &plan.panes,
                drawer: &self.drawer,
                view: &self.view,
                shell: shell.as_ref(),
            };
            layers::chrome::render(&mut canvas, &mut self.typography, theme, &chrome_scene);
            layers::modals::render(
                &mut canvas,
                &mut self.typography,
                theme,
                layers::modals::Scene {
                    search: &self.search,
                    search_bar: plan.search_bar,
                    rename_bar: plan.rename_bar,
                    rename: self.renaming_tab.as_deref(),
                    blocks: &self.blocks,
                    blocks_rect: plan.blocks_rect,
                    shell_metadata: self.shell_metadata,
                    shell: shell.as_ref(),
                    #[cfg(feature = "agent-ui")]
                    composer: &mut self.composer,
                    palette: &self.palette,
                    palette_rect: plan.palette_rect,
                    settings: &self.settings,
                    settings_rect: plan.settings_rect,
                    layout: &plan.chrome_layout,
                    toast: self.toast.as_ref(),
                },
            );
        }
        pixels.present().expect("present");
    }
}
