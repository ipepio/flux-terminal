//! Geometría de paneles para los splits visibles (P2.2b): el layout en
//! celdas que entrega [`flux_workspace`] se convierte a rectángulos en
//! píxeles físicos con cotas mínimas, hit-test por panel y celdas relativas a
//! cada panel (la selección y el puntero son relativos al panel, no al
//! framebuffer).
//!
//! Los bordes se redondean con la misma función en ambos paneles vecinos, así
//! las seams no se solapan ni dejan huecos; las celdas del renderer pueden
//! cruzar el borde en fracciones de píxel y el recorte del renderer las
//! interseca.

use std::collections::HashMap;

use flux_workspace::{Direction, Rect, SessionId, SplitDivider, SplitId};

use crate::renderer::CellMetrics;
use crate::selection;

/// Cotas mínimas de un panel en celdas: por debajo el panel se oculta (sin
/// resize destructivo de su PTY) y la selección se cancela.
pub const MIN_PANE_COLS: usize = 4;
pub const MIN_PANE_ROWS: usize = 2;

/// Rectángulo en píxeles físicos del framebuffer (exclusivo en x1/y1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PixelRect {
    /// ¿Contiene una posición física entera?
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    /// ¿Interseca un rectángulo de celda (exclusivo en x1/y1)?
    pub fn intersects(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
        x0 < self.x1 && self.x0 < x1 && y0 < self.y1 && self.y0 < y1
    }
}

/// Zona de arrastre y recorrido del corte, en píxeles físicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelDivider {
    pub split_id: SplitId,
    pub direction: Direction,
    pub hit_rect: PixelRect,
    pub track_start: i32,
    pub track_end: i32,
}

pub const DIVIDER_HIT_HALF_PX: i32 = 4;

pub fn dividers_in_rect(
    dividers: &[SplitDivider],
    origin_x: i32,
    origin_y: i32,
    metrics: &CellMetrics,
) -> Vec<PixelDivider> {
    let x = |n: u32| origin_x + (n as f32 * metrics.cell_width.max(1.0)).round() as i32;
    let y = |n: u32| origin_y + (n as f32 * metrics.cell_height.max(1.0)).round() as i32;
    let half = DIVIDER_HIT_HALF_PX;
    dividers
        .iter()
        .map(|div| {
            let parent = div.parent;
            let (x0, x1) = (x(parent.x), x(parent.x + parent.w));
            let (y0, y1) = (y(parent.y), y(parent.y + parent.h));
            let (hit_rect, track_start, track_end) = match div.direction {
                Direction::Horizontal => {
                    let seam = x(div.pos);
                    (
                        PixelRect {
                            x0: seam - half,
                            y0,
                            x1: seam + half,
                            y1,
                        },
                        x0,
                        x1,
                    )
                }
                Direction::Vertical => {
                    let seam = y(div.pos);
                    (
                        PixelRect {
                            x0,
                            y0: seam - half,
                            x1,
                            y1: seam + half,
                        },
                        y0,
                        y1,
                    )
                }
            };
            PixelDivider {
                split_id: div.split_id,
                direction: div.direction,
                hit_rect,
                track_start,
                track_end,
            }
        })
        .collect()
}

pub fn divider_at(dividers: &[PixelDivider], x: i32, y: i32) -> Option<PixelDivider> {
    dividers
        .iter()
        .copied()
        .find(|div| div.hit_rect.contains(x, y))
}

pub fn ratio_for_pointer(div: &PixelDivider, x: i32, y: i32) -> u16 {
    let coord = match div.direction {
        Direction::Horizontal => x,
        Direction::Vertical => y,
    };
    let span = i64::from(div.track_end) - i64::from(div.track_start);
    if span <= 0 {
        return 500;
    }
    ((i64::from(coord) - i64::from(div.track_start)) * 1000 / span).clamp(150, 850) as u16
}

/// Panel de un split: sesión, rectángulo en píxeles y cotas en celdas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pane {
    pub session: SessionId,
    pub outer_rect: PixelRect,
    pub header_rect: Option<PixelRect>,
    pub rect: PixelRect,
    pub cols: usize,
    pub rows: usize,
}

impl Pane {
    /// Panel lo bastante grande como para pintarse y recibir resize.
    pub fn visible(&self) -> bool {
        self.cols >= MIN_PANE_COLS && self.rows >= MIN_PANE_ROWS
    }

    /// ¿Contiene una posición física (píxeles de `PhysicalPosition`)?
    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.outer_rect.contains(x.floor() as i32, y.floor() as i32)
    }
}

/// Convierte el layout en celdas del workspace a paneles en píxeles físicos.
///
/// Los bordes comparten función de redondeo entre paneles vecinos (seams
/// exactas, sin solapes ni huecos).
#[cfg(test)]
pub fn panes_from_layout(layout: &[(SessionId, Rect)], metrics: &CellMetrics) -> Vec<Pane> {
    panes_from_layout_in_rect(layout, 0, 0, 0, metrics)
}

/// Desplaza el layout al área útil y reserva cabecera solo si caben las filas mínimas.
pub fn panes_from_layout_in_rect(
    layout: &[(SessionId, Rect)],
    origin_x: i32,
    origin_y: i32,
    header_h: i32,
    metrics: &CellMetrics,
) -> Vec<Pane> {
    let cw = metrics.cell_width.max(1.0);
    let ch = metrics.cell_height.max(1.0);
    let row_h = ch as i32;
    layout
        .iter()
        .map(|(session, cells)| {
            let outer_rect = PixelRect {
                x0: origin_x + (cells.x as f32 * cw).round() as i32,
                y0: origin_y + (cells.y as f32 * ch).round() as i32,
                x1: origin_x + ((cells.x + cells.w) as f32 * cw).round() as i32,
                y1: origin_y + ((cells.y + cells.h) as f32 * ch).round() as i32,
            };
            let (header_rect, rect, rows) = if header_h > 0
                && outer_rect.y1 - outer_rect.y0 >= header_h + MIN_PANE_ROWS as i32 * row_h
            {
                let boundary = outer_rect.y0 + header_h;
                let header = PixelRect {
                    y1: boundary,
                    ..outer_rect
                };
                let grid = PixelRect {
                    y0: boundary,
                    ..outer_rect
                };
                let rows = ((grid.y1 - grid.y0) as f32 / ch).floor().max(0.0) as usize;
                (Some(header), grid, rows)
            } else {
                (None, outer_rect, cells.h as usize)
            };
            Pane {
                session: *session,
                outer_rect,
                header_rect,
                rect,
                cols: cells.w as usize,
                rows,
            }
        })
        .collect()
}

/// Subtract inside each shared seam, leaving the divider's center and the
/// workspace's outer edges in place. Padding belongs to the terminal grid,
/// not the panel header, so selection and resize use the same inset.
#[allow(clippy::too_many_arguments)]
pub fn apply_spacing(
    panes: &mut [Pane],
    layout: &[(SessionId, Rect)],
    cols: u32,
    rows: u32,
    padding: u16,
    gap: u16,
    metrics: &CellMetrics,
) {
    if padding == 0 && gap == 0 {
        return;
    }
    let gap = i32::from(gap);
    let pad = i32::from(padding);
    fn inset(rect: PixelRect, left: i32, top: i32, right: i32, bottom: i32) -> PixelRect {
        let x0 = (rect.x0 + left).min(rect.x1);
        let y0 = (rect.y0 + top).min(rect.y1);
        PixelRect {
            x0,
            y0,
            x1: (rect.x1 - right).max(x0),
            y1: (rect.y1 - bottom).max(y0),
        }
    }
    for (pane, (_, cells)) in panes.iter_mut().zip(layout) {
        let left = if cells.x == 0 { 0 } else { gap / 2 };
        let top = if cells.y == 0 { 0 } else { gap / 2 };
        let right = if cells.x + cells.w == cols {
            0
        } else {
            (gap + 1) / 2
        };
        let bottom = if cells.y + cells.h == rows {
            0
        } else {
            (gap + 1) / 2
        };
        pane.outer_rect = inset(pane.outer_rect, left, top, right, bottom);
        if let Some(header) = &mut pane.header_rect {
            *header = inset(*header, left, top, right, 0);
        }
        let body_top = if pane.header_rect.is_some() { 0 } else { top };
        pane.rect = inset(
            pane.rect,
            left + pad,
            body_top + pad,
            right + pad,
            bottom + pad,
        );
        if left + right + pad > 0 {
            pane.cols = (((pane.rect.x1 - pane.rect.x0) as f32) / metrics.cell_width.max(1.0))
                .floor() as usize;
        }
        if top + bottom + pad > 0 {
            pane.rows = (((pane.rect.y1 - pane.rect.y0) as f32) / metrics.cell_height.max(1.0))
                .floor() as usize;
        }
    }
}

/// Panel bajo una posición física del puntero; `None` fuera de todos los
/// paneles (incluidos los ocultos: no se hit-testean).
pub fn pane_at(panes: &[Pane], x: f64, y: f64) -> Option<&Pane> {
    panes
        .iter()
        .find(|pane| pane.visible() && pane.contains(x, y))
}

/// Plan de resize: solo hojas visibles y solo de tamaño nuevo (geometría por
/// sesión); devuelve `(sesión, cols, rows)` a redimensionar.
pub fn resize_plan(
    panes: &[Pane],
    prev: &HashMap<SessionId, (usize, usize)>,
) -> Vec<(SessionId, usize, usize)> {
    panes
        .iter()
        .filter(|p| p.visible())
        .filter(|p| prev.get(&p.session) != Some(&(p.cols, p.rows)))
        .map(|p| (p.session, p.cols, p.rows))
        .collect()
}

/// Celda bajo una posición física relativa al panel (coords de selección y
/// de hit-test por panel); `None` fuera del grid del panel.
pub fn cell_in_pane(
    pane: &Pane,
    x: f64,
    y: f64,
    metrics: &CellMetrics,
) -> Option<selection::Position> {
    selection::cell_at_point(
        x - pane.rect.x0 as f64,
        y - pane.rect.y0 as f64,
        metrics.cell_width as f64,
        metrics.cell_height as f64,
        pane.cols,
        pane.rows,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flux_workspace::SessionId;

    fn metrics() -> CellMetrics {
        // Métricas deterministas para las pruebas de geometría.
        CellMetrics {
            cell_width: 10.0,
            cell_height: 20.0,
        }
    }

    fn sid(n: u64) -> SessionId {
        // Los IDs son newtype con campo privado: se toman de un workspace.
        let mut ws = flux_workspace::Workspace::new();
        for _ in 0..n {
            ws.create_tab(std::path::PathBuf::from("/tmp")).unwrap();
        }
        ws.focused_session().unwrap()
    }

    #[test]
    fn divisores_en_pixeles_con_origen_y_redondeo() {
        let mut ws = flux_workspace::Workspace::new();
        ws.create_tab("/tmp".into()).unwrap();
        let right = ws.split_focused(Direction::Horizontal).unwrap();
        ws.focus_session(right).unwrap();
        ws.split_focused(Direction::Vertical).unwrap();
        let cells = ws.tabs()[0].dividers(11, 9);
        let metrics = CellMetrics {
            cell_width: 10.5,
            cell_height: 20.25,
        };
        let dividers = dividers_in_rect(&cells, 7, 13, &metrics);
        let h = dividers[0];
        let v = dividers[1];
        assert_eq!(h.split_id, cells[0].split_id);
        assert_eq!(v.split_id, cells[1].split_id);
        assert_eq!(
            h.hit_rect,
            PixelRect {
                x0: 56,
                y0: 13,
                x1: 64,
                y1: 195
            }
        );
        assert_eq!(
            v.hit_rect,
            PixelRect {
                x0: 60,
                y0: 90,
                x1: 123,
                y1: 98
            }
        );
        assert_eq!((h.track_start, h.track_end), (7, 123));
        assert_eq!((v.track_start, v.track_end), (13, 195));
        assert_eq!(divider_at(&dividers, 56, 13), Some(h));
        assert_eq!(divider_at(&dividers, 64, 90), Some(v));
        assert_eq!(divider_at(&dividers, 64, 98), None);
        assert_eq!(ratio_for_pointer(&h, 36, 0), 250);
        assert_eq!(ratio_for_pointer(&v, 0, 104), 500);
        assert_eq!(ratio_for_pointer(&h, i32::MIN, 0), 150);
        assert_eq!(ratio_for_pointer(&v, 0, i32::MAX), 850);
        assert_eq!(
            ratio_for_pointer(
                &PixelDivider {
                    track_end: v.track_start,
                    ..v
                },
                0,
                0
            ),
            500
        );
    }

    #[test]
    fn layout_desplazado_con_cabecera_y_grid_separados() {
        let m = metrics();
        let layout = [
            (
                sid(1),
                Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 5,
                },
            ),
            (
                sid(2),
                Rect {
                    x: 0,
                    y: 5,
                    w: 10,
                    h: 2,
                },
            ),
        ];
        let panes = panes_from_layout_in_rect(&layout, 7, 30, 24, &m);
        let pane = &panes[0];
        assert_eq!(
            pane.outer_rect,
            PixelRect {
                x0: 7,
                y0: 30,
                x1: 107,
                y1: 130
            }
        );
        assert_eq!(
            pane.header_rect,
            Some(PixelRect {
                y1: 54,
                ..pane.outer_rect
            })
        );
        assert_eq!(
            pane.rect,
            PixelRect {
                y0: 54,
                ..pane.outer_rect
            }
        );
        assert_eq!(pane.rows, 3);
        assert_eq!(pane_at(&panes, 8.0, 53.0), Some(pane));
        assert_eq!(cell_in_pane(pane, 8.0, 53.0, &m), None);
        assert_eq!(
            cell_in_pane(pane, 8.0, 54.0, &m),
            Some(selection::Position { row: 0, col: 0 })
        );
        let small = &panes[1];
        assert_eq!(small.outer_rect.y0, pane.outer_rect.y1);
        assert_eq!(small.header_rect, None);
        assert_eq!(small.rect, small.outer_rect);
        assert_eq!(small.rows, 2);
    }

    /// Layout horizontal: dos paneles lado a lado con seam exacta (sin
    /// solape ni hueco) y cotas en celdas.
    #[test]
    fn spacing_insets_the_grid_and_keeps_shared_seam_centered() {
        let metrics = CellMetrics {
            cell_width: 8.0,
            cell_height: 16.0,
        };
        let layout = [
            (
                sid(1),
                Rect {
                    x: 0,
                    y: 0,
                    w: 20,
                    h: 10,
                },
            ),
            (
                sid(2),
                Rect {
                    x: 20,
                    y: 0,
                    w: 20,
                    h: 10,
                },
            ),
        ];
        let mut panes = panes_from_layout_in_rect(&layout, 0, 0, 24, &metrics);
        apply_spacing(&mut panes, &layout, 40, 10, 4, 6, &metrics);
        assert_eq!((panes[0].outer_rect.x0, panes[1].outer_rect.x1), (0, 320));
        assert_eq!((panes[0].outer_rect.x1, panes[1].outer_rect.x0), (157, 163));
        assert_eq!(panes[0].rect.y0, panes[0].header_rect.unwrap().y1 + 4);
        assert_eq!((panes[0].cols, panes[0].rows), (18, 8));
        assert!(cell_in_pane(&panes[0], 1.0, 29.0, &metrics).is_none());
        assert!(cell_in_pane(&panes[0], 4.0, 29.0, &metrics).is_some());
    }

    #[test]
    fn paneles_horizontales_seam_exacta() {
        let m = metrics();
        let a = sid(1);
        let b = sid(2);
        let layout = vec![
            (
                a,
                Rect {
                    x: 0,
                    y: 0,
                    w: 50,
                    h: 30,
                },
            ),
            (
                b,
                Rect {
                    x: 50,
                    y: 0,
                    w: 50,
                    h: 30,
                },
            ),
        ];
        let panes = panes_from_layout(&layout, &m);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].rect.x1, panes[1].rect.x0);
        assert_eq!(
            panes[0].rect,
            PixelRect {
                x0: 0,
                y0: 0,
                x1: 500,
                y1: 600
            }
        );
        assert_eq!(
            panes[1].rect,
            PixelRect {
                x0: 500,
                y0: 0,
                x1: 1000,
                y1: 600
            }
        );
        assert!(panes[0].visible() && panes[1].visible());
    }

    /// Layout vertical: paneles apilados con seam exacta.
    #[test]
    fn paneles_verticales_seam_exacta() {
        let m = metrics();
        let a = sid(1);
        let b = sid(2);
        let layout = vec![
            (
                a,
                Rect {
                    x: 0,
                    y: 0,
                    w: 40,
                    h: 15,
                },
            ),
            (
                b,
                Rect {
                    x: 0,
                    y: 15,
                    w: 40,
                    h: 15,
                },
            ),
        ];
        let panes = panes_from_layout(&layout, &m);
        assert_eq!(panes[0].rect.y1, panes[1].rect.y0);
        assert_eq!(
            panes[0].rect,
            PixelRect {
                x0: 0,
                y0: 0,
                x1: 400,
                y1: 300
            }
        );
        assert_eq!(
            panes[1].rect,
            PixelRect {
                x0: 0,
                y0: 300,
                x1: 400,
                y1: 600
            }
        );
    }

    /// Panel demasiado pequeño se marca oculto (cotas mínimas).
    #[test]
    fn panel_pequeno_oculto() {
        let m = metrics();
        let a = sid(1);
        let layout = vec![(
            a,
            Rect {
                x: 0,
                y: 0,
                w: 3,
                h: 30,
            },
        )];
        let panes = panes_from_layout(&layout, &m);
        assert!(!panes[0].visible());
        let layout = vec![(
            a,
            Rect {
                x: 0,
                y: 0,
                w: 40,
                h: 1,
            },
        )];
        let panes = panes_from_layout(&layout, &m);
        assert!(!panes[0].visible());
        let layout = vec![(
            a,
            Rect {
                x: 0,
                y: 0,
                w: 4,
                h: 2,
            },
        )];
        let panes = panes_from_layout(&layout, &m);
        assert!(panes[0].visible());
    }

    /// Hit-test por panel: acierto dentro del rectángulo, fallo fuera y en
    /// paneles ocultos.
    #[test]
    fn hit_test_por_panel() {
        let m = metrics();
        let a = sid(1);
        let b = sid(2);
        let layout = vec![
            (
                a,
                Rect {
                    x: 0,
                    y: 0,
                    w: 50,
                    h: 30,
                },
            ),
            (
                b,
                Rect {
                    x: 50,
                    y: 0,
                    w: 50,
                    h: 30,
                },
            ),
        ];
        let panes = panes_from_layout(&layout, &m);
        assert_eq!(pane_at(&panes, 0.0, 0.0).map(|p| p.session), Some(a));
        assert_eq!(pane_at(&panes, 499.0, 599.0).map(|p| p.session), Some(a));
        assert_eq!(pane_at(&panes, 500.0, 0.0).map(|p| p.session), Some(b));
        assert_eq!(pane_at(&panes, 1000.0, 0.0), None);
        assert_eq!(pane_at(&panes, 0.0, 600.0), None);
        // Panel oculto: no se hit-testea.
        let small = vec![(
            a,
            Rect {
                x: 0,
                y: 0,
                w: 3,
                h: 30,
            },
        )];
        let panes = panes_from_layout(&small, &m);
        assert_eq!(pane_at(&panes, 10.0, 10.0), None);
    }

    /// El plan de resize solo alcanza hojas visibles y solo de tamaño
    /// nuevo.
    #[test]
    fn resize_plan_solo_visibles_y_tamano_nuevo() {
        let a = sid(1);
        let b = sid(2);
        let c = sid(3);
        let panes = panes_from_layout(
            &[
                (
                    a,
                    Rect {
                        x: 0,
                        y: 0,
                        w: 10,
                        h: 2,
                    },
                ),
                // Demasiado pequeño: oculto, no se redimensiona.
                (
                    b,
                    Rect {
                        x: 0,
                        y: 2,
                        w: 1,
                        h: 1,
                    },
                ),
                // Visible con geometría nueva.
                (
                    c,
                    Rect {
                        x: 10,
                        y: 0,
                        w: 10,
                        h: 2,
                    },
                ),
            ],
            &metrics(),
        );
        let mut prev = HashMap::new();
        prev.insert(a, (10, 2)); // igual: no se redimensiona.
        prev.insert(b, (1, 0));
        let plan = resize_plan(&panes, &prev);
        assert_eq!(plan, vec![(c, 10, 2)]);
        // Geometría nueva en `a`: sí se redimensiona.
        prev.insert(a, (8, 2));
        let plan = resize_plan(&panes, &prev);
        assert_eq!(plan, vec![(a, 10, 2), (c, 10, 2)]);
    }

    /// Celdas relativas al panel: el origen es la esquina del panel y fuera
    /// del grid del panel no hay celda.
    #[test]
    fn celdas_relativas_al_panel() {
        let m = metrics();
        let a = sid(1);
        let layout = vec![(
            a,
            Rect {
                x: 50,
                y: 0,
                w: 50,
                h: 30,
            },
        )];
        let panes = panes_from_layout(&layout, &m);
        let pane = &panes[0];
        // Esquina del panel => celda (0, 0).
        let pos = cell_in_pane(pane, 500.0, 0.0, &m).unwrap();
        assert_eq!((pos.col, pos.row), (0, 0));
        // Una celda y media dentro => columna 1.
        let pos = cell_in_pane(pane, 515.0, 5.0, &m).unwrap();
        assert_eq!((pos.col, pos.row), (1, 0));
        // Fuera del grid del panel (derecha/abajo): None.
        assert!(cell_in_pane(pane, 1000.0, 0.0, &m).is_none());
        assert!(cell_in_pane(pane, 500.0, 600.0, &m).is_none());
        // Izquierda del panel: None (coords relativas negativas).
        assert!(cell_in_pane(pane, 490.0, 0.0, &m).is_none());
    }

    /// `PixelRect::intersects` y `contains` en bordes.
    #[test]
    fn rect_bordes() {
        let r = PixelRect {
            x0: 10,
            y0: 10,
            x1: 20,
            y1: 20,
        };
        assert!(r.contains(10, 10));
        assert!(!r.contains(20, 10));
        assert!(!r.contains(9, 10));
        assert!(r.intersects(5, 5, 11, 11));
        assert!(!r.intersects(20, 5, 30, 11));
        assert!(!r.intersects(5, 20, 15, 25));
    }

    /// El layout del workspace entrega rectángulos en celdas contiguos: la
    /// conversión no solapa ni deja huecos entre paneles vecinos.
    #[test]
    fn layout_del_workspace_contiguo() {
        let m = metrics();
        let mut ws = flux_workspace::Workspace::new();
        ws.create_tab(std::path::PathBuf::from("/tmp")).unwrap();
        ws.split_focused(flux_workspace::Direction::Horizontal)
            .unwrap();
        let tab_id = ws.active_tab_id().unwrap();
        let layout = ws
            .tabs()
            .iter()
            .find(|t| t.id() == tab_id)
            .unwrap()
            .layout(100, 30);
        let panes = panes_from_layout(&layout, &m);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].rect.x1, panes[1].rect.x0);
        assert_eq!(panes[0].cols + panes[1].cols, 100);
    }

    #[test]
    fn cabecera_se_reserva_solo_con_altura_minima_exacta() {
        let m = CellMetrics {
            cell_width: 10.0,
            cell_height: 10.0,
        };
        let a = sid(1);
        // 40 px exactos = 20 de cabecera + 2 filas mínimas.
        let with_header = panes_from_layout_in_rect(
            &[(
                a,
                Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 4,
                },
            )],
            0,
            0,
            20,
            &m,
        );
        assert_eq!(
            with_header[0].outer_rect.y1 - with_header[0].outer_rect.y0,
            40
        );
        assert!(with_header[0].header_rect.is_some());
        assert_eq!(with_header[0].rows, 2);
        assert_eq!(with_header[0].rect.y0, 20);

        let no_header = panes_from_layout_in_rect(
            &[(
                a,
                Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 3,
                },
            )],
            0,
            0,
            20,
            &m,
        );
        assert_eq!(no_header[0].outer_rect.y1, 30);
        assert!(no_header[0].header_rect.is_none());
        assert_eq!(no_header[0].rows, 3);
        assert_eq!(no_header[0].rect, no_header[0].outer_rect);
    }
}
