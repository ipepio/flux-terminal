use std::path::PathBuf;

use flux_files::EntryKind;

use super::support::*;
use crate::drawer::*;
use crate::panes::PixelRect;
use crate::renderer;

/// Lista ordenada, cursor con scroll acotado y golpe de fila bajo el
/// puntero (geometría de la lista).
#[test]
fn lista_cursor_y_scroll() {
    let mut drawer = drawer_with(
        ["a", "b", "c", "d"]
            .iter()
            .map(|name| row(1, name, EntryKind::File, false))
            .collect(),
    );
    drawer.set_list_rows(2);
    assert_eq!(drawer.cursor(), 0);
    drawer.nav_down();
    drawer.nav_down();
    drawer.nav_down(); // clamp al final
    assert_eq!(drawer.cursor(), 3);
    assert_eq!(drawer.scroll(), 2);
    drawer.nav_up();
    assert_eq!(drawer.scroll(), 2);
    let rect = PixelRect {
        x0: 0,
        y0: 0,
        x1: 300,
        y1: 400,
    };
    let metrics = renderer::CellMetrics {
        cell_width: 8.0,
        cell_height: 20.0,
    };
    let layout = drawer.layout(rect, &metrics, 1.0);
    assert_eq!(
        hit_at(&layout, &drawer, layout.list.x0 + 5, layout.list.y0),
        Some(DrawerHit::Row(2))
    );
    assert_eq!(
        hit_at(&layout, &drawer, layout.list.x0 + 5, layout.list.y0 + 20),
        Some(DrawerHit::Row(3))
    );
    assert_eq!(
        hit_at(&layout, &drawer, layout.list.x0 + 5, layout.list.y1),
        None
    );
    drawer.scroll_rows(-10);
    assert_eq!(drawer.scroll(), 0);
    drawer.scroll_rows(100);
    assert_eq!(drawer.scroll(), 2);
}

#[test]
fn resize_handle_uses_inclusive_x_and_exclusive_bottom() {
    let rect = PixelRect {
        x0: 400,
        y0: 20,
        x1: 800,
        y1: 500,
    };
    assert!(resize_handle_contains(rect, 396, 20));
    assert!(resize_handle_contains(rect, 404, 499));
    assert!(!resize_handle_contains(rect, 395, 20));
    assert!(!resize_handle_contains(rect, 405, 20));
    assert!(!resize_handle_contains(rect, 400, 19));
    assert!(!resize_handle_contains(rect, 400, 500));
}

#[test]
fn drawer_width_clamps_and_layout_uses_it() {
    let mut drawer = Drawer::new();
    assert_eq!(drawer.width_px(), DRAWER_WIDTH_PX);
    assert!(drawer.set_width_for_pointer(1000, 0));
    assert_eq!(drawer.width_px(), 600);
    assert!(!drawer.set_width_for_pointer(1000, -20));
    let area = PixelRect {
        x0: 0,
        y0: 20,
        x1: 1000,
        y1: 500,
    };
    let (rect, terminal_width) = drawer_rect_in_width(area, true, drawer.width_px());
    assert_eq!(rect, Some(PixelRect { x0: 400, ..area }));
    assert_eq!(terminal_width, 400);
    assert!(drawer.set_width_for_pointer(1000, 1100));
    assert_eq!(drawer.width_px(), 200);
    assert!(!drawer.set_width_for_pointer(300, -20));
}

/// Golpes de ratón: botones de cabecera (Search/Refresh/Close), botón de
/// copia del preview y filas del árbol; fuera de todo, `None`.
#[test]
fn drawer_hit_cabecera_copia_y_filas() {
    let mut drawer = drawer_with_cache(vec![
        entry("a.txt", EntryKind::File),
        entry("src", EntryKind::Directory),
    ]);
    drawer.preview = PreviewState::Ready {
        lines: vec!["hola".into()],
        truncated: false,
    };
    drawer.preview_path = Some(PathBuf::from("src/main.rs"));
    drawer.preview_name = Some("main.rs".into());
    let rect = PixelRect {
        x0: 0,
        y0: 0,
        x1: 400,
        y1: 600,
    };
    let metrics = renderer::CellMetrics {
        cell_width: 8.0,
        cell_height: 20.0,
    };
    let layout = drawer.layout(rect, &metrics, 1.0);
    let center = |r: PixelRect| ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);

    let (x, y) = center(layout.header_buttons[0]);
    assert_eq!(hit_at(&layout, &drawer, x, y), Some(DrawerHit::Search));
    let (x, y) = center(layout.header_buttons[1]);
    assert_eq!(hit_at(&layout, &drawer, x, y), Some(DrawerHit::Refresh));
    let (x, y) = center(layout.header_buttons[2]);
    assert_eq!(hit_at(&layout, &drawer, x, y), Some(DrawerHit::Close));

    let preview = layout.preview.expect("chrome del preview");
    let (x, y) = center(preview.copy_button);
    assert_eq!(hit_at(&layout, &drawer, x, y), Some(DrawerHit::CopyPreview));

    // Filas del árbol: fila 0 y fila 1 (scroll 0, row_h 20).
    assert_eq!(
        hit_at(&layout, &drawer, layout.list.x0 + 5, layout.list.y0 + 5),
        Some(DrawerHit::Row(0))
    );
    assert_eq!(
        hit_at(&layout, &drawer, layout.list.x0 + 5, layout.list.y0 + 25),
        Some(DrawerHit::Row(1))
    );
    // Fuera de filas y de botones.
    assert_eq!(hit_at(&layout, &drawer, 1, 1), None);
    assert_eq!(
        hit_at(&layout, &drawer, layout.list.x0 + 5, layout.list.y1 + 5),
        None
    );
}

#[test]
fn geometria_del_cajon() {
    let (rect, terminal_w) = drawer_rect(1000, 800, true);
    let rect = rect.unwrap();
    assert_eq!(terminal_w, 1000 - DRAWER_WIDTH_PX);
    assert_eq!(rect.x0, 1000 - DRAWER_WIDTH_PX as i32);
    let (rect, terminal_w) = drawer_rect(600, 800, true);
    let rect = rect.unwrap();
    assert_eq!(terminal_w, 300);
    assert_eq!(rect.x0, 300);
    let (rect, terminal_w) = drawer_rect(800, 600, false);
    assert!(rect.is_none());
    assert_eq!(terminal_w, 800);
    let (rect, terminal_w) = drawer_rect_in(
        PixelRect {
            x0: 0,
            y0: 0,
            x1: 1000,
            y1: 800,
        },
        true,
    );
    assert_eq!(rect.unwrap().x0, 1000 - DRAWER_WIDTH_PX as i32);
    assert_eq!(terminal_w, 1000 - DRAWER_WIDTH_PX);
}
