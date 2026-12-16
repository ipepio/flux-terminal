//! Solo metadatos: la TUI recibe Ctrl+V y obtiene la imagen por su cuenta.

use std::time::{Duration, Instant};
use wl_clipboard_rs::paste::{ClipboardType, Seat, get_mime_types};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, WindowClass};

const IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

fn is_image(mime: &str) -> bool {
    let base = mime.split(';').next().unwrap_or_default().trim();
    IMAGES.iter().any(|ty| base.eq_ignore_ascii_case(ty))
}

pub(super) fn offers_image() -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Ok(types) = get_mime_types(ClipboardType::Regular, Seat::Unspecified)
    {
        return types.iter().any(|ty| is_image(ty));
    }
    std::env::var_os("DISPLAY").is_some() && x11_offers_image().unwrap_or(false)
}

// Una conexión efímera libera la ventana y la propiedad en todos los retornos.
// Pedir TARGETS, no el contenido de cada formato ni los nombres de átomos
// arbitrarios. Un propietario que no contesta no debe bloquear el worker.
fn x11_offers_image() -> Result<bool, Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let window = conn.generate_id()?;
    conn.create_window(
        0,
        window,
        conn.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    )?;
    let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
    let targets = conn.intern_atom(false, b"TARGETS")?.reply()?.atom;
    conn.convert_selection(window, clipboard, targets, targets, x11rb::CURRENT_TIME)?;
    conn.flush()?;
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        match conn.poll_for_event()? {
            Some(Event::SelectionNotify(ev))
                if ev.requestor == window && ev.selection == clipboard =>
            {
                if ev.property != targets || ev.target != targets {
                    return Ok(false);
                }
                let reply = conn
                    .get_property(false, window, targets, AtomEnum::ATOM, 0, 256)?
                    .reply()?;
                if reply.type_ != u32::from(AtomEnum::ATOM) || reply.format != 32 {
                    return Ok(false);
                }
                for mime in IMAGES {
                    let atom = conn.intern_atom(true, mime.as_bytes())?.reply()?.atom;
                    if atom != x11rb::NONE
                        && reply
                            .value32()
                            .is_some_and(|mut ids| ids.any(|id| id == atom))
                    {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            Some(_) => continue,
            None => std::thread::sleep(Duration::from_millis(3)),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_formatos_de_imagen_compatibles() {
        for mime in ["image/png", "IMAGE/JPEG; q=1", " image/webp ", "image/gif"] {
            assert!(is_image(mime));
        }
        for mime in [
            "text/uri-list",
            "image/pngx",
            "text/plain;image/png",
            "image/svg+xml",
        ] {
            assert!(!is_image(mime));
        }
    }
}
