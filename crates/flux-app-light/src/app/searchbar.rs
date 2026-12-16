//! Búsqueda sobre histórico + pantalla viva: abrir/cerrar, teclado y
//! navegación; mantiene la posición alcanzada al buscar mientras la VT siga
//! teniendo historial.

use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn toggle_search(&mut self) {
        self.reset_input_context();
        self.drawer.unfocus();
        if self.search.is_open() {
            // Preserve the position reached by searching.
            self.search.close();
        } else {
            self.search.open();
        }
        self.reflow_grid();
        self.request_redraw();
    }

    pub(super) fn search_key(&mut self, key: &Key, state: ElementState) {
        if state != ElementState::Pressed {
            return;
        }
        if matches!(key, Key::Named(NamedKey::Escape)) {
            self.toggle_search();
            return;
        }
        if self.input.ime_preedit() {
            return;
        }
        let plain = !self
            .modifiers
            .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER);
        let changed = match key {
            Key::Named(NamedKey::Enter) => {
                self.update_search(Some(!self.modifiers.shift_key()));
                return;
            }
            Key::Named(NamedKey::Backspace) => self.search.backspace(),
            Key::Named(NamedKey::Space) if plain => self.search.push_str(" "),
            Key::Character(text) if plain => self.search.push_str(text),
            _ => false,
        };
        if changed {
            self.update_search(None);
        }
    }

    /// Search history + the live screen, not history + a viewport that may
    /// already be scrolled into the same history. Exited PTYs remain searchable.
    pub(super) fn update_search(&mut self, navigate_forward: Option<bool>) {
        let mut lines = Vec::new();
        let mut visible_rows = 0;
        let sid = self.tabs.visible();
        if let Some(proc) = sid.and_then(|sid| self.tabs.session(sid)) {
            proc.handle.scroll_to_bottom();
            if !self.search.query().is_empty() {
                let history = proc.handle.scrollback_snapshot(
                    self.config
                        .scrollback_lines
                        .min(crate::search::SEARCH_SCROLLBACK_LIMIT),
                );
                let visible = proc.handle.visible_snapshot();
                visible_rows = visible.rows.len();
                lines = history
                    .iter()
                    .chain(&visible.rows)
                    .map(|row| {
                        let mut line = String::new();
                        for cell in row {
                            if cell.wide_spacer || cell.leading_wide_spacer {
                                continue;
                            }
                            if cell.style.hidden {
                                line.push(' ');
                            } else {
                                line.push(cell.base);
                                if let Some(combining) = &cell.combining {
                                    line.extend(combining.iter().copied());
                                }
                            }
                        }
                        line.truncate(line.trim_end_matches(' ').len());
                        line
                    })
                    .collect();
            }
            if let Some(forward) = navigate_forward {
                self.search.refresh(&lines, visible_rows);
                if forward {
                    self.search.next();
                } else {
                    self.search.prev();
                }
            } else {
                self.search.recompute(&lines, visible_rows);
            }
            let offset = self.search.scroll_lines_from_bottom();
            if offset > 0 {
                proc.handle.scroll_display(offset as i32);
            }
        } else {
            self.search.recompute(&[], 0);
        }
        if let Some(sid) = sid {
            self.panels.mark_dirty(sid);
        }
        self.request_redraw();
    }
}
