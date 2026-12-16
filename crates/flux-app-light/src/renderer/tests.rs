use super::*;
use crate::panes;
use crate::selection::{Position, SelectionRange};
use cosmic_text::{Buffer, Color, FontSystem, Metrics, SwashCache};
use flux_terminal::{CellColor, CursorShape, SnapshotCell, SnapshotCursor, VisibleSnapshot};
use flux_terminal::{CellStyle, CoreDimensions, TerminalMode};

fn cell(base: char) -> SnapshotCell {
    SnapshotCell {
        base,
        combining: None,
        fg: CellColor::Default,
        bg: CellColor::Default,
        style: CellStyle::default(),
        wide: false,
        wide_spacer: false,
        leading_wide_spacer: false,
    }
}

fn wide(base: char) -> SnapshotCell {
    SnapshotCell {
        wide: true,
        ..cell(base)
    }
}

fn spacer() -> SnapshotCell {
    SnapshotCell {
        wide_spacer: true,
        ..cell(' ')
    }
}

fn leading_spacer() -> SnapshotCell {
    SnapshotCell {
        leading_wide_spacer: true,
        ..cell(' ')
    }
}

fn empty_snapshot() -> VisibleSnapshot {
    VisibleSnapshot {
        dimensions: CoreDimensions::new(2, 1),
        scrollback_offset: 0,
        rows: vec![],
        cursor: None,
        mode: TerminalMode::default(),
    }
}

fn fg_packed() -> u32 {
    ((DEFAULT_FG.r() as u32) << 16) | ((DEFAULT_FG.g() as u32) << 8) | DEFAULT_FG.b() as u32
}

fn bg_packed() -> u32 {
    ((DEFAULT_BG.r() as u32) << 16) | ((DEFAULT_BG.g() as u32) << 8) | DEFAULT_BG.b() as u32
}

/// Colores: default, ANSI 16, cubo 256, rampa gris y RGB.
#[test]
fn paleta_colores_ansi_y_rgb() {
    assert_eq!(resolve_color(CellColor::Default, DEFAULT_FG), DEFAULT_FG);
    assert_eq!(resolve_color(CellColor::Indexed(1), DEFAULT_FG), ANSI16[1]);
    assert_eq!(
        resolve_color(CellColor::Indexed(12), DEFAULT_FG),
        ANSI16[12]
    );
    assert_eq!(
        resolve_color(CellColor::Indexed(15), DEFAULT_FG),
        ANSI16[15]
    );
    // Cubo 6x6x6: índice 16 = (0,0,0); 46 = verde puro; 231 = blanco.
    assert_eq!(ansi_indexed_color(16), Color::rgb(0, 0, 0));
    assert_eq!(ansi_indexed_color(46), Color::rgb(0, 255, 0));
    assert_eq!(ansi_indexed_color(231), Color::rgb(255, 255, 255));
    // Rampa gris: 232 = (8,8,8); 255 = (238,238,238).
    assert_eq!(ansi_indexed_color(232), Color::rgb(8, 8, 8));
    assert_eq!(ansi_indexed_color(255), Color::rgb(238, 238, 238));
    assert_eq!(
        resolve_color(CellColor::Rgb(10, 20, 30), DEFAULT_FG),
        Color::rgb(10, 20, 30)
    );
}

/// `inverse` intercambia fg/bg.
#[test]
fn inverse_intercambia_fg_bg() {
    let mut c = cell('x');
    c.fg = CellColor::Rgb(255, 0, 0);
    c.bg = CellColor::Rgb(0, 0, 255);
    let (fg, bg) = cell_colors(&c, DEFAULT_FG, DEFAULT_BG);
    assert_eq!((fg, bg), (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255)));
    c.style.inverse = true;
    let (fg, bg) = cell_colors(&c, DEFAULT_FG, DEFAULT_BG);
    assert_eq!((fg, bg), (Color::rgb(0, 0, 255), Color::rgb(255, 0, 0)));
}

/// Dimensiones DPI: tamaño físico desde lógico + escala; geometría de
/// grid acotada y proporcional a las métricas medidas.
#[test]
fn dimensiones_dpi_y_geometria() {
    assert_eq!(physical_size(900.0, 600.0, 1.0), (900, 600));
    assert_eq!(physical_size(900.0, 600.0, 2.0), (1800, 1200));
    assert_eq!(physical_size(900.0, 600.0, 1.25), (1125, 750));
    let metrics = CellMetrics {
        cell_width: 8.4,
        cell_height: 17.0,
    };
    assert_eq!(grid_geometry(840, 595, &metrics), (100, 35));
    // Acotado a mínimos.
    assert_eq!(grid_geometry(0, 0, &metrics), (2, 1));
    // DPI mayor => más columnas/filas con el mismo tamaño físico.
    let (cols_1x, rows_1x) = grid_geometry(900, 600, &metrics);
    let (cols_2x, rows_2x) = grid_geometry(1800, 1200, &metrics);
    assert_eq!(cols_2x, cols_1x * 2);
    assert_eq!(rows_2x, rows_1x * 2);
}

/// Caracteres anchos: la base ocupa 2 celdas de fondo, la espaciadora
/// 0 (no se dibuja ni desplaza), y el resto de celdas mantienen su
/// columna absoluta.
#[test]
fn wide_y_espaciadoras() {
    let mut base = cell('世');
    base.wide = true;
    let mut spacer = cell(' ');
    spacer.wide_spacer = true;
    assert_eq!(cell_bg_span(&base), 2);
    assert_eq!(cell_bg_span(&spacer), 0);
    assert_eq!(cell_bg_span(&cell('a')), 1);
}

/// Combinantes: van en la celda base, unidos al carácter base; las
/// celdas vacías no construyen texto.
#[test]
fn combinantes_en_celda_base() {
    let mut c = cell('e');
    c.combining = Some(Box::from(['\u{301}'].as_slice()));
    assert_eq!(cell_text(&c), "e\u{301}");
    assert!(cell_has_text(&c));
    assert!(!cell_has_text(&cell(' ')));
    assert!(cell_has_text(&cell('a')));
    // Un espacio con combinante sí lleva texto.
    let mut spaced = cell(' ');
    spaced.combining = Some(Box::from(['\u{301}'].as_slice()));
    assert!(cell_has_text(&spaced));
}

/// Cursor: geometría por forma (bordes con `floor`), ancho de 2 celdas
/// sobre carácter ancho, oculto si `Hidden` o fuera de la superficie.
#[test]
fn cursor_geometria_y_oculto() {
    let metrics = CellMetrics {
        cell_width: 10.0,
        cell_height: 20.0,
    };
    let block = SnapshotCursor {
        row: 1,
        column: 2,
        shape: CursorShape::Block,
    };
    assert_eq!(
        cursor_draw(&block, 1, &metrics, 100, 100),
        Some(CursorDraw::Block {
            x: 20,
            y: 20,
            w: 10,
            h: 20
        })
    );
    // Cursor ancho: no se recorta a 1 celda.
    assert_eq!(
        cursor_draw(&block, 2, &metrics, 100, 100),
        Some(CursorDraw::Block {
            x: 20,
            y: 20,
            w: 20,
            h: 20
        })
    );
    assert_eq!(
        cursor_draw(
            &SnapshotCursor {
                row: 0,
                column: 0,
                shape: CursorShape::Underline
            },
            1,
            &metrics,
            100,
            100
        ),
        Some(CursorDraw::Underline { x: 0, y: 18, w: 10 })
    );
    assert_eq!(
        cursor_draw(
            &SnapshotCursor {
                row: 0,
                column: 0,
                shape: CursorShape::Beam
            },
            1,
            &metrics,
            100,
            100
        ),
        Some(CursorDraw::Beam { x: 0, y: 0, h: 20 })
    );
    assert!(
        cursor_draw(
            &SnapshotCursor {
                row: 0,
                column: 0,
                shape: CursorShape::Hidden
            },
            1,
            &metrics,
            100,
            100
        )
        .is_none()
    );
    // Fuera de la superficie: oculto.
    assert!(
        cursor_draw(
            &SnapshotCursor {
                row: 99,
                column: 0,
                shape: CursorShape::Block
            },
            1,
            &metrics,
            100,
            100
        )
        .is_none()
    );
}

/// Continuidad de bordes con ancho fraccional: celdas contiguas pintadas
/// con color no dejan columnas de hueco.
#[test]
fn bordes_fraccionarios_sin_huecos() {
    let metrics = CellMetrics {
        cell_width: 8.4,
        cell_height: 17.0,
    };
    let mut pixels = [bg_packed(); 40 * 20];
    let red = Color::rgb(255, 0, 0);
    // Bordes esperados: floor(0)=0, floor(8.4)=8, floor(16.8)=16,
    // floor(25.2)=25 => sin huecos entre 0 y 25.
    assert_eq!(cell_edges(0, 1, 0, &metrics), (0, 0, 8, 17));
    assert_eq!(cell_edges(1, 1, 0, &metrics), (8, 0, 16, 17));
    assert_eq!(cell_edges(2, 1, 0, &metrics), (16, 0, 25, 17));
    for col in 0..3 {
        let (x0, y0, x1, y1) = cell_edges(col, 1, 0, &metrics);
        fill_rect(&mut pixels, 40, 20, x0, y0, x1, y1, red);
    }
    let red_packed = 0x00FF_0000;
    for (x, p) in pixels.iter().take(25).enumerate() {
        assert_eq!(*p, red_packed, "hueco en x={x}");
    }
}

/// Decoración sobre espacios: un espacio subrayado pinta la barra (no
/// se salta por no tener glifo).
#[test]
fn decoracion_sobre_espacios() {
    let mut c = cell(' ');
    c.style.underline = true;
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(2, 1),
        scrollback_offset: 0,
        rows: vec![vec![c]],
        cursor: None,
        mode: TerminalMode::default(),
    };
    let mut font_system = FontSystem::new();
    let metrics = measure_metrics(&mut font_system, 14.0);
    let mut swash = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, Metrics::new(14.0, metrics.cell_height));
    let mut pixels = [bg_packed(); 40 * 20];
    render_snapshot(
        &mut pixels,
        40,
        20,
        &snapshot,
        &metrics,
        &mut font_system,
        &mut swash,
        &mut buffer,
        None,
        None,
    );
    let (x0, _y0, x1, y1) = cell_edges(0, 1, 0, &metrics);
    let bar_y = y1 - 3;
    let fg = fg_packed();
    let mut painted = 0;
    for x in x0..x1 {
        if pixels[(bar_y * 40 + x) as usize] == fg {
            painted += 1;
        }
    }
    assert!(painted > 0, "el subrayado de un espacio debe pintarse");
}

/// `hidden` nunca pinta glifo, ni siquiera bajo cursor de bloque: el
/// bloque queda lleno del color de cursor y sin píxeles de glifo; con la
/// celda visible el glifo sí se dibuja.
#[test]
fn hidden_nunca_pinta_glifo_bajo_cursor_bloque() {
    let cursor = Some(SnapshotCursor {
        row: 0,
        column: 0,
        shape: CursorShape::Block,
    });
    let mut hidden = cell('x');
    hidden.style.hidden = true;
    let visible = cell('x');
    let snap_hidden = VisibleSnapshot {
        dimensions: CoreDimensions::new(2, 1),
        scrollback_offset: 0,
        rows: vec![vec![hidden]],
        cursor,
        mode: TerminalMode::default(),
    };
    let snap_visible = VisibleSnapshot {
        rows: vec![vec![visible]],
        ..snap_hidden.clone()
    };
    // Geometría del bloque con las mismas métricas que usa el render.
    let metrics = measure_metrics(&mut FontSystem::new(), 14.0);
    let (x, y, w, h) = match cursor_draw(
        &SnapshotCursor {
            row: 0,
            column: 0,
            shape: CursorShape::Block,
        },
        1,
        &metrics,
        40,
        20,
    ) {
        Some(CursorDraw::Block { x, y, w, h }) => (x, y, w, h),
        other => panic!("esperaba bloque, got {other:?}"),
    };

    // Hidden: dentro del rectángulo del cursor solo hay píxeles del
    // color de cursor (fg), sin glifo.
    let hid = render_one(40, 20, &snap_hidden);
    for row in y..y + h {
        for col in x..x + w {
            assert_eq!(
                hid[(row * 40 + col) as usize],
                fg_packed(),
                "glifo pintado bajo cursor hidden en ({col},{row})"
            );
        }
    }

    // Visible: el glifo se dibuja (píxeles distintos del relleno).
    let vis = render_one(40, 20, &snap_visible);
    let mut glyph_pixels = 0;
    for row in y..y + h {
        for col in x..x + w {
            if vis[(row * 40 + col) as usize] != fg_packed() {
                glyph_pixels += 1;
            }
        }
    }
    assert!(glyph_pixels > 0, "el glifo visible debe pintarse");
}

#[test]
fn ascii_cache_matches_full_shaping_across_styles_selection_and_cursor() {
    let row: Vec<_> = (0..32)
        .map(|i| {
            let mut c = cell('W');
            c.fg = CellColor::Indexed(i % 16);
            c.style.bold = i & 1 != 0;
            c.style.italic = i & 2 != 0;
            c.style.inverse = i & 4 != 0;
            c.style.dim = i & 8 != 0;
            c
        })
        .collect();
    let mut snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(32, 2),
        rows: vec![row; 2],
        cursor: Some(SnapshotCursor {
            row: 1,
            column: 7,
            shape: CursorShape::Block,
        }),
        ..empty_snapshot()
    };
    let sel = Some(SelectionRange {
        start: Position { row: 0, col: 6 },
        end: Position { row: 1, col: 4 },
    });
    let cached = render_one_with(320, 48, &snapshot, sel);
    // Force the general path without adding any actual combining characters.
    for c in snapshot.rows.iter_mut().flatten() {
        c.combining = Some(Box::new([]));
    }
    let full = render_one_with(320, 48, &snapshot, sel);
    assert!(cached == full, "reused shape changed the rendered pixels");
}

/// Same dense grid and warm font cache across revisions, no PTY or compositor.
#[test]
#[ignore = "manual Release renderer benchmark"]
fn bench_dense_grid() {
    let mut fonts = FontSystem::new();
    let metrics = measure_metrics(&mut fonts, 14.0);
    let mut swash = SwashCache::new();
    let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, metrics.cell_height));
    let mut pixels = vec![0; 1280 * 720];
    let row: Vec<_> = "Flux-0123456789 / abcdefghijklmnopqrstuvwxyz "
        .chars()
        .cycle()
        .take(144)
        .enumerate()
        .map(|(i, ch)| {
            let mut c = cell(ch);
            c.fg = CellColor::Indexed((i % 16) as u8);
            c.style.bold = i % 7 == 0;
            c
        })
        .collect();
    let mut snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(144, 36),
        rows: vec![row; 36],
        ..empty_snapshot()
    };
    let mut samples = Vec::new();
    for i in 0..105 {
        snapshot.rows[0][0].base = char::from(b'0' + i % 10);
        let start = std::time::Instant::now();
        render_snapshot(
            &mut pixels,
            1280,
            720,
            &snapshot,
            &metrics,
            &mut fonts,
            &mut swash,
            &mut buffer,
            None,
            None,
        );
        let elapsed = start.elapsed().as_micros();
        std::hint::black_box(&pixels);
        if i >= 5 {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    let checksum = pixels
        .iter()
        .fold(0_u64, |h, &p| h.wrapping_mul(31).wrapping_add(p.into()));
    println!(
        "DENSE 144x36 median_us={} p95_us={} checksum={checksum:016x}",
        samples[49], samples[94]
    );
}

/// Helper: pinta un snapshot en una superficie nueva y devuelve píxeles.
fn render_one(width: u32, height: u32, snapshot: &VisibleSnapshot) -> Vec<u32> {
    render_one_with(width, height, snapshot, None)
}

fn render_one_with(
    width: u32,
    height: u32,
    snapshot: &VisibleSnapshot,
    selection: Option<SelectionRange>,
) -> Vec<u32> {
    let mut font_system = FontSystem::new();
    let metrics = measure_metrics(&mut font_system, 14.0);
    let mut swash = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, Metrics::new(14.0, metrics.cell_height));
    let mut pixels = vec![bg_packed(); (width * height) as usize];
    render_snapshot(
        &mut pixels,
        width,
        height,
        snapshot,
        &metrics,
        &mut font_system,
        &mut swash,
        &mut buffer,
        selection,
        None,
    );
    pixels
}

fn pack(c: Color) -> u32 {
    ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | c.b() as u32
}

/// Píxeles de un rectángulo [x0,x1) × [y0,y1) de una superficie de
/// `width` píxeles de ancho.
fn rect_pixels(pixels: &[u32], width: i32, x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<u32> {
    let mut out = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            out.push(pixels[(y * width + x) as usize]);
        }
    }
    out
}

/// Resaltado de selección: cubre las dos columnas del wide aunque el
/// arrastre empiece en su espaciadora, y el glifo contrasta sobre
/// `SEL_BG`.
#[test]
fn highlight_incluye_wide_y_contraste() {
    let rows = vec![vec![wide('A'), spacer(), cell('b'), cell('c')]];
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(4, 1),
        scrollback_offset: 0,
        rows,
        cursor: None,
        mode: TerminalMode::default(),
    };
    // Arrastre desde la espaciadora (col 1) hasta 'b' (col 2).
    let range = SelectionRange {
        start: Position { row: 0, col: 1 },
        end: Position { row: 0, col: 2 },
    };
    let metrics = measure_metrics(&mut FontSystem::new(), 14.0);
    let pixels = render_one_with(40, 20, &snapshot, Some(range));
    let sel_bg = pack(SEL_BG);
    let sel_fg = pack(SEL_FG);
    // Columnas 0..=2 resaltadas (expansión wide), la 3 no.
    for col in 0..3 {
        let (x0, y0, x1, y1) = cell_edges(col, 1, 0, &metrics);
        let rect = rect_pixels(&pixels, 40, x0, y0, x1, y1);
        assert!(rect.contains(&sel_bg), "columna {col} debe resaltarse");
    }
    let (x0, y0, x1, y1) = cell_edges(3, 1, 0, &metrics);
    let rect = rect_pixels(&pixels, 40, x0, y0, x1, y1);
    assert!(!rect.contains(&sel_bg), "columna 3 no está seleccionada");
    // El glifo wide 'A' se pinta con el color de contraste dentro de su
    // rectángulo de 2 celdas.
    let (x0, y0, x1, y1) = cell_edges(0, 2, 0, &metrics);
    let mut contrast = false;
    for y in y0..y1 {
        for x in x0..x1 {
            if pixels[(y * 40 + x) as usize] == sel_fg {
                contrast = true;
            }
        }
    }
    assert!(contrast, "el glifo wide debe contrastar sobre el resaltado");
}

/// Placeholder de wrap ancho (upstream: última columna de la fila
/// anterior al glyph): se resalta solo su propia columna, sin expansión
/// entre filas.
#[test]
fn highlight_placeholder_no_cruza_filas() {
    let rows = vec![
        vec![cell('x'), cell('w'), leading_spacer()],
        vec![wide('A'), spacer(), cell('y')],
    ];
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(3, 2),
        scrollback_offset: 0,
        rows,
        cursor: None,
        mode: TerminalMode::default(),
    };
    // Selección solo del placeholder (fila 0, última columna).
    let range = SelectionRange {
        start: Position { row: 0, col: 2 },
        end: Position { row: 0, col: 2 },
    };
    let metrics = measure_metrics(&mut FontSystem::new(), 14.0);
    let pixels = render_one_with(40, 40, &snapshot, Some(range));
    let sel_bg = pack(SEL_BG);
    // El placeholder se resalta en su propia columna.
    let (x0, y0, x1, y1) = cell_edges(2, 1, 0, &metrics);
    let rect = rect_pixels(&pixels, 40, x0, y0, x1, y1);
    assert!(rect.contains(&sel_bg));
    // La fila del glyph no se ve afectada (sin expansión entre filas).
    let (x0, y0, x1, y1) = cell_edges(0, 1, 1, &metrics);
    let rect = rect_pixels(&pixels, 40, x0, y0, x1, y1);
    assert!(!rect.contains(&sel_bg));
}

/// Cursor de bloque sobre celda `inverse`: el glifo usa el color de
/// contraste (distinto del relleno del bloque), no el mismo color.
#[test]
fn cursor_bloque_contrasta_sobre_inverse() {
    let mut inv = cell('x');
    inv.style.inverse = true;
    inv.fg = CellColor::Rgb(255, 0, 0);
    inv.bg = CellColor::Rgb(0, 0, 255);
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(2, 1),
        scrollback_offset: 0,
        rows: vec![vec![inv]],
        cursor: Some(SnapshotCursor {
            row: 0,
            column: 0,
            shape: CursorShape::Block,
        }),
        mode: TerminalMode::default(),
    };
    let metrics = measure_metrics(&mut FontSystem::new(), 14.0);
    let (x, y, w, h) = match cursor_draw(
        &SnapshotCursor {
            row: 0,
            column: 0,
            shape: CursorShape::Block,
        },
        1,
        &metrics,
        40,
        20,
    ) {
        Some(CursorDraw::Block { x, y, w, h }) => (x, y, w, h),
        other => panic!("esperaba bloque, got {other:?}"),
    };
    let pixels = render_one(40, 20, &snapshot);
    // Dentro del bloque debe haber píxeles distintos del relleno (el
    // glifo contrasta); si el glifo fuera del color del bloque, el
    // bloque quedaría uniforme.
    let mut glyph_pixels = 0;
    for row in y..y + h {
        for col in x..x + w {
            if pixels[(row * 40 + col) as usize] != fg_packed() {
                glyph_pixels += 1;
            }
        }
    }
    assert!(glyph_pixels > 0, "el glifo debe contrastar con el bloque");
}

/// Métricas medidas con cosmic-text: avance positivo y altura coherente.
#[test]
fn metricas_medidas_cosmic_text() {
    let mut font_system = FontSystem::new();
    let metrics = measure_metrics(&mut font_system, 14.0);
    assert!(metrics.cell_width > 0.0, "avance monoespaciado medido");
    assert_eq!(metrics.cell_height, 14.0 * LINE_HEIGHT_RATIO);
    // La geometría usa las métricas medidas, no un hardcode.
    let (cols, rows) = grid_geometry(840, 595, &metrics);
    assert!(cols >= 2 && rows >= 1);
}

/// `fill_rect` recorta el borde derecho y no pánico fuera de límites.
#[test]
fn fill_rect_recorta_borde() {
    let mut pixels = [0u32; 6]; // 3x2
    fill_rect(&mut pixels, 3, 2, 2, 0, 5, 2, Color::rgb(255, 0, 0));
    assert_eq!(pixels[0], 0);
    assert_eq!(pixels[2], 0x00FF_0000); // (2,0)
    assert_eq!(pixels[5], 0x00FF_0000); // (2,1)
    // Todo fuera: sin cambios.
    let mut pixels2 = [0u32; 6];
    fill_rect(&mut pixels2, 3, 2, -5, -5, -1, -1, Color::rgb(255, 0, 0));
    assert!(pixels2.iter().all(|p| *p == 0));
    // Snapshot vacío: render no pánico y fondo default.
    let mut font_system = FontSystem::new();
    let mut swash = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, Metrics::new(14.0, 17.0));
    let metrics = measure_metrics(&mut font_system, 14.0);
    let mut pixels3 = [0u32; 12];
    render_snapshot(
        &mut pixels3,
        3,
        4,
        &empty_snapshot(),
        &metrics,
        &mut font_system,
        &mut swash,
        &mut buffer,
        None,
        None,
    );
    assert!(pixels3.iter().all(|p| *p == bg_packed()));
}

/// Recorte al rectángulo del panel: dentro del clip se pinta fondo y
/// glifo; fuera del clip la superficie queda intacta (sin píxeles del
/// panel vecino).
#[test]
fn clip_al_rectangulo_del_panel() {
    let mut marcada = cell('x');
    marcada.bg = CellColor::Indexed(1);
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(2, 1),
        scrollback_offset: 0,
        rows: vec![vec![marcada, cell(' ')]],
        cursor: Some(SnapshotCursor {
            row: 0,
            column: 1,
            shape: CursorShape::Block,
        }),
        mode: TerminalMode::default(),
    };
    let mut font_system = FontSystem::new();
    let metrics = measure_metrics(&mut font_system, 14.0);
    let mut swash = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, Metrics::new(14.0, metrics.cell_height));
    let (width, height) = (50u32, 40u32);
    let mut pixels = vec![0u32; (width * height) as usize];
    clear_surface(&mut pixels, DEFAULT_BG);
    let (c1x0, _, _, _) = cell_edges(1, 1, 0, &metrics);
    let clip = panes::PixelRect {
        x0: 18,
        y0: 17,
        x1: 18 + c1x0 + 3,
        y1: 30,
    };
    render_snapshot(
        &mut pixels,
        width,
        height,
        &snapshot,
        &metrics,
        &mut font_system,
        &mut swash,
        &mut buffer,
        None,
        Some(clip),
    );
    let px = |x, y| pixels[(y * width as i32 + x) as usize];
    let bg = pack(DEFAULT_BG);
    // El grid arranca en el origen del clip, no en (0, 0) de la ventana.
    assert_eq!(px(clip.x0, clip.y0), pack(ansi_indexed_color(1)));
    assert_eq!(px(clip.x0 + c1x0, clip.y0), pack(DEFAULT_FG));
    for (x, y) in [
        (0, 0),
        (clip.x0 - 1, clip.y0),
        (clip.x1, clip.y0),
        (clip.x0, clip.y1),
    ] {
        assert_eq!(px(x, y), bg, "píxel fuera del panel ({x},{y})");
    }
}

#[test]
fn light_preset_changes_the_vt_pixels_and_respects_cursor_config() {
    let mut indexed = cell(' ');
    indexed.bg = CellColor::Indexed(1);
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(4, 1),
        rows: vec![vec![indexed, cell(' '), cell(' '), cell(' ')]],
        cursor: Some(SnapshotCursor {
            row: 0,
            column: 1,
            shape: CursorShape::Block,
        }),
        ..empty_snapshot()
    };
    let mut fonts = FontSystem::new();
    let metrics = CellMetrics {
        cell_width: 8.0,
        cell_height: 16.0,
    };
    let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
    let mut cache = SwashCache::new();
    let mut render = |theme: &Theme, cursor_style| {
        let mut pixels = vec![0; 32 * 16];
        render_snapshot_in_rect(
            &mut pixels,
            32,
            16,
            &snapshot,
            &metrics,
            &mut fonts,
            &mut cache,
            &mut buffer,
            None,
            None,
            theme,
            None,
            cursor_style,
        );
        pixels
    };
    let dark = Theme::default();
    let light = Theme::from_preset("flux-light").unwrap();
    let dark_frame = render(&dark, CursorStyleConfig::Block);
    let light_frame = render(&light, CursorStyleConfig::Beam);
    assert_eq!(dark_frame[0], packed(dark.ansi16[1]));
    assert_eq!(light_frame[0], packed(light.ansi16[1]));
    assert_eq!(dark_frame[16], packed(dark.bg));
    assert_eq!(light_frame[16], packed(light.bg));
    assert_eq!(light_frame[8], packed(light.text));
    assert_eq!(light_frame[10], packed(light.bg));
    assert_eq!(
        resolve_color_with(CellColor::Indexed(46), light.bg, &light),
        ansi_indexed_color(46)
    );
    assert_ne!(dark_frame, light_frame);
}

/// El borde de foco pinta los cuatro lados del rectángulo del panel.
#[test]
fn borde_de_foco_pinta_lados() {
    let (width, height) = (10u32, 8u32);
    let mut pixels = vec![0u32; (width * height) as usize];
    let rect = panes::PixelRect {
        x0: 0,
        y0: 0,
        x1: width as i32,
        y1: height as i32,
    };
    draw_focus_border(&mut pixels, width, height, rect);
    let foco = pack(FOCUS_COLOR);
    assert_eq!(pixels[0], foco);
    assert_eq!(pixels[((height - 1) * width) as usize], foco);
    assert_eq!(pixels[(width - 1) as usize], foco);
    assert_eq!(pixels[(height * width - 1) as usize], foco);
    assert_eq!(pixels[(width + 1) as usize], 0);
}

#[test]
fn blend_pixel_y_dim_rect_limites_y_alpha() {
    let original = 0x0011_2233u32;
    let mut pixels = [original; 4];
    blend_pixel(&mut pixels, 2, 2, 0, 0, Color::rgba(255, 0, 0, 0));
    blend_pixel(&mut pixels, 2, 2, -1, 0, Color::rgba(255, 255, 255, 255));
    blend_pixel(&mut pixels, 2, 2, 2, 0, Color::rgba(255, 255, 255, 255));
    blend_pixel(&mut pixels, 2, 2, 0, 2, Color::rgba(255, 255, 255, 255));
    assert!(pixels.iter().all(|pixel| *pixel == original));

    let mut pixel = [0x0000_00FFu32];
    blend_pixel(&mut pixel, 1, 1, 0, 0, Color::rgba(255, 0, 0, 128));
    assert_eq!(pixel[0], 0x0080_007F);
    blend_pixel(&mut pixel, 1, 1, 0, 0, Color::rgba(255, 0, 0, 255));
    assert_eq!(pixel[0], 0x00FF_0000);

    let white = 0x00FF_FFFFu32;
    let mut dimmed = vec![white; 8];
    dim_rect(&mut dimmed, 4, 2, 0, 0, 4, 2, 0);
    assert!(dimmed.iter().all(|pixel| *pixel == white));
    dim_rect(&mut dimmed, 4, 2, 1, 1, 3, 2, 128);
    for (index, pixel) in dimmed.iter().enumerate() {
        if index == 5 || index == 6 {
            assert_eq!(*pixel, 0x007F_7F7F);
        } else {
            assert_eq!(*pixel, white);
        }
    }
    dim_rect(&mut dimmed, 4, 2, 0, 0, 4, 2, 255);
    assert!(dimmed.iter().all(|pixel| *pixel == 0));
}

#[test]
fn row_highlight_cols_limita_columnas_y_filas() {
    let row = vec![cell('a'), cell('b'), cell('c')];
    let range = SelectionRange {
        start: Position { row: 0, col: 1 },
        end: Position { row: 1, col: 0 },
    };
    assert_eq!(row_highlight_cols(&range, 0, &row), vec![false, true, true]);
    let short_row = vec![cell('d'), cell('e')];
    assert_eq!(row_highlight_cols(&range, 1, &short_row), vec![true, false]);
    assert_eq!(
        row_highlight_cols(&range, 2, &row),
        vec![false, false, false]
    );
    assert!(row_highlight_cols(&range, 0, &[]).is_empty());
    let clamp = SelectionRange {
        start: Position { row: 0, col: 5 },
        end: Position { row: 0, col: 9 },
    };
    assert_eq!(
        row_highlight_cols(&clamp, 0, &row),
        vec![false, false, true]
    );
}

#[test]
fn clip_traduce_la_rejilla_con_los_mismos_pixeles() {
    let mut marked = cell('x');
    marked.bg = CellColor::Indexed(2);
    let snapshot = VisibleSnapshot {
        dimensions: CoreDimensions::new(2, 1),
        scrollback_offset: 0,
        rows: vec![vec![marked, cell(' ')]],
        cursor: Some(SnapshotCursor {
            row: 0,
            column: 1,
            shape: CursorShape::Block,
        }),
        mode: TerminalMode::default(),
    };
    let metrics = CellMetrics {
        cell_width: 8.0,
        cell_height: 16.0,
    };
    let (width, height) = (80u32, 40u32);
    let mut fonts = FontSystem::new();
    let mut swash = SwashCache::new();
    let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
    let mut full = vec![0u32; (width * height) as usize];
    render_snapshot(
        &mut full,
        width,
        height,
        &snapshot,
        &metrics,
        &mut fonts,
        &mut swash,
        &mut buffer,
        None,
        None,
    );
    let clip = panes::PixelRect {
        x0: 11,
        y0: 7,
        x1: 11 + 16,
        y1: 7 + 16,
    };
    let marker = 0x0012_3456u32;
    let mut clipped = vec![marker; (width * height) as usize];
    render_snapshot(
        &mut clipped,
        width,
        height,
        &snapshot,
        &metrics,
        &mut fonts,
        &mut swash,
        &mut buffer,
        None,
        Some(clip),
    );
    let width_i = width as i32;
    for y in clip.y0..clip.y1 {
        for x in clip.x0..clip.x1 {
            assert_eq!(
                clipped[(y * width_i + x) as usize],
                full[((y - clip.y0) * width_i + (x - clip.x0)) as usize],
                "píxel distinto en ({x},{y})"
            );
        }
    }
    for y in 0..height as i32 {
        for x in 0..width_i {
            if x < clip.x0 || x >= clip.x1 || y < clip.y0 || y >= clip.y1 {
                assert_eq!(clipped[(y * width_i + x) as usize], marker);
            }
        }
    }
}
