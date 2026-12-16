//! Paneles y pestañas: split/cierre/foco, resync de geometría por panel,
//! refresco de snapshots, zoom y renombrado en línea.

use std::collections::HashSet;

use flux_workspace::{Direction, SessionId};
use winit::event::ElementState;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::panes;

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Resize solo de hojas visibles y solo de tamaño nuevo (geometría por
    /// sesión); la geometría de sesiones fuera de la tab activa se poda.
    pub(super) fn sync_pane_sizes(&mut self, panes: &[panes::Pane]) -> bool {
        let mut focused_resized = false;
        let keep: HashSet<SessionId> = panes.iter().map(|p| p.session).collect();
        self.panels.retain_visible(&keep, self.view.zoomed());
        self.input.mouse.retain_scroll_extents(&keep);
        for (sid, cols, rows) in self.panels.resize_plan(panes) {
            focused_resized |= self.tabs.visible() == Some(sid);
            if let Some(proc) = self.tabs.session_mut(sid) {
                proc.handle.resize(cols, rows);
            }
            self.panels.record_geometry(sid, cols, rows);
            self.input.selection.invalidate_session(sid);
            self.panels.mark_dirty(sid);
        }
        focused_resized
    }

    /// Un snapshot por panel dirty por frame: se lee del handle de la sesión
    /// y se cachea (solo la tab activa); `mouse_tracking` sigue al panel
    /// enfocado.
    pub(super) fn refresh_snapshot(&mut self, sid: SessionId) {
        if !self.panels.needs_refresh(sid) {
            return;
        }
        let read = self
            .tabs
            .session(sid)
            .map(|proc| proc.handle.visible_snapshot());
        if let Some(snapshot) = read {
            self.panels.store_snapshot(sid, snapshot);
        }
        if let Some(proc) = self.tabs.session(sid) {
            self.input
                .mouse
                .set_scroll_extent(sid, proc.handle.scroll_info());
        }
        self.panels.clear_dirty(sid);
    }

    /// Split de la hoja enfocada: el panel nuevo recibe su propia PTY y el
    /// foco; un fallo de spawn revierte topología y foco (sin estado
    /// fantasma).
    pub(super) fn split(&mut self, direction: Direction) {
        match self
            .tabs
            .split_focused(direction, &self.shell, &self.tab_notify)
        {
            Ok(sid) => {
                self.view.set_zoomed(false);
                self.input.drag.set_dragging_split(None);
                // Cambio de topología y de foco: la selección y el nonce de
                // pegado se invalidan (política explícita).
                self.reset_input_context();
                self.apply_terminal_palette();
                self.ensure_visible_focus(&self.active_panes());
                self.panels.mark_dirty(sid);
                self.request_redraw();
            }
            Err(err) => eprintln!("splits: fallo al crear el panel: {err}"),
        }
    }

    /// Ciclo de foco entre paneles visibles; el nonce de pegado se invalida
    /// al cambiar el foco.
    pub(super) fn cycle_panel(&mut self, forward: bool) {
        let visible: Vec<SessionId> = self
            .active_panes()
            .into_iter()
            .filter(|p| p.visible())
            .map(|p| p.session)
            .collect();
        let previous = self.tabs.visible();
        if self.tabs.cycle_focus(forward, &visible).is_some() && self.tabs.visible() != previous {
            self.reset_input_context();
            self.request_redraw();
        }
    }

    /// Cierra el panel enfocado: la rama colapsa al superviviente; si no
    /// queda tab, sale limpiamente.
    pub(super) fn close_panel(&mut self, event_loop: &ActiveEventLoop) {
        match self.tabs.close_focused() {
            Ok(()) => {
                if self.tabs.workspace().tabs().is_empty() {
                    self.tabs.shutdown_all();
                    event_loop.exit();
                    return;
                }
                self.on_visible_changed();
                self.update_title();
            }
            Err(err) => eprintln!("splits: fallo al cerrar el panel: {err:?}"),
        }
    }

    /// Pestaña nueva con el `cwd` explícito de arranque; un fallo no deja
    /// estado fantasma (reversión interna de `TabStore::new_tab`).
    pub(super) fn new_tab(&mut self) {
        if let Err(err) = self
            .tabs
            .new_tab(&self.startup_cwd, &self.shell, &self.tab_notify)
        {
            eprintln!("tabs: fallo al crear la pestaña: {err}");
            return;
        }
        self.apply_terminal_palette();
        self.on_visible_changed();
        self.update_title();
    }

    /// Alterna a la pestaña anterior (`forward = false`) o siguiente (`true`).
    pub(super) fn cycle_tabs(&mut self, forward: bool) {
        if self.tabs.activate_neighbor(forward).is_some() {
            self.on_visible_changed();
            self.update_title();
        }
    }

    pub(super) fn activate_tab_by_index(&mut self, index: usize) {
        let workspace = self.tabs.workspace();
        let Some(id) = workspace.tabs().get(index).map(|tab| tab.id()) else {
            return;
        };
        if workspace.active_tab_id() == Some(id) {
            if self.view.zoomed() {
                self.toggle_zoom();
            }
        } else if self.tabs.activate_tab(id).is_some() {
            self.on_visible_changed();
            self.update_title();
        }
    }

    /// Cierra la pestaña activa; si era la última, sale limpiamente
    /// (recolección de los hilos PTY corre fuera del hilo de UI).
    pub(super) fn close_active_tab(&mut self, event_loop: &ActiveEventLoop) {
        let Some(id) = self.tabs.workspace().active_tab_id() else {
            return;
        };
        let last = self.tabs.workspace().tabs().len() <= 1;
        if let Err(err) = self.tabs.close_tab(id) {
            eprintln!("tabs: fallo al cerrar la pestaña: {err:?}");
            return;
        }
        if last {
            self.tabs.shutdown_all();
            event_loop.exit();
            return;
        }
        self.on_visible_changed();
        self.update_title();
    }

    /// Cierra la pestaña del índice dado (botón ×); si era la última, sale
    /// limpiamente. Cerrar una pestaña de fondo no toca el estado de la
    /// visible.
    pub(super) fn close_tab_by_index(&mut self, index: usize, event_loop: &ActiveEventLoop) {
        let Some(id) = self.tabs.workspace().tabs().get(index).map(|tab| tab.id()) else {
            return;
        };
        let was_active = self.tabs.workspace().active_tab_id() == Some(id);
        let last = self.tabs.workspace().tabs().len() <= 1;
        if let Err(err) = self.tabs.close_tab(id) {
            eprintln!("tabs: fallo al cerrar la pestaña: {err:?}");
            return;
        }
        self.tab_click = None;
        if last {
            self.tabs.shutdown_all();
            event_loop.exit();
            return;
        }
        if was_active {
            self.on_visible_changed();
        } else {
            // Cerrar una pestaña de fondo no cambia la visible, pero la barra
            // debe repintarse para no dejar la × en el índice antiguo.
            self.request_redraw();
        }
        self.update_title();
    }

    pub(super) fn toggle_zoom(&mut self) {
        if self.tabs.active_leaves().len() <= 1 {
            return;
        }
        self.view.toggle_zoomed();
        self.reset_input_context();
        self.reflow_grid();
        self.request_redraw();
    }

    pub(super) fn move_active_tab(&mut self, forward: bool) {
        if self.tabs.move_active_tab(forward) {
            self.update_title();
            self.request_redraw();
        }
    }

    pub(super) fn begin_rename(&mut self) {
        let Some(tab) = self.tabs.workspace().active_tab() else {
            return;
        };
        self.renaming_tab = Some(tab.title().unwrap_or_default().to_owned());
        self.reset_input_context();
        self.drawer.unfocus();
        self.reflow_grid();
        self.request_redraw();
    }

    pub(super) fn rename_key(&mut self, key: &Key, state: ElementState) {
        if state != ElementState::Pressed {
            return;
        }
        let plain = !self
            .modifiers
            .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER);
        match key {
            Key::Named(NamedKey::Escape) => self.finish_rename(false),
            _ if self.input.ime_preedit() => return,
            Key::Named(NamedKey::Enter) => self.finish_rename(true),
            Key::Named(NamedKey::Backspace) => {
                if let Some(value) = self.renaming_tab.as_mut() {
                    value.pop();
                }
            }
            Key::Named(NamedKey::Space) if plain => self.append_rename_text(" "),
            Key::Character(text) if plain => self.append_rename_text(text),
            _ => return,
        }
        self.request_redraw();
    }

    pub(super) fn finish_rename(&mut self, confirm: bool) {
        let title = self.renaming_tab.take();
        if confirm {
            self.tabs.rename_active_tab(title);
            self.show_toast("Pestaña renombrada");
        }
        self.reset_input_context();
        self.reflow_grid();
    }

    pub(super) fn append_rename_text(&mut self, text: &str) {
        if let Some(value) = self.renaming_tab.as_mut() {
            let remaining = 48usize.saturating_sub(value.chars().count());
            value.extend(text.chars().filter(|ch| !ch.is_control()).take(remaining));
        }
    }

    /// Al alternar de sesión: invalida selección, puntero, delta de scroll y
    /// nonce de pegado (incluido el ida y vuelta de pegados pendientes);
    /// descarta el snapshot cacheado de la sesión anterior (el scrollback de
    /// cada PTY no se toca ni se recrean PTYs); ajusta la PTY visible a la
    /// medida actual.
    fn on_visible_changed(&mut self) {
        self.view.set_zoomed(false);
        self.input.drag.set_dragging_split(None);
        self.renaming_tab = None;
        self.search.close();
        self.drawer.unfocus();
        self.reset_input_context();
        self.input.mouse.set_pointer(None);
        self.ensure_visible_focus(&self.active_panes());
        // Caché de snapshots solo de la tab activa: se descarta al alternar
        // (el scrollback de cada PTY no se toca ni se recrean PTYs).
        self.panels.invalidate_all(self.tabs.active_leaves());
        self.request_redraw();
    }

    pub(super) fn ensure_visible_focus(&mut self, panes: &[panes::Pane]) {
        if let Some(focused) = self.tabs.visible()
            && !panes.iter().any(|p| p.visible() && p.session == focused)
            && let Some(next) = panes.iter().find(|p| p.visible())
            && self.tabs.focus_session(next.session).is_ok()
        {
            self.reset_input_context();
        }
    }

    pub(super) fn pane_is_visible(&self, sid: SessionId) -> bool {
        self.active_panes()
            .iter()
            .any(|p| p.session == sid && p.visible())
    }

    /// Sesión que recibe teclas crudas y pegados: vigilar vigencia (panel
    /// visible vivo) y foco del cajón: con el cajón enfocado, nada crudo ni
    /// pegados caen a la PTY.
    pub(super) fn focused_input(&self) -> Option<SessionId> {
        if !self.input_state().owner().accepts_terminal_input() {
            return None;
        }
        let sid = self.tabs.visible()?;
        (self.pane_is_visible(sid) && self.tabs.session(sid)?.exited.is_none()).then_some(sid)
    }
}
