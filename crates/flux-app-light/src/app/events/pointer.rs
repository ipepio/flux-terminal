//! Puntero: movimiento, arrastres, botones y clic derecho. Las coordenadas
//! son píxeles físicos y se resuelven con la misma geometría que usa el
//! pintado (`active_panes`, `chrome_layout`, `drawer_rect_in_width`).
//!
//! Arreglo identificable: con un modal abierto (incluido el compositor
//! `agent-ui`) el movimiento y los botones no se entregan a la PTY; y el
//! clic derecho plano solo pide pegado dentro de una celda válida del panel
//! enfocado (nunca en chrome, otro panel o el cajón).

use std::time::Instant;

use flux_workspace::{Direction, SessionId};
use winit::event::{ElementState, MouseButton};
use winit::event_loop::ActiveEventLoop;

use super::InputOwner;
use crate::app::{App, DOUBLE_CLICK};
use crate::palette::Command;
use crate::renderer::CellMetrics;
use crate::{blocks, chrome, clipboard, drawer, panes, scrollbar, settings};

#[cfg(feature = "agent-ui")]
use crate::composer;

/// Acción del botón derecho presionado. Con Shift se mantiene el reenvío a
/// la TUI que capture el ratón; sin Shift solo se pega en una celda válida
/// del panel enfocado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightPress {
    Paste,
    Report,
}

fn right_press_action(shift: bool, valid_focused_cell: bool) -> Option<RightPress> {
    if shift {
        Some(RightPress::Report)
    } else if valid_focused_cell {
        Some(RightPress::Paste)
    } else {
        None
    }
}

/// ¿El puntero está dentro de una celda válida del panel enfocado, fuera
/// del cajón? Usa el mismo hit-test que la selección y el mouse reporting.
fn right_click_paste_target(
    pointer: Option<(f64, f64)>,
    focused: Option<SessionId>,
    panes: &[panes::Pane],
    drawer_rect: Option<panes::PixelRect>,
    metrics: &CellMetrics,
) -> bool {
    let Some((x, y)) = pointer else {
        return false;
    };
    let (px, py) = (x.floor() as i32, y.floor() as i32);
    if drawer_rect
        .is_some_and(|rect| rect.contains(px, py) || drawer::resize_handle_contains(rect, px, py))
    {
        return false;
    }
    let Some(focused) = focused else {
        return false;
    };
    let Some(pane) = panes::pane_at(panes, x, y) else {
        return false;
    };
    if pane.session != focused || !pane.rect.contains(px, py) {
        return false;
    }
    panes::cell_in_pane(pane, x, y, metrics).is_some()
}

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn on_cursor_moved(&mut self, x: f64, y: f64) {
        self.input.mouse.set_pointer(Some((x, y)));
        match self.input_state().owner() {
            InputOwner::Palette => {
                self.palette_hover(x, y);
                return;
            }
            owner if owner.blocks_pointer_modal() => return,
            _ => {}
        }
        // Arrastres activos: cada uno consume el movimiento y no hay hover
        // reportado a la PTY.
        if self.drag_drawer(x) || self.drag_split(x, y) || self.drag_scrollbar(y) {
            return;
        }
        // Arrastre de selección: el foco sigue al puntero dentro del panel
        // de la selección; fuera del panel el foco queda congelado.
        self.drag_selection(x, y);
        if !self.input.selection.is_dragging() {
            self.report_mouse_motion();
        }
    }

    pub(super) fn on_mouse_input(
        &mut self,
        event_loop: &ActiveEventLoop,
        state: ElementState,
        button: MouseButton,
    ) {
        #[cfg(target_os = "macos")]
        if state.is_pressed()
            && (button != MouseButton::Left
                || self.input_state().owner().blocks_pointer_modal()
                || self.renaming_tab.is_some())
        {
            self.titlebar = Default::default();
        }
        if button != MouseButton::Left {
            self.other_button(state, button);
            return;
        }
        match state {
            ElementState::Pressed => self.left_press(event_loop),
            ElementState::Released => self.left_release(),
        }
    }

    fn palette_hover(&mut self, x: f64, y: f64) {
        let (px, py) = (x.floor() as i32, y.floor() as i32);
        if let Some(rect) = self.palette_rect()
            && rect.contains(px, py)
            && let Some(row) = self.palette.row_at(rect, &self.typography.metrics, px, py)
            && self.palette.select_filtered(row)
        {
            self.request_redraw();
        }
    }

    fn drag_drawer(&mut self, x: f64) -> bool {
        if !self.input.drag.dragging_drawer() {
            return false;
        }
        if self
            .drawer
            .set_width_for_pointer(self.view.width(), x.floor() as i32)
        {
            self.reflow_grid();
            self.request_redraw();
        }
        true
    }

    fn drag_split(&mut self, x: f64, y: f64) -> bool {
        let Some(divider) = self.input.drag.dragging_split() else {
            return false;
        };
        let ratio = panes::ratio_for_pointer(&divider, x.floor() as i32, y.floor() as i32);
        if self.tabs.set_split_ratio(divider.split_id, ratio) {
            self.panels.mark_all_dirty(self.tabs.active_leaves());
            self.request_redraw();
        }
        true
    }

    fn drag_scrollbar(&mut self, y: f64) -> bool {
        let Some(sid) = self.input.mouse.scrollbar_drag() else {
            return false;
        };
        if let Some(pane) = self
            .active_panes()
            .into_iter()
            .find(|pane| pane.session == sid && pane.visible())
        {
            let extent = self.input.mouse.scroll_extent(sid).unwrap_or((0, 0));
            if let Some(target) =
                scrollbar::offset_at(pane.rect, extent.0, extent.1, pane.rows, y.floor() as i32)
            {
                self.scroll_session_to(sid, target, extent.1);
            }
        }
        true
    }

    fn drag_selection(&mut self, x: f64, y: f64) {
        let Some(sid) = self.input.selection.session() else {
            return;
        };
        if !self.input.selection.is_dragging() {
            return;
        }
        let panes = self.active_panes();
        let extended = if let Some(pane) = panes.iter().find(|p| p.session == sid && p.visible())
            && let Some(pos) = panes::cell_in_pane(pane, x, y, &self.typography.metrics)
        {
            self.input.selection.extend_to(pos)
        } else {
            false
        };
        if extended {
            // Repintado sin tocar `dirty` de contenido: el snapshot cacheado
            // se pinta con el nuevo resaltado.
            self.request_redraw();
        } else {
            self.input.selection.cancel_click();
        }
    }

    /// Pulsación izquierda: el propietario modal decide primero; si no,
    /// chrome, cajón, divisores y paneles en el mismo orden de siempre.
    fn left_press(&mut self, event_loop: &ActiveEventLoop) {
        let Some((x, y)) = self.input.mouse.pointer() else {
            return;
        };
        let (px, py) = (x.floor() as i32, y.floor() as i32);
        match self.input_state().owner() {
            InputOwner::Rename => return,
            InputOwner::Settings => {
                self.settings_press(px, py);
                return;
            }
            InputOwner::Palette => {
                self.palette_press(event_loop, px, py);
                return;
            }
            InputOwner::Composer => {
                #[cfg(feature = "agent-ui")]
                self.composer_press(px, py);
                return;
            }
            InputOwner::Blocks => {
                self.blocks_press(px, py);
                return;
            }
            InputOwner::Search | InputOwner::Drawer | InputOwner::Terminal => {}
        }
        let chrome_layout = self.chrome_layout();
        if self.chrome_press(event_loop, &chrome_layout, px, py) {
            return;
        }
        if self.search.is_open() {
            return;
        }
        if self.drawer_press(event_loop, chrome_layout.workspace, px, py) {
            return;
        }
        if let Some(divider) = self.split_divider_at(chrome_layout.workspace, px, py) {
            self.input.drag.set_dragging_split(Some(divider));
            self.reset_input_context();
            self.request_redraw();
            return;
        }
        self.pane_press(event_loop, x, y);
    }

    fn settings_press(&mut self, px: i32, py: i32) {
        let Some(rect) = self.settings_rect() else {
            self.close_settings();
            return;
        };
        if !rect.contains(px, py) {
            self.close_settings();
            return;
        }
        match self
            .settings
            .hit_test(rect, &self.typography.metrics, px, py)
        {
            Some(settings::SettingsHit::Close) | Some(settings::SettingsHit::Cancel) => {
                self.close_settings()
            }
            Some(settings::SettingsHit::Save) => self.settings_save(),
            Some(settings::SettingsHit::Section(section)) => {
                if self.settings.set_section(section) {
                    self.request_redraw();
                }
            }
            Some(settings::SettingsHit::Row(row)) => {
                self.settings.click_row(row);
                self.apply_settings_preview();
                self.request_redraw();
            }
            None => {}
        }
    }

    fn palette_press(&mut self, event_loop: &ActiveEventLoop, px: i32, py: i32) {
        if let Some(rect) = self.palette_rect()
            && rect.contains(px, py)
        {
            // Clic dentro de una fila: selecciona y ejecuta de inmediato;
            // fuera de filas, no hace nada.
            if let Some(row) = self.palette.row_at(rect, &self.typography.metrics, px, py) {
                self.palette.select_filtered(row);
                self.palette_activate(event_loop);
            }
            return;
        }
        // Clic fuera del modal: lo cierra.
        self.close_palette();
    }

    /// Clic sobre la banda del compositor: hit-testing puro de sus botones
    /// (mismos guards que los atajos de teclado). Fuera, en Preview, la
    /// pérdida de foco invalida la aprobación antes de consumir el clic.
    #[cfg(feature = "agent-ui")]
    fn composer_press(&mut self, px: i32, py: i32) {
        let chrome_layout = self.chrome_layout();
        let row_h = self.typography.metrics.cell_height.max(1.0) as i32;
        if let Some(rect) =
            composer::composer_rect_in(chrome_layout.workspace, self.composer.phase(), row_h)
            && rect.contains(px, py)
        {
            if let Some(hit) = self
                .composer
                .hit_test(rect, &self.typography.metrics, px, py)
            {
                self.composer_click(hit);
            }
            return;
        }
        if self.composer.phase() == composer::Phase::Preview && self.composer.focus_loss() {
            self.request_redraw();
        }
    }

    fn blocks_press(&mut self, px: i32, py: i32) {
        match self.blocks_rect() {
            // Clic dentro: sólo el botón Close actúa.
            Some(rect) if rect.contains(px, py) => {
                if blocks::hit_close(rect, &self.typography.metrics, px, py) {
                    self.toggle_blocks();
                }
            }
            // Clic fuera del modal: lo cierra.
            _ => self.toggle_blocks(),
        }
    }

    /// Chrome superior: tabbar (incluido doble clic de renombrado), crumbbar
    /// y barra de estado con su botón de cajón. Devuelve si consumió el clic.
    fn chrome_press(
        &mut self,
        event_loop: &ActiveEventLoop,
        layout: &chrome::ChromeLayout,
        px: i32,
        py: i32,
    ) -> bool {
        let count = self.tabs.workspace().tabs().len();
        let hit = layout.top_hit(count, px, py, self.config.ui.show_topbar);
        #[cfg(target_os = "macos")]
        if hit != Some(chrome::TabHit::Background) {
            self.titlebar = Default::default();
        }
        if let Some(hit) = hit {
            match hit {
                chrome::TabHit::Background =>
                {
                    #[cfg(target_os = "macos")]
                    if let Some(window) = &self.window {
                        self.tab_click = None;
                        self.titlebar.press(window);
                    }
                }
                chrome::TabHit::Select(index) => {
                    // Doble clic sobre la pestaña: renombrado en línea de
                    // la pestaña activa.
                    let now = Instant::now();
                    let double = self.tab_click.is_some_and(|(last, at)| {
                        last == index && now.duration_since(at) < DOUBLE_CLICK
                    });
                    self.tab_click = Some((index, now));
                    self.activate_tab_by_index(index);
                    if double {
                        self.begin_rename();
                    }
                }
                chrome::TabHit::Close(index) => {
                    if self.input.tab_close.allows(Instant::now(), px, py) {
                        self.close_tab_by_index(index, event_loop);
                    }
                }
                chrome::TabHit::NewTab => self.new_tab(),
                chrome::TabHit::CommandPalette => self.open_palette(),
                chrome::TabHit::Settings => self.open_settings(),
            }
            return true;
        }
        if layout.crumbbar.is_some_and(|bar| bar.contains(px, py)) {
            return true;
        }
        if let Some(bar) = layout.statusbar
            && bar.contains(px, py)
        {
            if chrome::drawer_button(bar).is_some_and(|r| r.contains(px, py)) {
                // El botón alterna visibilidad incluso tras Esc. El atajo de
                // teclado sí puede reenfocar el cajón sin cerrarlo.
                if self.drawer.open() {
                    self.drawer.focus_drawer();
                }
                self.run_command(Command::ToggleDrawer, event_loop);
            }
            return true;
        }
        false
    }

    /// Clic en el cajón: lo enfoca y activa la fila bajo el puntero
    /// (descenso/preview); un clic fuera lo desenfoca. Devuelve si consumió
    /// el clic en el cajón o su tirador.
    fn drawer_press(
        &mut self,
        event_loop: &ActiveEventLoop,
        workspace: panes::PixelRect,
        px: i32,
        py: i32,
    ) -> bool {
        let (drawer_rect, _) =
            drawer::drawer_rect_in_width(workspace, self.drawer.open(), self.drawer.width_px());
        if let Some(rect) = drawer_rect
            && drawer::resize_handle_contains(rect, px, py)
        {
            self.input.drag.set_dragging_drawer(true);
            self.reset_input_context();
            self.request_redraw();
            return true;
        }
        if let Some(rect) = drawer_rect
            && rect.contains(px, py)
        {
            if self.drawer.focus_drawer() {
                self.reset_input_context();
            }
            let layout = self.drawer.layout(
                rect,
                &self.typography.metrics,
                self.typography.scale_factor(),
            );
            if let Some(hit) = drawer::hit_at(&layout, &self.drawer, px, py) {
                match hit {
                    drawer::DrawerHit::Search => {
                        self.drawer.start_filter();
                    }
                    drawer::DrawerHit::Refresh => {
                        self.drawer.refresh();
                        self.drawer.pump(&mut self.drawer_tx);
                    }
                    drawer::DrawerHit::Close => {
                        self.run_command(Command::ToggleDrawer, event_loop);
                    }
                    drawer::DrawerHit::CopyPreview => {
                        // Copia acotada (≤64 KiB) del preview textual visible
                        // por el worker de clipboard existente.
                        if let Some(text) = self.drawer.preview_copy_text() {
                            self.send_clip(clipboard::ClipCmd::Copy(text));
                            self.show_toast("Copied file content");
                        }
                    }
                    drawer::DrawerHit::Row(row) => {
                        self.drawer.click_row(row);
                        self.drawer.pump(&mut self.drawer_tx);
                    }
                }
            }
            self.request_redraw();
            return true;
        }
        if self.drawer.unfocus() {
            self.reset_input_context();
            self.request_redraw();
        }
        false
    }

    /// Clic en un panel: barra de scroll, cabecera (foco + botones),
    /// mouse reporting a la TUI o inicio de selección local.
    fn pane_press(&mut self, event_loop: &ActiveEventLoop, x: f64, y: f64) {
        let panes = self.active_panes();
        let Some(pane) = panes::pane_at(&panes, x, y).copied() else {
            return;
        };
        let (px, py) = (x.floor() as i32, y.floor() as i32);
        let extent = self
            .input
            .mouse
            .scroll_extent(pane.session)
            .unwrap_or((0, 0));
        if scrollbar::hit(pane.rect, extent.0, extent.1, pane.rows, px, py) {
            self.input.mouse.set_scrollbar_drag(Some(pane.session));
            if let Some(target) = scrollbar::offset_at(pane.rect, extent.0, extent.1, pane.rows, py)
            {
                self.scroll_session_to(pane.session, target, extent.1);
            }
            self.request_redraw();
            return;
        }
        if let Some(header) = pane.header_rect
            && header.contains(px, py)
            && let Some(hit) = chrome::pane_header_hit(header, px, py)
        {
            if self.tabs.visible() != Some(pane.session)
                && self.tabs.focus_session(pane.session).is_ok()
            {
                self.reset_input_context();
            }
            match hit {
                chrome::PaneHeaderHit::SplitRight => self.split(Direction::Horizontal),
                chrome::PaneHeaderHit::SplitDown => self.split(Direction::Vertical),
                chrome::PaneHeaderHit::ClosePane => self.close_panel(event_loop),
            }
            return;
        }
        let already_focused = self.tabs.visible() == Some(pane.session);
        if !already_focused && self.tabs.focus_session(pane.session).is_ok() {
            self.reset_input_context();
        }
        let tracking = self.mouse_tracking(pane.session);
        let shift = self.modifiers.shift_key();
        if tracking && !shift {
            if pane.rect.contains(px, py) {
                let _ = self.report_mouse_button(MouseButton::Left, true);
            }
            return;
        }
        if let Some(pos) = panes::cell_in_pane(&pane, x, y, &self.typography.metrics) {
            let cursor =
                if already_focused && self.modifiers.is_empty() && !self.input.ime_preedit() {
                    self.panels
                        .snapshot(pane.session)
                        .and_then(|snap| snap.cursor)
                } else {
                    None
                };
            self.input.selection.start(pane.session, pos, cursor);
        }
        self.request_redraw();
    }

    /// Soltar el botón izquierdo: termina arrastres y reporta la liberación
    /// al botón/sesión capturados; congela el texto seleccionado en el
    /// instante de soltar.
    fn left_release(&mut self) {
        self.input.drag.clear();
        self.input.mouse.set_scrollbar_drag(None);
        if self.input.mouse.report_down().is_some() {
            let _ = self.report_mouse_button(MouseButton::Left, false);
        }
        let Some((session, range)) = self.input.selection.finish_drag() else {
            return;
        };
        if let Some(sid) = session
            && self.place_cursor(sid, range.start)
        {
            self.input.selection.clear();
            self.request_redraw();
            return;
        }
        // Copiar/adjuntar no depende de repintados: el texto exacto queda
        // congelado aunque la TUI repinte bajo el resaltado.
        let text = session.and_then(|sid| self.panels.extract_selection(sid, &range));
        self.input.selection.set_frozen_text(text);
        // Repintado sin tocar `dirty` de contenido.
        self.request_redraw();
    }

    /// Solo al soltar: un arrastre nunca emite teclas, ni si vuelve al origen.
    fn place_cursor(&self, sid: SessionId, target: crate::selection::Position) -> bool {
        let Some(cursor) = self.input.selection.click_cursor() else {
            return false;
        };
        if !self.modifiers.is_empty()
            || self.input.ime_preedit()
            || !self.view.focused()
            || self.focused_input() != Some(sid)
            || self.panels.needs_refresh(sid)
        {
            return false;
        }
        let Some((x, y)) = self.input.mouse.pointer() else {
            return false;
        };
        let panes = self.active_panes();
        let Some(pane) = panes::pane_at(&panes, x, y).filter(|p| p.session == sid) else {
            return false;
        };
        if panes::cell_in_pane(pane, x, y, &self.typography.metrics) != Some(target) {
            return false;
        }
        let Some(snap) = self.panels.snapshot(sid) else {
            return false;
        };
        let Some(proc) = self.tabs.session(sid) else {
            return false;
        };
        if snap.cursor != Some(cursor)
            || proc.handle.mode() != snap.mode
            || proc.handle.scroll_info().0 != 0
        {
            return false;
        }
        let Some(steps) = crate::selection::cursor_steps(snap, target) else {
            return false;
        };
        if steps == 0 {
            return true;
        }
        let key =
            crate::input::cursor_bytes(if steps < 0 { b'D' } else { b'C' }, snap.mode.app_cursor);
        proc.handle
            .write_input(&key.repeat(steps.unsigned_abs()))
            .is_ok()
    }

    /// Botones distintos del izquierdo: nunca atraviesan un modal; el clic
    /// derecho plano pega solo en una celda válida del panel enfocado y con
    /// Shift se reenvía a la TUI que capture el ratón.
    fn other_button(&mut self, state: ElementState, button: MouseButton) {
        if self.input_state().owner().blocks_pointer_modal() {
            return;
        }
        if state == ElementState::Released {
            self.report_mouse_button(button, false);
            return;
        }
        if button == MouseButton::Right {
            let shift = self.modifiers.shift_key();
            let valid = !shift && self.right_click_pastes();
            match right_press_action(shift, valid) {
                Some(RightPress::Paste) => self.request_paste(),
                Some(RightPress::Report) => {
                    self.report_mouse_button(button, true);
                }
                None => {}
            }
            return;
        }
        self.report_mouse_button(button, true);
    }

    fn right_click_pastes(&self) -> bool {
        let chrome_layout = self.chrome_layout();
        let (drawer_rect, _) = drawer::drawer_rect_in_width(
            chrome_layout.workspace,
            self.drawer.open(),
            self.drawer.width_px(),
        );
        let panes = self.active_panes();
        right_click_paste_target(
            self.input.mouse.pointer(),
            self.tabs.visible(),
            &panes,
            drawer_rect,
            &self.typography.metrics,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flux_workspace::Workspace;
    use std::path::PathBuf;

    fn metrics() -> CellMetrics {
        CellMetrics {
            cell_width: 10.0,
            cell_height: 18.0,
        }
    }

    fn sessions() -> (SessionId, SessionId) {
        let mut ws = Workspace::new();
        ws.create_tab(PathBuf::from("/tmp")).unwrap();
        let left = ws.focused_session().unwrap();
        let right = ws.split_focused(Direction::Horizontal).unwrap();
        (left, right)
    }

    fn pane(session: SessionId, rect: panes::PixelRect, cols: usize, rows: usize) -> panes::Pane {
        panes::Pane {
            session,
            outer_rect: rect,
            header_rect: None,
            rect,
            cols,
            rows,
        }
    }

    fn scene() -> (SessionId, [panes::Pane; 2]) {
        let (left, right) = sessions();
        let left_pane = panes::Pane {
            session: left,
            outer_rect: panes::PixelRect {
                x0: 0,
                y0: 0,
                x1: 100,
                y1: 100,
            },
            header_rect: Some(panes::PixelRect {
                x0: 0,
                y0: 0,
                x1: 100,
                y1: 10,
            }),
            rect: panes::PixelRect {
                x0: 0,
                y0: 18,
                x1: 100,
                y1: 100,
            },
            cols: 10,
            rows: 4,
        };
        let right_pane = pane(
            right,
            panes::PixelRect {
                x0: 100,
                y0: 0,
                x1: 200,
                y1: 100,
            },
            10,
            5,
        );
        (left, [left_pane, right_pane])
    }

    #[test]
    fn clic_derecho_plano_solo_en_celda_valida_del_panel_enfocado() {
        let (left, panes) = scene();
        let m = metrics();
        // Celda válida del panel enfocado.
        assert!(right_click_paste_target(
            Some((5.0, 20.0)),
            Some(left),
            &panes,
            None,
            &m
        ));
        // Cabecera del panel (chrome del panel, fuera de la rejilla).
        assert!(!right_click_paste_target(
            Some((5.0, 5.0)),
            Some(left),
            &panes,
            None,
            &m
        ));
        // Chrome superior / fuera de cualquier panel.
        assert!(!right_click_paste_target(
            Some((5.0, -1.0)),
            Some(left),
            &panes,
            None,
            &m
        ));
        // Otro panel distinto del enfocado.
        assert!(!right_click_paste_target(
            Some((105.0, 20.0)),
            Some(left),
            &panes,
            None,
            &m
        ));
        // Cajón superpuesto o su tirador: aunque el punto caiga en la
        // rejilla enfocada, no se pega.
        let drawer_rect = Some(panes::PixelRect {
            x0: 50,
            y0: 0,
            x1: 100,
            y1: 100,
        });
        assert!(right_click_paste_target(
            Some((5.0, 20.0)),
            Some(left),
            &panes,
            drawer_rect,
            &m
        ));
        assert!(!right_click_paste_target(
            Some((55.0, 20.0)),
            Some(left),
            &panes,
            drawer_rect,
            &m
        ));
        assert!(!right_click_paste_target(
            Some((48.0, 20.0)),
            Some(left),
            &panes,
            drawer_rect,
            &m
        ));
    }

    #[test]
    fn clic_derecho_plano_rechaza_fuera_de_rejilla_sin_foco_o_panel_oculto() {
        let (left, panes) = scene();
        let m = metrics();
        // Sin foco o sin puntero no hay pegado.
        assert!(!right_click_paste_target(
            Some((5.0, 20.0)),
            None,
            &panes,
            None,
            &m
        ));
        assert!(!right_click_paste_target(
            None,
            Some(left),
            &panes,
            None,
            &m
        ));
        // Panel enfocado más estrecho que su rect: fuera de las columnas
        // reales no hay celda válida.
        let narrow = pane(
            left,
            panes::PixelRect {
                x0: 0,
                y0: 18,
                x1: 100,
                y1: 100,
            },
            5,
            4,
        );
        assert!(right_click_paste_target(
            Some((45.0, 20.0)),
            Some(left),
            &[narrow],
            None,
            &m
        ));
        assert!(!right_click_paste_target(
            Some((95.0, 20.0)),
            Some(left),
            &[narrow],
            None,
            &m
        ));
        // Panel demasiado pequeño no es visible ni hit-testeable.
        let hidden = pane(
            left,
            panes::PixelRect {
                x0: 0,
                y0: 0,
                x1: 100,
                y1: 100,
            },
            1,
            1,
        );
        assert!(!right_click_paste_target(
            Some((5.0, 20.0)),
            Some(left),
            &[hidden],
            None,
            &m
        ));
    }

    #[test]
    fn shift_clic_derecho_sigue_reportando_y_plano_fuera_no_pide_paste() {
        assert_eq!(right_press_action(true, false), Some(RightPress::Report));
        assert_eq!(right_press_action(true, true), Some(RightPress::Report));
        assert_eq!(right_press_action(false, true), Some(RightPress::Paste));
        assert_eq!(right_press_action(false, false), None);
    }
}
