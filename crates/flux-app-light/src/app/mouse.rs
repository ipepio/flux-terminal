//! Mouse reporting SGR/X10: botones, rueda y movimiento hacia la VT cuando
//! la aplicación pidió tracking. La captura pertenece a un botón y una
//! sesión; al soltar se usa la última celda válida del panel original.

use flux_workspace::SessionId;
use winit::event::{MouseButton, MouseScrollDelta};

use crate::{mouse, panes, selection};

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn mouse_tracking(&self, sid: SessionId) -> bool {
        self.tabs
            .session(sid)
            .is_some_and(|proc| proc.handle.mode().mouse_tracking)
    }

    fn mouse_mods(&self) -> mouse::MouseMods {
        mouse::MouseMods {
            shift: self.modifiers.shift_key(),
            alt: self.modifiers.alt_key(),
            ctrl: self.modifiers.control_key(),
        }
    }

    fn write_pty_bytes(&self, sid: SessionId, bytes: &[u8]) {
        if let Some(proc) = self.tabs.session(sid) {
            let _ = proc.handle.write_input(bytes);
        }
    }

    /// Reenvía un botón (izquierdo/medio/derecho) a la VT cuando la app pidió
    /// mouse reporting. La liberación corresponde al mismo botón y a la
    /// última celda válida del panel original, incluso si el puntero salió.
    pub(super) fn report_mouse_button(&mut self, button: MouseButton, pressed: bool) -> bool {
        let code = match button {
            MouseButton::Left => mouse::BTN_LEFT,
            MouseButton::Middle => mouse::BTN_MIDDLE,
            MouseButton::Right => mouse::BTN_RIGHT,
            _ => return false,
        };
        if !pressed {
            let Some((sid, down, cell)) = self.input.mouse.report_down() else {
                return false;
            };
            if down != code {
                return false;
            }
            self.input.mouse.clear_report_down();
            let Some(proc) = self.tabs.session(sid) else {
                return false;
            };
            let mode = proc.handle.mode();
            if !mode.mouse_tracking {
                return false;
            }
            let bytes = mouse::encode(
                mode.mouse_sgr,
                code,
                false,
                false,
                cell.col,
                cell.row,
                self.mouse_mods(),
            );
            self.write_pty_bytes(sid, &bytes);
            self.input.mouse.set_report_motion_cell(Some((sid, cell)));
            return true;
        }
        let Some((x, y)) = self.input.mouse.pointer() else {
            return false;
        };
        let (px, py) = (x.floor() as i32, y.floor() as i32);
        let panes = self.active_panes();
        let Some(pane) = panes::pane_at(&panes, x, y) else {
            return false;
        };
        if !pane.rect.contains(px, py) {
            return false;
        }
        let Some(proc) = self.tabs.session(pane.session) else {
            return false;
        };
        let mode = proc.handle.mode();
        if !mode.mouse_tracking {
            return false;
        }
        let Some(cell) = panes::cell_in_pane(pane, x, y, &self.typography.metrics) else {
            return false;
        };
        if !self.input.mouse.capture_press(pane.session, code, cell) {
            return false;
        }
        let bytes = mouse::encode(
            mode.mouse_sgr,
            code,
            true,
            false,
            cell.col,
            cell.row,
            self.mouse_mods(),
        );
        self.write_pty_bytes(pane.session, &bytes);
        true
    }

    pub(super) fn report_mouse_wheel(&mut self, sid: SessionId, delta: &MouseScrollDelta) -> bool {
        let Some(proc) = self.tabs.session(sid) else {
            return false;
        };
        let mode = proc.handle.mode();
        if !mode.mouse_tracking {
            return false;
        }
        let Some((x, y)) = self.input.mouse.pointer() else {
            return false;
        };
        let panes = self.active_panes();
        let Some(pane) = panes
            .into_iter()
            .find(|pane| pane.session == sid && pane.visible())
        else {
            return false;
        };
        if !pane.rect.contains(x.floor() as i32, y.floor() as i32) {
            return false;
        }
        let cell = panes::cell_in_pane(&pane, x, y, &self.typography.metrics)
            .unwrap_or(selection::Position { row: 0, col: 0 });
        let delta_lines: f32 = match delta {
            MouseScrollDelta::LineDelta(_, y) => *y,
            MouseScrollDelta::PixelDelta(pos) => {
                (pos.y / self.typography.metrics.cell_height.max(1.0) as f64) as f32
            }
        };
        let steps = self.input.mouse.report_wheel_steps(sid, delta_lines);
        if steps == 0 {
            return true;
        }
        let (button, count) = if steps > 0 {
            (mouse::BTN_WHEEL_UP, steps)
        } else {
            (mouse::BTN_WHEEL_DOWN, -steps)
        };
        let mods = self.mouse_mods();
        for _ in 0..count.clamp(1, 16) {
            let bytes = mouse::encode(
                mode.mouse_sgr,
                button,
                true,
                false,
                cell.col,
                cell.row,
                mods,
            );
            self.write_pty_bytes(sid, &bytes);
        }
        true
    }

    pub(super) fn report_mouse_motion(&mut self) -> bool {
        let Some((x, y)) = self.input.mouse.pointer() else {
            return false;
        };
        let panes = self.active_panes();
        let Some(pane) = panes::pane_at(&panes, x, y).copied() else {
            return false;
        };
        if !pane.rect.contains(x.floor() as i32, y.floor() as i32) {
            return false;
        }
        let Some(proc) = self.tabs.session(pane.session) else {
            return false;
        };
        let mode = proc.handle.mode();
        if !mode.mouse_tracking {
            return false;
        }
        let Some(cell) = panes::cell_in_pane(&pane, x, y, &self.typography.metrics) else {
            return false;
        };
        let (button, down) = if let Some((down_sid, code)) = self.input.mouse.captured_down() {
            if down_sid != pane.session {
                return false;
            }
            // Pi recalcula el extremo de la selección al soltar. Incluso en
            // modo 1000 (sin reportes de movimiento) importa dónde terminó.
            self.input.mouse.update_captured_cell(cell);
            if !mode.mouse_drag && !mode.mouse_motion {
                return false;
            }
            (code, true)
        } else if mode.mouse_motion && !self.modifiers.shift_key() {
            (mouse::BTN_NONE, false)
        } else {
            return false;
        };
        if self.input.mouse.report_motion_cell() == Some((pane.session, cell)) {
            return down;
        }
        let bytes = mouse::encode(
            mode.mouse_sgr,
            button,
            true,
            true,
            cell.col,
            cell.row,
            self.mouse_mods(),
        );
        self.write_pty_bytes(pane.session, &bytes);
        self.input
            .mouse
            .set_report_motion_cell(Some((pane.session, cell)));
        down
    }

    /// Modo 1007: rueda en pantalla alternativa como flechas de cursor.
    pub(super) fn report_alternate_scroll(
        &mut self,
        sid: SessionId,
        delta: &MouseScrollDelta,
        app_cursor: bool,
    ) {
        let delta_lines: f32 = match delta {
            MouseScrollDelta::LineDelta(_, y) => *y,
            MouseScrollDelta::PixelDelta(pos) => {
                (pos.y / self.typography.metrics.cell_height.max(1.0) as f64) as f32
            }
        };
        let steps = self.input.mouse.report_wheel_steps(sid, delta_lines);
        if steps == 0 {
            return;
        }
        let (final_byte, count) = if steps > 0 {
            (b'A', steps)
        } else {
            (b'B', -steps)
        };
        let sequence = if app_cursor {
            vec![0x1b, b'O', final_byte]
        } else {
            vec![0x1b, b'[', final_byte]
        };
        for _ in 0..count.clamp(1, 16) {
            self.write_pty_bytes(sid, &sequence);
        }
    }
}
