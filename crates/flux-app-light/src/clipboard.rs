//! Clipboard de texto y delegación de imágenes para `flux-app-light`.
//!
//! Dos mitades bien separadas:
//!
//! - **Pura** ([`sanitize`], [`wrap_paste`], [`paste_allowed`]): saneo del
//!   texto que entra y sale, envoltura de bracketed paste y validación de
//!   resultados caducos (nonce vigente + foco + PTY viva). Todo testeable
//!   sin tocar el clipboard real.
//! - **I/O** ([`spawn_worker`]): un único hilo propietario hace el acceso a
//!   `arboard` fuera del hilo de UI y del hilo PTY. La cola UI → hilo es
//!   acotada y `try_send` no bloquea; si está llena se descarta la petición.
//!   Se mantiene una instancia de clipboard viva mientras viva el hilo:
//!   el dueño de la selección de X11 debe servir futuras peticiones.
//!   Los errores usan mensajes fijos, sin texto ni detalles del backend.
//!
//! ## Límites documentados
//!
//! - Acotar bytes antes de escribir en la PTY ([`MAX_PASTE_BYTES`]) protege
//!   la PTY y el event loop, pero NO limita la lectura interna del backend de
//!   `arboard`: [`arboard::Clipboard::get_text`] lee todo el texto del
//!   clipboard en memoria antes de que el corte aplique.
//! - `arboard` con `default-features = false` + `wayland-data-control` se
//!   probó en este Arch con Wayland y XWayland (fixture aislado); no se
//!   prometen GNOME/Ubuntu ni otros backends.
//! - El saneo descarta los controles, pero los restos imprimibles de una
//!   secuencia cuyo control se eliminó (p. ej. `[3~` tras un ESC) pueden
//!   sobrevivir: el saneo no reconstruye secuencias.
//! - No hay OSC 52 ni sincronización con el clipboard del sistema más allá
//!   de los gestos explícitos de copia y pegado (incluido clic derecho).

#[cfg_attr(target_os = "macos", path = "clipboard/formats_macos.rs")]
mod formats;

use std::sync::mpsc::{SyncSender, sync_channel};

const CLIP_QUEUE_CAPACITY: usize = 2;

/// El sender es propiedad de la UI, pero la instancia de arboard vive en
/// el hilo de I/O y se inicializa solo tras una petición explícita.
pub fn spawn_worker(emit: impl Fn(ClipEvent) + Send + 'static) -> SyncSender<ClipCmd> {
    let (sender, receiver) = sync_channel(CLIP_QUEUE_CAPACITY);
    std::thread::spawn(move || {
        let mut clipboard = None;
        while let Ok(cmd) = receiver.recv() {
            if let ClipCmd::Paste(nonce) = cmd
                && formats::offers_image()
            {
                emit(ClipEvent::PasteReady(nonce, Paste::Image));
                continue;
            }
            if clipboard.is_none() {
                clipboard = arboard::Clipboard::new().ok();
            }
            let Some(clipboard) = clipboard.as_mut() else {
                emit(ClipEvent::Failed("portapapeles no disponible"));
                continue;
            };
            match cmd {
                ClipCmd::Copy(text) => {
                    if clipboard.set_text(text).is_err() {
                        emit(ClipEvent::Failed("no se pudo copiar"));
                    }
                }
                ClipCmd::Paste(nonce) => match clipboard.get_text() {
                    Ok(text) => {
                        let sanitized = sanitize(&text, MAX_PASTE_BYTES);
                        emit(ClipEvent::PasteReady(nonce, Paste::Text(sanitized)));
                    }
                    Err(_) => emit(ClipEvent::Failed("no se pudo pegar")),
                },
            }
        }
    });
    sender
}

/// Comando UI → hilo de clipboard.
#[derive(Debug)]
pub enum ClipCmd {
    /// Copiar texto (ya saneado y acotado) hacia el clipboard.
    Copy(String),
    /// Pedir un pegado; el hilo responde con este nonce.
    Paste(u64),
}

#[derive(Debug, Clone)]
pub enum Paste {
    Text(String),
    Image,
}

impl Paste {
    pub fn input(self, bracketed: bool) -> Option<Vec<u8>> {
        match self {
            Self::Image => Some(vec![0x16]), // Ctrl+V nunca va entre marcadores de texto.
            Self::Text(text) if text.is_empty() => None,
            Self::Text(text) => Some(wrap_paste(&text, bracketed)),
        }
    }
}

/// Resultado hilo → UI (lo transporta el proxy del event loop).
#[derive(Debug, Clone)]
pub enum ClipEvent {
    /// Texto saneado y acotado o gesto de imagen para el nonce pedido.
    PasteReady(u64, Paste),
    /// Fallo con un mensaje fijo; nunca incluye texto del portapapeles.
    Failed(&'static str),
}

/// Tope de bytes que pueden entrar a la PTY en un pegado.
pub const MAX_PASTE_BYTES: usize = 64 * 1024;
/// Tope de bytes copiados desde la selección visual.
pub const MAX_COPY_BYTES: usize = 1024 * 1024;

/// Sanea texto para copiar o pegar.
///
/// Reglas explícitas:
/// - Se descartan los controles C0 (incluido ESC) y DEL, salvo `\t` y `\n`,
///   y los caracteres C1 (U+0080..U+009F): un pegado nunca inyecta
///   secuencias de control en la PTY.
/// - `\r` y `\r\n` se normalizan a `\n` (newline útil).
/// - El resto se conserva tal cual: Unicode ancho (CJK, emoji) y combinantes.
/// - El resultado se acota a `max_bytes` en frontera de carácter UTF-8.
pub fn sanitize(text: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(mut ch) = chars.next() {
        let c = ch as u32;
        if c < 0x20 || c == 0x7f || (0x80..=0x9f).contains(&c) {
            match ch {
                '\t' | '\n' => {}
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    ch = '\n';
                }
                _ => continue,
            }
        }
        let len = ch.len_utf8();
        if out.len() + len > max_bytes {
            break;
        }
        out.push(ch);
    }
    out
}

/// Envuelve el texto saneado para la PTY: con bracketed paste activo se
/// añade `ESC[200~` ... `ESC[201~`; en modo normal va crudo.
pub fn wrap_paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        let mut out = Vec::with_capacity(text.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        text.as_bytes().to_vec()
    }
}

/// ¿El resultado del pegado sigue vigente? Exige nonce actual, foco de la
/// ventana y PTY viva: un pegado tardío tras perder foco o cerrar la shell
/// se descarta.
pub fn paste_allowed(nonce: u64, current_nonce: u64, focused: bool, pty_alive: bool) -> bool {
    nonce == current_nonce && focused && pty_alive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cola_acotada_descarta_cuando_llena() {
        let (sender, receiver) = sync_channel(CLIP_QUEUE_CAPACITY);
        assert!(sender.try_send(ClipCmd::Paste(1)).is_ok());
        assert!(sender.try_send(ClipCmd::Paste(2)).is_ok());
        assert!(sender.try_send(ClipCmd::Paste(3)).is_err());
        assert!(matches!(receiver.recv(), Ok(ClipCmd::Paste(1))));
        assert!(sender.try_send(ClipCmd::Paste(3)).is_ok());
        assert!(matches!(receiver.recv(), Ok(ClipCmd::Paste(2))));
        assert!(matches!(receiver.recv(), Ok(ClipCmd::Paste(3))));
        drop(sender);
        assert!(receiver.recv().is_err());
    }

    /// Saneo: descarta ESC/C0/C1 salvo tab/newline; normaliza CR y CRLF;
    /// conserva Unicode ancho y combinantes.
    #[test]
    fn saneo_controles_y_unicode() {
        let raw = "a\x1b\x07b\tc\nd\re\u{0301}\u{0085}日\u{1f600}";
        let clean = sanitize(raw, 1024);
        // `\r` se normaliza a `\n`: "d\re" queda "d\ne".
        assert_eq!(clean, "ab\tc\nd\ne\u{0301}日\u{1f600}");
        // Ningún control C0/C1 sobrevive salvo los útiles.
        for ch in clean.chars() {
            let c = ch as u32;
            assert!(
                !(c < 0x20 && ch != '\t' && ch != '\n') && c != 0x7f && !(0x80..=0x9f).contains(&c),
                "control sobreviviente: {ch:?}"
            );
        }
        // CRLF único → un newline.
        assert_eq!(sanitize("x\r\ny", 1024), "x\ny");
    }

    /// El tope de bytes corta en frontera de carácter UTF-8 (no parte
    /// glifos de ancho doble ni combinantes a la mitad).
    #[test]
    fn saneo_tope_en_frontera_utf8() {
        let raw = "日\u{1f600}e\u{0301}";
        // 日 = 3 bytes, emoji = 4, e+combinante = 2: tope 7 = 3+4.
        let clean = sanitize(raw, 7);
        assert_eq!(clean, "日\u{1f600}");
        assert_eq!(clean.len(), 7);
        // Tope 0: vacío.
        assert_eq!(sanitize("abc", 0), "");
    }

    #[test]
    fn imagen_delega_ctrl_v_sin_bracketed_paste_ni_bytes_de_imagen() {
        for bracketed in [true, false] {
            assert_eq!(Paste::Image.input(bracketed), Some(vec![0x16]));
            assert_eq!(Paste::Text(String::new()).input(bracketed), None);
            assert_eq!(
                Paste::Text("hola".into()).input(bracketed),
                Some(wrap_paste("hola", bracketed))
            );
        }
    }

    /// Envoltura: modo normal crudo; bracketed paste con prefijo y sufijo.
    #[test]
    fn envoltura_normal_vs_bracketed() {
        let text = "hola\tmundo\n日";
        assert_eq!(wrap_paste(text, false), text.as_bytes().to_vec());
        let wrapped = wrap_paste(text, true);
        let mut expected = b"\x1b[200~".to_vec();
        expected.extend_from_slice(text.as_bytes());
        expected.extend_from_slice(b"\x1b[201~");
        assert_eq!(wrapped, expected);
    }

    /// Resultados caducos: nonce viejo, foco perdido o PTY cerrada se
    /// rechazan; el vigente con todo vivo se acepta.
    #[test]
    fn rechaza_resultados_caducos() {
        assert!(paste_allowed(7, 7, true, true));
        assert!(!paste_allowed(6, 7, true, true), "nonce caduco");
        assert!(!paste_allowed(7, 7, false, true), "foco perdido");
        assert!(!paste_allowed(7, 7, true, false), "PTY cerrada");
    }

    #[test]
    fn saneo_tope_antes_del_primer_char_y_controles_c0_c1() {
        assert_eq!(sanitize("日", 2), "");
        assert_eq!(sanitize("日", 3), "日");
        let raw = "a\u{000b}\u{000c}\u{001f}\u{007f}\u{0080}\u{009f}b";
        assert_eq!(sanitize(raw, 64), "ab");
    }
}
