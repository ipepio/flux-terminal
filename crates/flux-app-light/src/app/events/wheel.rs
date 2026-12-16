//! Rueda: cada modal consume su propio desplazamiento; con el compositor
//! abierto la rueda no desplaza ni reporta a la PTY. En el resto manda la
//! geometría del cajón y, fuera de él, el scroll del terminal.

use winit::event::MouseScrollDelta;

use super::InputOwner;
use crate::app::App;
use crate::{blocks, drawer};

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn on_mouse_wheel(&mut self, delta: &MouseScrollDelta) {
        match self.input_state().owner() {
            InputOwner::Settings => {
                self.wheel_settings(delta);
                return;
            }
            InputOwner::Palette => {
                self.wheel_palette(delta);
                return;
            }
            InputOwner::Blocks => {
                self.wheel_blocks(delta);
                return;
            }
            // Modal abierto: la rueda no se entrega a la PTY ni al cajón.
            InputOwner::Composer => return,
            InputOwner::Rename | InputOwner::Search => return,
            InputOwner::Drawer | InputOwner::Terminal => {}
        }
        if self.input.drag.dragging_drawer() {
            return;
        }
        // Rueda sobre el cajón: scroll de la lista o del preview; fuera,
        // scroll del terminal.
        if self.wheel_drawer(delta) {
            return;
        }
        self.scroll_wheel(delta);
    }

    fn wheel_settings(&mut self, delta: &MouseScrollDelta) {
        let steps = match delta {
            MouseScrollDelta::LineDelta(_, y) => y.round() as isize,
            MouseScrollDelta::PixelDelta(pos) => {
                (pos.y / self.typography.metrics.cell_height.max(1.0) as f64).round() as isize
            }
        };
        if steps != 0 && self.settings.move_row(-steps) {
            self.request_redraw();
        }
    }

    fn wheel_palette(&mut self, delta: &MouseScrollDelta) {
        if let Some(rect) = self.palette_rect()
            && let Some((x, y)) = self.input.mouse.pointer()
            && rect.contains(x.floor() as i32, y.floor() as i32)
        {
            let row_h = self.typography.metrics.cell_height.max(1.0) as i32;
            let rows = match delta {
                MouseScrollDelta::LineDelta(_, y) => -(*y as i32),
                MouseScrollDelta::PixelDelta(pos) => -(pos.y as i32) / row_h.max(1),
            };
            if rows != 0 {
                for _ in 0..rows.abs().max(1) {
                    if rows > 0 {
                        self.palette.move_down();
                    } else {
                        self.palette.move_up();
                    }
                }
                self.request_redraw();
            }
        }
    }

    fn wheel_blocks(&mut self, delta: &MouseScrollDelta) {
        if let Some((x, y)) = self.input.mouse.pointer()
            && let Some(rect) = self.blocks_rect()
            && rect.contains(x.floor() as i32, y.floor() as i32)
        {
            let row_h = self.typography.metrics.cell_height.max(1.0) as i32;
            let rows = match delta {
                MouseScrollDelta::LineDelta(_, y) => -(*y as i32),
                MouseScrollDelta::PixelDelta(pos) => -(pos.y as i32) / row_h.max(1),
            };
            if rows != 0 {
                let total = if self.shell_metadata {
                    self.tabs
                        .visible()
                        .and_then(|sid| self.tabs.session(sid))
                        .and_then(|proc| proc.handle.shell_snapshot())
                        .map_or(0, |snap| snap.recent.len())
                } else {
                    0
                };
                let visible = blocks::visible_rows(rect, row_h);
                for _ in 0..rows.abs().max(1) {
                    if rows > 0 {
                        self.blocks.scroll_down(total, visible);
                    } else {
                        self.blocks.scroll_up();
                    }
                }
                self.request_redraw();
            }
        }
    }

    /// Devuelve `true` si el puntero está sobre el cajón y la rueda se
    /// consumió en su lista o preview.
    fn wheel_drawer(&mut self, delta: &MouseScrollDelta) -> bool {
        let Some((x, y)) = self.input.mouse.pointer() else {
            return false;
        };
        let chrome_layout = self.chrome_layout();
        let (Some(rect), _) = drawer::drawer_rect_in_width(
            chrome_layout.workspace,
            self.drawer.open(),
            self.drawer.width_px(),
        ) else {
            return false;
        };
        if !rect.contains(x.floor() as i32, y.floor() as i32) {
            return false;
        }
        let row_h = self.typography.metrics.cell_height.max(1.0) as i32;
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => -(*y as i32),
            MouseScrollDelta::PixelDelta(pos) => -(pos.y as i32) / row_h,
        };
        let layout = self.drawer.layout(
            rect,
            &self.typography.metrics,
            self.typography.scale_factor(),
        );
        if (y as i32) < layout.list.y1 {
            self.drawer.scroll_rows(lines);
        } else {
            self.drawer.scroll_preview(lines);
        }
        self.request_redraw();
        true
    }
}
