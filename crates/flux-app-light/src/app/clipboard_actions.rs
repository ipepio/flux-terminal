//! Gestos de portapapeles: copiar la selección congelada/snapshot cacheado y
//! pedir texto al worker con un nonce nuevo. La cola es acotada y no
//! bloqueante.

use crate::clipboard;

use super::App;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    /// Gesto de copia: usa la selección visual y exactamente el snapshot
    /// cacheado del panel que se resaltó; informa el resultado con un toast.
    pub(super) fn request_copy(&mut self) {
        let Some((sid, range)) = self.input.selection.captured_range() else {
            self.show_toast("Nada que copiar");
            return;
        };
        let text = if let Some(frozen) = self.input.selection.frozen_text() {
            clipboard::sanitize(frozen, clipboard::MAX_COPY_BYTES)
        } else {
            match self.panels.extract_selection(sid, &range) {
                Some(text) => clipboard::sanitize(&text, clipboard::MAX_COPY_BYTES),
                None => {
                    self.show_toast("Nada que copiar");
                    return;
                }
            }
        };
        if text.is_empty() {
            self.show_toast("Nada que copiar");
            return;
        }
        self.send_clip(clipboard::ClipCmd::Copy(text));
        self.show_toast("Copiado al portapapeles");
    }

    /// Gesto de pegado: incrementa el nonce (invalidando pegados pendientes,
    /// incluido el ida y vuelta de un cambio de pestaña) y pide el texto al
    /// hilo worker por la cola acotada.
    pub(super) fn request_paste(&mut self) {
        if !self.view.focused() || self.focused_input().is_none() {
            return;
        }
        let nonce = self.input.paste.next();
        self.send_clip(clipboard::ClipCmd::Paste(nonce));
    }

    pub(super) fn send_clip(&self, cmd: clipboard::ClipCmd) {
        // Cola acotada con push no bloqueante: si está llena o el worker
        // murió, la petición se descarta (no se acumulan pegados tardíos).
        if self.clip_queue.try_send(cmd).is_err() {
            eprintln!("clipboard: petición descartada (cola llena o worker terminado)");
        }
    }
}
