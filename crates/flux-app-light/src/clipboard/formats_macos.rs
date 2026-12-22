//! Consultar solo los tipos ofrecidos por AppKit, nunca los datos de imagen.
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSArray, NSString};

// Las capturas y las imágenes copiadas en macOS también pueden ofrecer solo TIFF.
const IMAGES: [&str; 5] = [
    "public.png",
    "public.jpeg",
    "org.webmproject.webp",
    "com.compuserve.gif",
    "public.tiff",
];

pub(super) fn offers_image() -> bool {
    autoreleasepool(|_| board_offers_image(&NSPasteboard::generalPasteboard()))
}

fn board_offers_image(board: &NSPasteboard) -> bool {
    let types = NSArray::from_retained_slice(&IMAGES.map(NSString::from_str));
    board.availableTypeFromArray(&types).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_tipos_de_imagen_sin_acceder_al_portapapeles_general() {
        autoreleasepool(|_| {
            let board = NSPasteboard::pasteboardWithUniqueName();
            for (ty, expected) in [
                ("public.file-url", false),
                ("public.utf8-plain-text", false),
                ("public.png", true),
                ("public.jpeg", true),
                ("org.webmproject.webp", true),
                ("com.compuserve.gif", true),
                ("public.tiff", true),
            ] {
                let types = NSArray::from_retained_slice(&[NSString::from_str(ty)]);
                // SAFETY: tipos sintéticos válidos; sin proveedor ni datos reales.
                unsafe { board.declareTypes_owner(&types, None) };
                assert_eq!(board_offers_image(&board), expected, "{ty}");
            }
            // SAFETY: -releaseGlobally devuelve void y solo libera el tablero privado.
            let _: () = unsafe { objc2::msg_send![&*board, releaseGlobally] };
        });
    }
}
