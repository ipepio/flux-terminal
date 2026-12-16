//! Flux · P0 — ventana nativa con GPUI sobre el núcleo PTY ya probado.
//!
//! Una sola ventana, una sola shell real (`flux_terminal::spawn`), entrada
//! común, grid visible y resize real. El núcleo no depende de GPUI y no
//! notifica cambios: un temporizador async sondea el grid y la UI solo se
//! refresca cuando el grid cambia. Sin tabs, sin agente, sin otras deps.

use std::time::Duration;

use flux_terminal::{CoreDimensions, TerminalHandle};
use gpui::{
    div, hsla, prelude::*, px, size, App, Bounds, Context, FocusHandle, Focusable, Hsla,
    IntoElement, Keystroke, Render, SharedString, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;

const FONT_SIZE: f32 = 14.0;
// Celda monoespaciada aproximada en píxeles; métricas reales vendrán después.
const CELL_WIDTH: f32 = 8.4;
const CELL_HEIGHT: f32 = 17.0;
const POLL_MS: u64 = 50;
const INITIAL_COLUMNS: usize = 100;
const INITIAL_ROWS: usize = 30;

/// Fondo grafito del concepto.
fn graphite() -> Hsla {
    hsla(240. / 360., 0.08, 0.13, 1.)
}

/// Acento lavanda del concepto.
fn lavender() -> Hsla {
    hsla(255. / 360., 0.55, 0.82, 1.)
}

/// Tecla → bytes de terminal; `None` cuando no se envía nada.
fn keystroke_to_bytes(keystroke: &Keystroke) -> Option<Vec<u8>> {
    let mods = &keystroke.modifiers;
    let bare = !mods.alt && !mods.platform;

    if mods.control && bare {
        match keystroke.key.as_str() {
            "c" => return Some(vec![0x03]),
            "d" => return Some(vec![0x04]),
            "z" => return Some(vec![0x1a]),
            "u" => return Some(vec![0x15]),
            _ => {}
        }
    }
    if !mods.control && bare {
        if let Some(ch) = &keystroke.key_char {
            return Some(ch.as_bytes().to_vec());
        }
    }
    match keystroke.key.as_str() {
        "enter" | "return" => Some(b"\r".to_vec()),
        "tab" if mods.shift => Some(b"\x1b[Z".to_vec()),
        "tab" => Some(b"\t".to_vec()),
        "backspace" => Some(vec![0x7f]),
        "escape" => Some(vec![0x1b]),
        "delete" => Some(b"\x1b[3~".to_vec()),
        "insert" => Some(b"\x1b[2~".to_vec()),
        "left" => Some(b"\x1b[D".to_vec()),
        "right" => Some(b"\x1b[C".to_vec()),
        "up" => Some(b"\x1b[A".to_vec()),
        "down" => Some(b"\x1b[B".to_vec()),
        "home" => Some(b"\x1b[H".to_vec()),
        "end" => Some(b"\x1b[F".to_vec()),
        "pageup" => Some(b"\x1b[5~".to_vec()),
        "pagedown" => Some(b"\x1b[6~".to_vec()),
        _ => None,
    }
}

struct FluxView {
    focus_handle: FocusHandle,
    terminal: Box<dyn TerminalHandle>,
    lines: Vec<String>,
    cols: usize,
    rows: usize,
}

impl FluxView {
    fn new(cx: &mut Context<Self>) -> Self {
        let terminal: Box<dyn TerminalHandle> = Box::new(
            flux_terminal::spawn(CoreDimensions::new(INITIAL_COLUMNS, INITIAL_ROWS))
                .expect("flux-terminal: no se pudo abrir la PTY"),
        );
        Self {
            focus_handle: cx.focus_handle(),
            terminal,
            lines: Vec::new(),
            cols: INITIAL_COLUMNS,
            rows: INITIAL_ROWS,
        }
    }

    /// Resize real: la geometría de la ventana fija cols/rows de la PTY.
    fn sync_geometry(&mut self, window: &mut Window) {
        let size = window.viewport_size();
        let width = size.width.as_f32();
        let height = size.height.as_f32();
        if width <= 0. || height <= 0. {
            return;
        }
        let cols = (width / CELL_WIDTH).floor().max(2.) as usize;
        let rows = (height / CELL_HEIGHT).floor().max(1.) as usize;
        if (cols, rows) != (self.cols, self.rows) {
            self.cols = cols;
            self.rows = rows;
            self.terminal.resize(cols, rows);
        }
    }
}

impl Focusable for FluxView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FluxView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_geometry(window);

        div()
            .track_focus(&self.focus_handle(cx))
            .size_full()
            .bg(graphite())
            .font_family(SharedString::from("monospace"))
            .text_size(px(FONT_SIZE))
            .line_height(px(CELL_HEIGHT))
            .text_color(lavender())
            .child(
                div().flex().flex_col().children(
                    self.lines
                        .iter()
                        .cloned()
                        .map(|line| div().h(px(CELL_HEIGHT)).child(line)),
                ),
            )
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(900.0), px(600.0)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(FluxView::new),
        );

        cx.spawn(async move |cx| {
            let Ok(window) = opening.await else {
                return;
            };

            // Foco inicial y entrada común: cada tecla va a la PTY.
            cx.update(|app_cx| {
                if let Ok(view) = window.update(app_cx, |view, window, cx| {
                    let handle = view.focus_handle.clone();
                    window.focus(&handle, cx);
                    cx.entity()
                }) {
                    app_cx
                        .observe_keystrokes(move |ev, _, cx| {
                            view.update(cx, |view, _cx| {
                                if let Some(bytes) = keystroke_to_bytes(&ev.keystroke) {
                                    let _ = view.terminal.write_input(&bytes);
                                }
                            });
                        })
                        .detach();
                }
            });

            // El núcleo no notifica cambios: temporizador async que sondea el
            // grid; la UI solo se refresca si el grid cambió. Sin sleeps en el
            // hilo de UI. El wakeup eficiente y el renderer final van después.
            let executor = cx.background_executor().clone();
            loop {
                executor.timer(Duration::from_millis(POLL_MS)).await;
                let alive = cx.update(|app_cx| {
                    window
                        .update(app_cx, |view, _window, cx| {
                            let snapshot = view.terminal.grid_snapshot();
                            if snapshot != view.lines {
                                view.lines = snapshot;
                                cx.notify();
                            }
                        })
                        .is_ok()
                });
                if !alive {
                    break;
                }
            }
        })
        .detach();

        cx.activate(true);
    });
}
