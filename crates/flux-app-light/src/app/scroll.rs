//! Scroll local del terminal: viewport sobre la VT, scrollback por teclado,
//! rueda con acumulación fraccional y barra de scroll. Con mouse tracking
//! pedido por la app, la rueda se reporta en lugar de desplazar.

use flux_workspace::SessionId;
use winit::event::MouseScrollDelta;

use crate::{input, panes};

use super::App;

/// Líneas de scroll por muesca de rueda (convención: 3 líneas, como el
/// desplazamiento habitual de terminales).
const SCROLL_LINES_PER_NOTCH: f32 = 3.0;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Desplaza una sesión a un offset absoluto de histórico y refresca la
    /// barra/estado dirty; invalida la selección del panel.
    pub(super) fn scroll_session_to(&mut self, sid: SessionId, target: usize, history: usize) {
        let current = self
            .input
            .mouse
            .scroll_extent(sid)
            .map_or(0, |extent| extent.0);
        let delta = target as i64 - current as i64;
        if delta != 0
            && let Some(proc) = self.tabs.session_mut(sid)
        {
            proc.handle
                .scroll_display(delta.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
        }
        self.input
            .mouse
            .set_scroll_extent(sid, (target.min(history), history));
        self.input.selection.invalidate_session(sid);
        self.panels.mark_dirty(sid);
        self.request_redraw();
    }

    /// Scrollback por teclado (solo pantalla normal y sin mouse reporting).
    pub(super) fn scrollback_key(&mut self, sid: SessionId, gesture: input::ScrollbackGesture) {
        let rows = self
            .active_panes()
            .into_iter()
            .find(|pane| pane.session == sid && pane.visible())
            .map_or(1, |pane| pane.rows.max(1));
        let page = (rows.saturating_sub(1)).max(1) as i32;
        let Some(proc) = self.tabs.session_mut(sid) else {
            return;
        };
        match gesture {
            input::ScrollbackGesture::PageUp => {
                proc.handle.scroll_display(page);
            }
            input::ScrollbackGesture::PageDown => {
                proc.handle.scroll_display(-page);
            }
            input::ScrollbackGesture::Top => {
                proc.handle.scroll_display(i32::MAX);
            }
            input::ScrollbackGesture::Bottom => {
                proc.handle.scroll_to_bottom();
            }
            input::ScrollbackGesture::LineUp => {
                proc.handle.scroll_display(1);
            }
            input::ScrollbackGesture::LineDown => {
                proc.handle.scroll_display(-1);
            }
        }
        let extent = proc.handle.scroll_info();
        self.input.mouse.set_scroll_extent(sid, extent);
        self.input.selection.invalidate_session(sid);
        self.panels.mark_dirty(sid);
        self.request_redraw();
    }

    /// Rueda de scroll en modo normal: desplaza el viewport sobre la VT,
    /// también tras `ChildExit` (revisar la salida final). Los deltas
    /// fraccionarios se acumulan. Con mouse tracking pedido por la app, no
    /// se simula reporting ni se desplaza (el evento se ignora).
    pub(super) fn scroll_wheel(&mut self, delta: &MouseScrollDelta) {
        let panes = self.active_panes();
        let target = match self.input.mouse.pointer() {
            Some((x, y)) => panes::pane_at(&panes, x, y).map(|p| p.session),
            None => self
                .tabs
                .visible()
                .filter(|sid| panes.iter().any(|p| p.session == *sid && p.visible())),
        };
        let Some(sid) = target else { return };
        // Shift+rueda desplaza el histórico local aunque la app pida mouse
        // reporting (misma convención que otras terminales).
        if self.mouse_tracking(sid) && !self.modifiers.shift_key() {
            let _ = self.report_mouse_wheel(sid, delta);
            return;
        }
        if !self.mouse_tracking(sid)
            && !self.modifiers.shift_key()
            && let Some(proc) = self.tabs.session(sid)
        {
            let mode = proc.handle.mode();
            if mode.alt_screen && mode.alternate_scroll {
                self.report_alternate_scroll(sid, delta, mode.app_cursor);
                return;
            }
        }
        let delta_lines: f32 = match delta {
            MouseScrollDelta::LineDelta(_, y) => *y * SCROLL_LINES_PER_NOTCH,
            MouseScrollDelta::PixelDelta(pos) => {
                let cell_h = self.typography.metrics.cell_height.max(1.0) as f64;
                (pos.y / cell_h) as f32
            }
        };
        let lines = self.input.mouse.wheel_steps(sid, delta_lines);
        if lines == 0 {
            return;
        }
        if let Some(proc) = self.tabs.session_mut(sid) {
            proc.handle.scroll_display(lines);
        }
        self.input.selection.invalidate_session(sid);
        self.panels.mark_dirty(sid);
        self.request_redraw();
    }
}
