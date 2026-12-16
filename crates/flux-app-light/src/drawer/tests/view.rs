use std::path::{Path, PathBuf};

use cosmic_text::{Buffer, FontSystem, Metrics, SwashCache};
use flux_files::{ContentKind, EntryKind};

use super::support::*;
use crate::drawer::view::kind_color;
use crate::drawer::*;
use crate::icons::IconKind;
use crate::panes::PixelRect;
use crate::renderer;
use crate::theme::{self, Theme};

#[test]
fn colores_por_tipo_y_extension() {
    for (name, kind, color) in [
        ("dir.rs", EntryKind::Directory, theme::CYAN),
        ("link.rs", EntryKind::Symlink, theme::YELLOW),
        ("fifo.rs", EntryKind::Other, theme::MUTED),
        ("main.RS", EntryKind::File, theme::ORANGE),
        ("README.markdown", EntryKind::File, theme::BLUE),
        ("Cargo.toml", EntryKind::File, theme::YELLOW),
        ("config.json", EntryKind::File, theme::YELLOW),
        ("config.yml", EntryKind::File, theme::YELLOW),
        ("setup.zsh", EntryKind::File, theme::GREEN),
        ("app.py", EntryKind::File, theme::GREEN),
        ("notes.txt", EntryKind::File, theme::TEXT),
    ] {
        assert_eq!(kind_color(kind, Path::new(name), &Theme::default()), color);
    }
}

#[test]
fn icon_code_solo_para_extensiones_de_codigo() {
    for name in [
        "main.rs", "app.py", "run.sh", "app.js", "app.ts", "main.c", "main.h",
    ] {
        assert_eq!(file_icon(Path::new(name)), IconKind::Code, "{name}");
    }
    for name in ["README.md", "Cargo.toml", "notes.txt", "Makefile"] {
        assert_eq!(file_icon(Path::new(name)), IconKind::File, "{name}");
    }
}

/// Render con preview completo (título, breadcrumb, codeview y pie) en
/// buffers pequeños y extremos: sin pánicos ni escrituras fuera.
#[test]
fn render_preview_en_buffers_pequenos_sin_panicos() {
    let mut drawer = drawer_with_cache(vec![
        entry("main.rs", EntryKind::File),
        entry("src", EntryKind::Directory),
    ]);
    // Expansión lazy de `src` (la fila de la carpeta).
    drawer.cursor = 1;
    drawer.activate_cursor();
    let id = *drawer.pending_scans.iter().next().unwrap().0;
    assert!(drawer.accept(Outcome::Scan {
        generation: drawer.generation(),
        id,
        dir: PathBuf::from("src"),
        entries: vec![entry("lib.rs", EntryKind::File)],
        truncated: false,
    }));
    // Preview de `main.rs`.
    drawer.cursor = 0;
    drawer.activate_cursor();
    let preview_id = drawer.pending_preview.expect("preview pendiente");
    assert!(drawer.accept(Outcome::Preview {
        generation: drawer.generation(),
        id: preview_id,
        path: PathBuf::from("main.rs"),
        kind: ContentKind::Utf8,
        lines: vec!["pub fn main() {}".into(), "// hola".into()],
        truncated: false,
    }));
    assert_eq!(drawer.preview_name(), Some("main.rs"));

    for (width, height) in [(1u32, 1u32), (24, 20), (80, 60), (384, 600)] {
        let mut pixels = vec![0u32; (width * height) as usize];
        let rect = PixelRect {
            x0: 0,
            y0: 0,
            x1: width as i32,
            y1: height as i32,
        };
        let mut fonts = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(12.0, 16.0));
        let metrics = renderer::CellMetrics {
            cell_width: 7.0,
            cell_height: 16.0,
        };
        for scale in [1.0, 2.0] {
            render(
                &mut pixels,
                width,
                height,
                rect,
                &drawer,
                &metrics,
                scale,
                &mut fonts,
                &mut swash,
                &mut buffer,
                &Theme::default(),
            );
        }
        // También con el filtro activo y estados sin chrome.
        drawer.start_filter();
        drawer.filter_push("mai");
        render(
            &mut pixels,
            width,
            height,
            rect,
            &drawer,
            &metrics,
            1.0,
            &mut fonts,
            &mut swash,
            &mut buffer,
            &Theme::default(),
        );
        drawer.clear_filter();
        drawer.preview = PreviewState::Idle;
        drawer.preview_name = None;
        render(
            &mut pixels,
            width,
            height,
            rect,
            &drawer,
            &metrics,
            1.0,
            &mut fonts,
            &mut swash,
            &mut buffer,
            &Theme::default(),
        );
    }
}
