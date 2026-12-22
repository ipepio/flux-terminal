//! Enrutado de eventos de ventana (`winit`): despachador corto y
//! manejadores enfocados de teclado, puntero, rueda e IME. La decisión de
//! qué capa posee la entrada vive en [`owner`] y se prueba con estados
//! sintéticos.

mod ime;
mod keyboard;
mod owner;
mod pointer;
mod wheel;

pub(super) use owner::{InputOwner, InputState};

use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow};

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Estado de capturadores de entrada para decidir el propietario.
    pub(super) fn input_state(&self) -> InputState {
        InputState {
            settings: self.settings.is_open(),
            composer: self.composer_open(),
            palette: self.palette.is_open(),
            blocks: self.blocks.is_open(),
            renaming: self.renaming_tab.is_some(),
            search: self.search.is_open(),
            // `raw_to_terminal` es falso solo con el cajón explícitamente
            // enfocado.
            drawer_focused: !crate::drawer::raw_to_terminal(self.drawer.focus_state()),
        }
    }

    fn composer_open(&self) -> bool {
        #[cfg(feature = "agent-ui")]
        {
            self.composer.phase() != crate::composer::Phase::Closed
        }
        #[cfg(not(feature = "agent-ui"))]
        {
            false
        }
    }

    /// Despachador corto: cada variante delega en un manejador enfocado.
    pub(super) fn dispatch_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: WindowEvent,
    ) {
        event_loop.set_control_flow(ControlFlow::Wait);
        // Resultados del worker del drawer: si algo cambió, repintar.
        if self.pump_drawer() {
            self.request_redraw();
        }

        match event {
            WindowEvent::Resized(size) => self.on_resized(size.width, size.height),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.on_scale_factor_changed(scale_factor)
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::Ime(ime) => self.on_ime(ime),
            WindowEvent::KeyboardInput { event, .. } => self.on_keyboard_input(event_loop, &event),
            WindowEvent::CursorLeft { .. } => self.input.mouse.set_pointer(None),
            WindowEvent::Focused(focused) => self.on_focus_changed(focused),
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved(position.x, position.y)
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.on_mouse_input(event_loop, state, button)
            }
            WindowEvent::MouseWheel { delta, .. } => self.on_mouse_wheel(&delta),
            WindowEvent::RedrawRequested => self.render_frame(),
            WindowEvent::CloseRequested => {
                // Cierre pedido por el usuario: suelta todos los handles sin
                // join (la recolección corre en su hilo) y termina.
                self.tabs.shutdown_all();
                event_loop.exit();
            }
            _ => {}
        }
    }

    fn on_resized(&mut self, width: u32, height: u32) {
        self.apply_size(width, height);
        if self.palette.is_open() && self.palette_rect().is_none() {
            self.close_palette();
        }
        if self.blocks.is_open() && self.blocks_rect().is_none() {
            self.toggle_blocks();
        }
        // Geometría nueva: el ajuste medido del compositor se reinicia hasta
        // la próxima medición.
        #[cfg(feature = "agent-ui")]
        self.composer.invalidate_layout();
        self.request_redraw();
    }

    fn on_scale_factor_changed(&mut self, scale_factor: f64) {
        // El siguiente Resized confirma el tamaño físico para aplicar la
        // escala sin reflow intermedio de la VT.
        self.view.set_pending_scale(scale_factor);
        #[cfg(feature = "agent-ui")]
        self.composer.invalidate_layout();
        self.request_redraw();
    }

    /// El foco se verifica al llegar un resultado de pegado; al perder foco
    /// se limpia el puntero, terminan los arrastres y se invalidan pegado y
    /// aprobación del compositor.
    fn on_focus_changed(&mut self, focused: bool) {
        self.view.set_focused(focused);
        if focused {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            self.titlebar = Default::default();
        }
        self.input.drag.clear();
        self.input.mouse.set_scrollbar_drag(None);
        self.input.mouse.clear_report_down();
        self.input.mouse.set_report_motion_cell(None);
        self.input.set_ime_preedit(false);
        // Pérdida de foco invalida la aprobación del compositor.
        #[cfg(feature = "agent-ui")]
        if self.composer.focus_loss() {
            self.request_redraw();
        }
        // También invalida el resultado si la ventana recupera foco antes de
        // que responda el hilo de portapapeles.
        self.input.paste.invalidate();
        self.input.mouse.set_pointer(None);
        self.input.selection.end_drag();
    }
}
