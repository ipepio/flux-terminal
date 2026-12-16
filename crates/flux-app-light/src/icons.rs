//! Iconos vectoriales geométricos en píxeles puros (U2): primitivas limpias
//! (`fill_rounded_rect`, `stroke_rounded_rect`, `draw_line_px`) y una tabla
//! de formas en un espacio de 24×24 (como los SVG del concepto HTML) que se
//! escala al tamaño pedido.
//!
//! Todo pintado es opaco sobre el framebuffer `0x00RRGGBB` y está acotado:
//! cada píxel se comprueba contra el clip y contra el framebuffer antes de
//! escribir (sin pánicos ni overflows, también con coordenadas extremas).

/// Espacio de diseño de los iconos (como el `viewBox` del concepto).
pub const VIEWBOX: f64 = 24.0;

/// Clip en píxeles físicos (exclusivo en `x1`/`y1`); `None` = framebuffer
/// completo.
pub type Clip = Option<(i32, i32, i32, i32)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    Logo,
    Terminal,
    Folder,
    FolderOpen,
    ChevronRight,
    ChevronDown,
    Plus,
    Close,
    SplitRight,
    SplitDown,
    PanelRight,
    Search,
    GitBranch,
    File,
    Code,
    Sparkle,
    Refresh,
    Copy,
    Lock,
    Settings,
    ArrowUp,
}

impl IconKind {
    /// Todos los iconos, para pruebas que los barren completos.
    #[cfg(test)]
    pub const ALL: [IconKind; 21] = [
        IconKind::Logo,
        IconKind::Terminal,
        IconKind::Folder,
        IconKind::FolderOpen,
        IconKind::ChevronRight,
        IconKind::ChevronDown,
        IconKind::Plus,
        IconKind::Close,
        IconKind::SplitRight,
        IconKind::SplitDown,
        IconKind::PanelRight,
        IconKind::Search,
        IconKind::GitBranch,
        IconKind::File,
        IconKind::Code,
        IconKind::Sparkle,
        IconKind::Refresh,
        IconKind::Copy,
        IconKind::Lock,
        IconKind::Settings,
        IconKind::ArrowUp,
    ];
}

/// Forma geométrica en el space de 24×24.
#[derive(Debug, Clone, Copy)]
enum Shape {
    /// Polilínea (cerrada repitiendo el primer punto).
    Line {
        points: &'static [(f64, f64)],
        closed: bool,
    },
    /// Círculo de borde (anillo).
    Circle { cx: f64, cy: f64, r: f64 },
    /// Rectángulo de borde con esquinas redondeadas.
    Rect {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        radius: f64,
    },
}

/// Helpers de la tabla de formas (const para promover los arrays a `'static`).
const fn line(points: &'static [(f64, f64)]) -> Shape {
    Shape::Line {
        points,
        closed: false,
    }
}

const fn closed(points: &'static [(f64, f64)]) -> Shape {
    Shape::Line {
        points,
        closed: true,
    }
}

const PANEL: Shape = Shape::Rect {
    x0: 3.0,
    y0: 4.0,
    x1: 21.0,
    y1: 20.0,
    radius: 2.0,
};

/// Tabla de formas por icono (const para garantizar `'static`),
/// aproximando los trazados del concepto HTML con primitivas geométricas.
const SHAPES: [(IconKind, &[Shape]); 21] = [
    (
        IconKind::Logo,
        &[
            line(&[(4.0, 5.0), (11.0, 12.0), (4.0, 19.0)]),
            line(&[(14.0, 5.0), (11.0, 12.0), (14.0, 19.0)]),
            line(&[(16.0, 19.0), (21.0, 19.0)]),
        ],
    ),
    (
        IconKind::Terminal,
        &[
            line(&[(4.0, 6.0), (10.0, 12.0), (4.0, 18.0)]),
            line(&[(13.0, 18.0), (20.0, 18.0)]),
        ],
    ),
    (
        IconKind::Folder,
        &[closed(&[
            (3.0, 19.0),
            (3.0, 5.0),
            (9.0, 5.0),
            (11.0, 8.0),
            (21.0, 8.0),
            (21.0, 19.0),
        ])],
    ),
    (
        IconKind::FolderOpen,
        &[
            line(&[
                (3.0, 19.0),
                (3.0, 5.0),
                (9.0, 5.0),
                (11.0, 8.0),
                (20.0, 8.0),
                (20.0, 11.0),
            ]),
            closed(&[(3.0, 19.0), (7.0, 11.0), (22.0, 11.0), (18.0, 19.0)]),
        ],
    ),
    (
        IconKind::ChevronRight,
        &[line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)])],
    ),
    (
        IconKind::ChevronDown,
        &[line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)])],
    ),
    (
        IconKind::Plus,
        &[
            line(&[(12.0, 5.0), (12.0, 19.0)]),
            line(&[(5.0, 12.0), (19.0, 12.0)]),
        ],
    ),
    (
        IconKind::Close,
        &[
            line(&[(6.0, 6.0), (18.0, 18.0)]),
            line(&[(18.0, 6.0), (6.0, 18.0)]),
        ],
    ),
    (
        IconKind::SplitRight,
        &[PANEL, line(&[(12.0, 4.0), (12.0, 20.0)])],
    ),
    (
        IconKind::SplitDown,
        &[PANEL, line(&[(3.0, 12.0), (21.0, 12.0)])],
    ),
    (
        IconKind::PanelRight,
        &[PANEL, line(&[(15.0, 4.0), (15.0, 20.0)])],
    ),
    (
        IconKind::Search,
        &[
            Shape::Circle {
                cx: 11.0,
                cy: 11.0,
                r: 7.0,
            },
            line(&[(16.0, 16.0), (20.0, 20.0)]),
        ],
    ),
    (
        IconKind::GitBranch,
        &[
            Shape::Circle {
                cx: 6.0,
                cy: 5.0,
                r: 2.0,
            },
            Shape::Circle {
                cx: 6.0,
                cy: 19.0,
                r: 2.0,
            },
            Shape::Circle {
                cx: 18.0,
                cy: 7.0,
                r: 2.0,
            },
            line(&[(6.0, 7.0), (6.0, 17.0)]),
            line(&[(8.0, 15.0), (12.0, 15.0), (16.0, 12.0), (18.0, 9.0)]),
        ],
    ),
    (
        IconKind::File,
        &[
            closed(&[
                (5.0, 3.0),
                (14.0, 3.0),
                (19.0, 8.0),
                (19.0, 21.0),
                (5.0, 21.0),
            ]),
            line(&[(14.0, 3.0), (14.0, 8.0), (19.0, 8.0)]),
        ],
    ),
    (
        IconKind::Code,
        &[
            line(&[(8.0, 6.0), (2.0, 12.0), (8.0, 18.0)]),
            line(&[(16.0, 6.0), (22.0, 12.0), (16.0, 18.0)]),
            line(&[(14.0, 4.0), (10.0, 20.0)]),
        ],
    ),
    (
        IconKind::Sparkle,
        &[closed(&[
            (12.0, 2.0),
            (14.5, 9.5),
            (22.0, 12.0),
            (14.5, 14.5),
            (12.0, 22.0),
            (9.5, 14.5),
            (2.0, 12.0),
            (9.5, 9.5),
        ])],
    ),
    (
        IconKind::Refresh,
        &[
            line(&[(20.0, 7.0), (20.0, 12.0), (15.0, 12.0)]),
            line(&[(4.0, 17.0), (4.0, 12.0), (9.0, 12.0)]),
            line(&[
                (5.0, 9.0),
                (7.0, 6.0),
                (12.0, 4.0),
                (18.0, 5.0),
                (20.0, 8.0),
            ]),
            line(&[
                (19.0, 15.0),
                (17.0, 18.0),
                (12.0, 20.0),
                (6.0, 19.0),
                (4.0, 16.0),
            ]),
        ],
    ),
    (
        IconKind::Copy,
        &[
            Shape::Rect {
                x0: 8.0,
                y0: 8.0,
                x1: 20.0,
                y1: 20.0,
                radius: 2.0,
            },
            line(&[
                (16.0, 8.0),
                (16.0, 4.0),
                (4.0, 4.0),
                (4.0, 16.0),
                (8.0, 16.0),
            ]),
        ],
    ),
    (
        IconKind::Lock,
        &[
            Shape::Rect {
                x0: 5.0,
                y0: 10.0,
                x1: 19.0,
                y1: 21.0,
                radius: 2.0,
            },
            line(&[
                (8.0, 10.0),
                (8.0, 7.0),
                (9.0, 4.0),
                (12.0, 3.0),
                (15.0, 4.0),
                (16.0, 7.0),
                (16.0, 10.0),
            ]),
        ],
    ),
    (
        IconKind::Settings,
        &[
            Shape::Circle {
                cx: 12.0,
                cy: 12.0,
                r: 3.0,
            },
            closed(&[
                (10.0, 3.0),
                (14.0, 3.0),
                (15.0, 6.0),
                (18.0, 7.0),
                (21.0, 10.0),
                (21.0, 14.0),
                (18.0, 15.0),
                (17.0, 18.0),
                (14.0, 21.0),
                (10.0, 21.0),
                (9.0, 18.0),
                (6.0, 17.0),
                (3.0, 14.0),
                (3.0, 10.0),
                (6.0, 9.0),
                (7.0, 6.0),
            ]),
        ],
    ),
    (
        IconKind::ArrowUp,
        &[
            line(&[(12.0, 19.0), (12.0, 5.0)]),
            line(&[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)]),
        ],
    ),
];

fn shapes(kind: IconKind) -> &'static [Shape] {
    SHAPES
        .iter()
        .find(|(icon, _)| *icon == kind)
        .map_or(&[][..], |(_, shapes)| *shapes)
}

/// Intersección de un rectángulo con el clip y el framebuffer; bucles
/// acotados incluso con coordenadas extremas (la aritmética intermedia es
/// en `i64` y el recorte a `i32` sólo tras acotar).
fn clamp_rect_i64(
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    width: u32,
    height: u32,
    clip: Clip,
) -> (i32, i32, i32, i32) {
    let (mut x0, mut y0, mut x1, mut y1) = (x0, y0, x1, y1);
    if let Some((cx0, cy0, cx1, cy1)) = clip {
        x0 = x0.max(cx0 as i64);
        y0 = y0.max(cy0 as i64);
        x1 = x1.min(cx1 as i64);
        y1 = y1.min(cy1 as i64);
    }
    x0 = x0.max(0);
    y0 = y0.max(0);
    x1 = x1.min(width as i64).min(i32::MAX as i64);
    y1 = y1.min(height as i64).min(i32::MAX as i64);
    if x1 <= x0 || y1 <= y0 {
        return (0, 0, 0, 0);
    }
    (x0 as i32, y0 as i32, x1 as i32, y1 as i32)
}

fn clamp_rect(
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: u32,
    height: u32,
    clip: Clip,
) -> (i32, i32, i32, i32) {
    clamp_rect_i64(
        x0 as i64, y0 as i64, x1 as i64, y1 as i64, width, height, clip,
    )
}

/// Un píxel opaco `0x00RRGGBB`, acotado al clip y al framebuffer.
pub fn put_pixel(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    color: u32,
    clip: Clip,
) {
    if let Some((cx0, cy0, cx1, cy1)) = clip
        && (x < cx0 || y < cy0 || x >= cx1 || y >= cy1)
    {
        return;
    }
    if x < 0 || y < 0 {
        return;
    }
    let (ux, uy) = (x as u32, y as u32);
    if ux >= width || uy >= height {
        return;
    }
    let Some(idx) = (uy as usize)
        .checked_mul(width as usize)
        .and_then(|row| row.checked_add(ux as usize))
    else {
        return;
    };
    if let Some(slot) = pixels.get_mut(idx) {
        *slot = color & 0x00FF_FFFF;
    }
}

/// ¿El centro del píxel `(x, y)` cae dentro del rectángulo redondeado
/// (exclusivo en x1/y1, radio acotado a la mitad del lado menor)?
fn rounded_inside(x: f64, y: f64, x0: f64, y0: f64, x1: f64, y1: f64, radius: f64) -> bool {
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0.0 || h <= 0.0 {
        return false;
    }
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let cx = x0 + w / 2.0;
    let cy = y0 + h / 2.0;
    let qx = (x - cx).abs() - (w / 2.0 - r);
    let qy = (y - cy).abs() - (h / 2.0 - r);
    let qx = qx.max(0.0);
    let qy = qy.max(0.0);
    qx * qx + qy * qy <= r * r
}

/// Rectángulo redondeado relleno (esquinas acotadas; clip respetado).
#[allow(clippy::too_many_arguments)]
pub fn fill_rounded_rect(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    color: u32,
    clip: Clip,
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (cx0, cy0, cx1, cy1) = clamp_rect(x0, y0, x1, y1, width, height, clip);
    let fx0 = x0 as f64;
    let fy0 = y0 as f64;
    let fx1 = x1 as f64;
    let fy1 = y1 as f64;
    let r = radius as f64;
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            if rounded_inside(x as f64 + 0.5, y as f64 + 0.5, fx0, fy0, fx1, fy1, r) {
                put_pixel(pixels, width, height, x, y, color, clip);
            }
        }
    }
}

/// Rectángulo redondeado soleado de `thickness` píxeles (el centro queda
/// hueco; clip respetado).
#[allow(clippy::too_many_arguments)]
pub fn stroke_rounded_rect(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    thickness: i32,
    color: u32,
    clip: Clip,
) {
    if thickness <= 0 || x1 <= x0 || y1 <= y0 {
        return;
    }
    let (cx0, cy0, cx1, cy1) = clamp_rect(x0, y0, x1, y1, width, height, clip);
    let t = thickness as f64;
    let fx0 = x0 as f64;
    let fy0 = y0 as f64;
    let fx1 = x1 as f64;
    let fy1 = y1 as f64;
    let r = radius as f64;
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            let px = x as f64 + 0.5;
            let py = y as f64 + 0.5;
            let outside = !rounded_inside(px, py, fx0, fy0, fx1, fy1, r);
            let inside_hole = !rounded_inside(px, py, fx0 + t, fy0 + t, fx1 - t, fy1 - t, r - t);
            if !outside && inside_hole {
                put_pixel(pixels, width, height, x, y, color, clip);
            }
        }
    }
}

/// Distancia del punto al segmento (centros de píxel).
fn segment_distance(px: f64, py: f64, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return ((px - x0).powi(2) + (py - y0).powi(2)).sqrt();
    }
    let t = (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0);
    let qx = x0 + t * dx;
    let qy = y0 + t * dy;
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

/// Línea nítida de `thickness` píxeles entre dos puntos (clip respetado).
#[allow(clippy::too_many_arguments)]
pub fn draw_line_px(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    thickness: i32,
    color: u32,
    clip: Clip,
) {
    if thickness <= 0 {
        return;
    }
    let half = thickness as f64 / 2.0;
    let pad = (half.ceil() as i64) + 1;
    let (min_x, max_x) = ((x0 as i64).min(x1 as i64), (x0 as i64).max(x1 as i64));
    let (min_y, max_y) = ((y0 as i64).min(y1 as i64), (y0 as i64).max(y1 as i64));
    let (cx0, cy0, cx1, cy1) = clamp_rect_i64(
        min_x - pad,
        min_y - pad,
        max_x + pad + 1,
        max_y + pad + 1,
        width,
        height,
        clip,
    );
    let fx0 = x0 as f64 + 0.5;
    let fy0 = y0 as f64 + 0.5;
    let fx1 = x1 as f64 + 0.5;
    let fy1 = y1 as f64 + 0.5;
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            if segment_distance(x as f64 + 0.5, y as f64 + 0.5, fx0, fy0, fx1, fy1) <= half {
                put_pixel(pixels, width, height, x, y, color, clip);
            }
        }
    }
}

/// Grosor de trazo del icono: 1 px hasta 24 px de tamaño, 2 px a partir de
/// ahí (proporción del stroke del concepto).
fn icon_thickness(size: i32) -> i32 {
    ((size as f64) / 16.0).round().max(1.0) as i32
}

/// Dibuja el icono `kind` en `[x, x+size) × [y, y+size)` píxeles físicos,
/// escalando el space de 24×24. Acotado al clip y al framebuffer.
#[allow(clippy::too_many_arguments)]
pub fn draw_icon(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    kind: IconKind,
    x: i32,
    y: i32,
    size: i32,
    color: u32,
    clip: Clip,
) {
    if size <= 0 {
        return;
    }
    let scale = size as f64 / VIEWBOX;
    let thickness = icon_thickness(size);
    // Proyección al space del icono: los extremos se acotan a `[0, max]`
    // para que el redondeo nunca salga del rectángulo pedido.
    let project = |px: f64, py: f64, max: i32| -> (i32, i32) {
        let limit = max as f64;
        (
            x.saturating_add((px * scale).round().clamp(0.0, limit) as i32),
            y.saturating_add((py * scale).round().clamp(0.0, limit) as i32),
        )
    };
    for shape in shapes(kind) {
        match *shape {
            Shape::Line { points, closed } => {
                let count = points.len();
                if count < 2 {
                    continue;
                }
                let segments = if closed { count } else { count - 1 };
                for index in 0..segments {
                    let (ax, ay) = project(points[index].0, points[index].1, size - 1);
                    let (bx, by) = project(
                        points[(index + 1) % count].0,
                        points[(index + 1) % count].1,
                        size - 1,
                    );
                    draw_line_px(
                        pixels, width, height, ax, ay, bx, by, thickness, color, clip,
                    );
                }
            }
            Shape::Circle { cx, cy, r } => {
                let center_x = x as f64 + cx * scale;
                let center_y = y as f64 + cy * scale;
                let radius = r * scale;
                let outer = radius + thickness as f64 / 2.0 + 1.0;
                let (cx0, cy0, cx1, cy1) = clamp_rect_i64(
                    (center_x - outer).floor() as i64,
                    (center_y - outer).floor() as i64,
                    (center_x + outer).ceil() as i64,
                    (center_y + outer).ceil() as i64,
                    width,
                    height,
                    clip,
                );
                for py in cy0..cy1 {
                    for px in cx0..cx1 {
                        let dx = px as f64 + 0.5 - center_x;
                        let dy = py as f64 + 0.5 - center_y;
                        let dist = (dx * dx + dy * dy).sqrt();
                        if (dist - radius).abs() <= thickness as f64 / 2.0 {
                            put_pixel(pixels, width, height, px, py, color, clip);
                        }
                    }
                }
            }
            Shape::Rect {
                x0: rx0,
                y0: ry0,
                x1: rx1,
                y1: ry1,
                radius,
            } => {
                let (px0, py0) = project(rx0, ry0, size);
                let (px1, py1) = project(rx1, ry1, size);
                stroke_rounded_rect(
                    pixels,
                    width,
                    height,
                    px0,
                    py0,
                    px1,
                    py1,
                    (radius * scale).round() as i32,
                    thickness,
                    color,
                    clip,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: u32 = 0x010203;
    const FG: u32 = 0xF5F0FA;
    const SIDE: u32 = 128;

    fn buffer() -> (Vec<u32>, u32, u32) {
        (vec![BG; (SIDE * SIDE) as usize], SIDE, SIDE)
    }

    fn pixel(pixels: &[u32], x: u32, y: u32) -> u32 {
        pixels[(y * SIDE + x) as usize]
    }

    /// La tabla cubre todos los `IconKind` (sin entradas faltantes).
    #[test]
    fn tabla_cubre_todos_los_iconos() {
        assert_eq!(SHAPES.len(), IconKind::ALL.len());
        for kind in IconKind::ALL {
            assert!(!shapes(kind).is_empty(), "{kind:?} sin formas");
        }
    }

    /// Cada icono pinta al menos un píxel y todos quedan dentro de su
    /// rectángulo, en varios tamaños.
    #[test]
    fn cada_icon_pinta_dentro_de_su_rectangulo() {
        for kind in IconKind::ALL {
            for size in [4, 6, 8, 12, 16, 24, 32, 48, 64] {
                let (mut pixels, width, height) = buffer();
                draw_icon(&mut pixels, width, height, kind, 10, 10, size, FG, None);
                let mut painted = 0usize;
                for (index, &value) in pixels.iter().enumerate() {
                    if value != FG {
                        continue;
                    }
                    painted += 1;
                    let x = (index as u32 % SIDE) as i32;
                    let y = (index as u32 / SIDE) as i32;
                    assert!(
                        (10..10 + size).contains(&x) && (10..10 + size).contains(&y),
                        "{kind:?} tamaño {size}: píxel fuera ({x}, {y})"
                    );
                }
                assert!(painted > 0, "{kind:?} tamaño {size} no pintó píxeles");
            }
        }
    }

    /// El clip se respeta: solo se pinta dentro de él, y un clip que no
    /// intersecta el icono no pinta nada.
    #[test]
    fn icon_respeta_el_clip() {
        for kind in IconKind::ALL {
            let (mut pixels, width, height) = buffer();
            let clip = Some((10, 10, 26, 42));
            draw_icon(&mut pixels, width, height, kind, 10, 10, 32, FG, clip);
            for (index, &value) in pixels.iter().enumerate() {
                if value != FG {
                    continue;
                }
                let x = (index as u32 % SIDE) as i32;
                let y = (index as u32 / SIDE) as i32;
                assert!(
                    (10..26).contains(&x) && (10..42).contains(&y),
                    "{kind:?}: píxel fuera del clip ({x}, {y})"
                );
            }
            let (mut pixels, width, height) = buffer();
            draw_icon(
                &mut pixels,
                width,
                height,
                kind,
                40,
                40,
                32,
                FG,
                Some((0, 0, 10, 10)),
            );
            assert!(
                pixels.iter().all(|&value| value == BG),
                "{kind:?}: clip sin intersección pintó píxeles"
            );
        }
    }

    /// Coordenadas extremas (negativas, fuera del framebuffer, tamaños
    /// absurdos) sin pánicos ni overflows.
    #[test]
    fn icon_acotado_sin_panicos() {
        for kind in IconKind::ALL {
            let (mut pixels, width, height) = buffer();
            draw_icon(&mut pixels, width, height, kind, -12, -12, 32, FG, None);
            draw_icon(&mut pixels, width, height, kind, 120, 120, 32, FG, None);
            draw_icon(&mut pixels, width, height, kind, 0, 0, 0, FG, None);
            draw_icon(&mut pixels, width, height, kind, 0, 0, -5, FG, None);
            draw_icon(
                &mut pixels,
                width,
                height,
                kind,
                i32::MAX - 4,
                i32::MAX - 4,
                32,
                FG,
                None,
            );
            draw_icon(&mut pixels, width, height, kind, 0, 0, 100_000, FG, None);
            assert!(pixels.iter().all(|&value| value == BG || value == FG));
        }
        let (mut pixels, width, height) = buffer();
        fill_rounded_rect(
            &mut pixels,
            width,
            height,
            -50,
            -50,
            1000,
            1000,
            8,
            FG,
            None,
        );
        stroke_rounded_rect(
            &mut pixels,
            width,
            height,
            i32::MIN / 2,
            i32::MIN / 2,
            i32::MAX / 2,
            i32::MAX / 2,
            3,
            1,
            FG,
            None,
        );
        draw_line_px(
            &mut pixels,
            width,
            height,
            i32::MIN,
            i32::MIN,
            i32::MAX,
            i32::MAX,
            3,
            FG,
            None,
        );
        assert!(pixels.contains(&FG));
        assert!(pixels.iter().all(|&value| value == BG || value == FG));
    }

    /// Las primitivas respetan el clip y las esquinas redondeadas.
    #[test]
    fn primitivas_acotadas_y_redondeadas() {
        let (mut pixels, width, height) = buffer();
        fill_rounded_rect(&mut pixels, width, height, 10, 10, 30, 30, 6, FG, None);
        assert_eq!(pixel(&pixels, 20, 20), FG);
        assert_eq!(
            pixel(&pixels, 10, 10),
            BG,
            "la esquina debe quedar recortada"
        );
        assert_eq!(pixel(&pixels, 10, 20), FG);

        let (mut pixels, width, height) = buffer();
        stroke_rounded_rect(&mut pixels, width, height, 10, 10, 30, 30, 6, 2, FG, None);
        assert_eq!(pixel(&pixels, 20, 20), BG, "el centro queda hueco");
        assert_eq!(pixel(&pixels, 10, 20), FG, "borde izquierdo pintado");
        assert_eq!(pixel(&pixels, 20, 10), FG, "borde superior pintado");
        assert_eq!(pixel(&pixels, 10, 10), BG, "esquina recortada");

        let (mut pixels, width, height) = buffer();
        draw_line_px(&mut pixels, width, height, 5, 10, 25, 10, 1, FG, None);
        for x in 5..25 {
            assert_eq!(pixel(&pixels, x, 10), FG);
        }
        assert_eq!(pixel(&pixels, 5, 9), BG, "línea de 1 px nítida");
        assert_eq!(pixel(&pixels, 5, 11), BG);

        let (mut pixels, width, height) = buffer();
        fill_rounded_rect(
            &mut pixels,
            width,
            height,
            0,
            0,
            16,
            16,
            4,
            FG,
            Some((4, 4, 16, 16)),
        );
        assert_eq!(pixel(&pixels, 0, 0), BG, "fuera del clip");
        assert_eq!(pixel(&pixels, 8, 8), FG, "dentro del clip");
    }
}
