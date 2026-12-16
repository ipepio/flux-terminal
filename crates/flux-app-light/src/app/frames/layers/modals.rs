//! Capa de modales y overlays: cajón, búsqueda, renombrado, bloques,
//! compositor del agente, paleta, ajustes y toast.

use std::time::Instant;

use flux_terminal::ShellSnapshot;

use crate::blocks::BlocksOverlay;
use crate::chrome::{self, Toast};
use crate::drawer::Drawer;
use crate::palette::PaletteState;
use crate::panes::PixelRect;
use crate::search::SearchState;
use crate::settings::SettingsState;
use crate::theme::Theme;
use crate::{blocks, drawer, palette, search, settings};

#[cfg(feature = "agent-ui")]
use crate::composer::{self, Composer};

use super::super::present::Canvas;
use crate::app::state::Typography;

pub(in crate::app::frames) fn render_drawer(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    typography: &mut Typography,
    rect: PixelRect,
    drawer: &Drawer,
) {
    drawer::render(
        canvas.pixels,
        canvas.width,
        canvas.height,
        rect,
        drawer,
        &typography.metrics,
        typography.scale_factor(),
        &mut typography.font_system,
        &mut typography.swash_cache,
        &mut typography.buffer,
        theme,
    );
}

/// Estado y geometría de los overlays que se pintan sobre el chrome.
pub(in crate::app::frames) struct Scene<'a> {
    pub(in crate::app::frames) search: &'a SearchState,
    pub(in crate::app::frames) search_bar: Option<PixelRect>,
    pub(in crate::app::frames) rename_bar: Option<PixelRect>,
    pub(in crate::app::frames) rename: Option<&'a str>,
    pub(in crate::app::frames) blocks: &'a BlocksOverlay,
    pub(in crate::app::frames) blocks_rect: Option<PixelRect>,
    pub(in crate::app::frames) shell_metadata: bool,
    pub(in crate::app::frames) shell: Option<&'a ShellSnapshot>,
    #[cfg(feature = "agent-ui")]
    pub(in crate::app::frames) composer: &'a mut Composer,
    pub(in crate::app::frames) palette: &'a PaletteState,
    pub(in crate::app::frames) palette_rect: Option<PixelRect>,
    pub(in crate::app::frames) settings: &'a SettingsState,
    pub(in crate::app::frames) settings_rect: Option<PixelRect>,
    pub(in crate::app::frames) layout: &'a chrome::ChromeLayout,
    pub(in crate::app::frames) toast: Option<&'a Toast>,
}

/// Pinta el grupo de overlays en el orden de apilado del frame.
pub(in crate::app::frames) fn render(
    canvas: &mut Canvas<'_>,
    typography: &mut Typography,
    theme: &Theme,
    scene: Scene<'_>,
) {
    if let Some(bar) = scene.search_bar {
        let mut painter = canvas.painter(theme, typography);
        search::render(&mut painter, bar, scene.search);
    }
    if let (Some(bar), Some(value)) = (scene.rename_bar, scene.rename) {
        let mut painter = canvas.painter(theme, typography);
        chrome::render_inline_prompt(&mut painter, bar, "Rename tab:", value, "Enter · Esc");
    }
    if let Some(rect) = scene.blocks_rect {
        let mut painter = canvas.painter(theme, typography);
        blocks::render(
            &mut painter,
            rect,
            scene.blocks,
            scene.shell_metadata,
            scene.shell,
        );
    }
    #[cfg(feature = "agent-ui")]
    render_composer_overlay(
        canvas,
        typography,
        theme,
        &mut *scene.composer,
        scene.layout.workspace,
    );
    if let Some(rect) = scene.palette_rect {
        let mut painter = canvas.painter(theme, typography);
        palette::render(&mut painter, rect, scene.palette);
    }
    if let Some(rect) = scene.settings_rect {
        let mut painter = canvas.painter(theme, typography);
        settings::render(&mut painter, rect, scene.settings);
    }
    // Toast flotante (último: queda por encima de todas las bandas).
    let Some(toast) = scene.toast else { return };
    if !toast.active(Instant::now()) {
        return;
    }
    let bottom = scene
        .layout
        .statusbar
        .map_or(scene.layout.workspace.y1, |bar| bar.y0);
    let text_width =
        (toast.message.chars().count() as f32 * typography.metrics.cell_width).ceil() as i32;
    if let Some(rect) = chrome::toast_rect(
        canvas.width as i32,
        canvas.height as i32,
        bottom,
        text_width,
    ) {
        let mut painter = canvas.painter(theme, typography);
        chrome::render_toast(&mut painter, rect, &toast.message);
    }
}

#[cfg(feature = "agent-ui")]
fn render_composer_overlay(
    canvas: &mut Canvas<'_>,
    typography: &mut Typography,
    theme: &Theme,
    composer: &mut Composer,
    workspace: PixelRect,
) {
    if composer.phase() == composer::Phase::Closed {
        return;
    }
    let row_h = typography.metrics.cell_height.max(1.0) as i32;
    let rect = composer::composer_rect_in(workspace, composer.phase(), row_h);
    // Siempre se mide el viewport real (aunque `rect` sea None): la
    // aprobación depende del ajuste medido, no de un valor fijo.
    composer.update_viewport(rect, &typography.metrics);
    if let Some(rect) = rect {
        composer::render(
            canvas.pixels,
            canvas.width,
            canvas.height,
            rect,
            composer,
            &typography.metrics,
            &mut typography.font_system,
            &mut typography.swash_cache,
            &mut typography.buffer,
            theme,
        );
    }
}
