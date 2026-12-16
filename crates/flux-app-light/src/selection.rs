//! Selección de celdas del viewport para `flux-app-light`.
//!
//! Estado mínimo (ancla + foco + arrastre), política explícita de
//! invalidez y una función de extracción de texto pura pensada para una
//! futura copia. No hay clipboard del sistema ni dependencias nuevas: todo
//! es puro y testeable.
//!
//! ## Selección persistente
//!
//! El resaltado vive en coordenadas del snapshot visible (fila/columna) y se
//! conserva hasta una acción explícita (nuevo arrastre, scroll, resize, cambio
//! de pestaña/panel). La aplicación congela el texto extraído al soltar el
//! ratón, de modo que copiar o adjuntar al agente devuelve exactamente lo
//! seleccionado aunque una TUI repinte la pantalla.
//!
//! ## Extracción ([`extract_text`])
//!
//! - Cada fila visible es una línea y se une con `'\n'`, salvo que la
//!   última celda de la fila anterior tenga `style.wrapped` (wrap de la
//!   VT): entonces las filas se unen sin salto y se restituye la línea
//!   lógica.
//! - Celdas dentro del rango: carácter base + combinantes.
//! - Espaciadoras de ancho doble (`wide_spacer`): no emiten nada por sí
//!   solas; si la selección no incluye la base del carácter ancho (arrastre
//!   desde la espaciadora), la base se emite una sola vez, de modo que lo
//!   resaltado es lo copiado.
//! - `leading_wide_spacer` (placeholder de wrap ancho; upstream lo coloca en
//!   la última columna de la fila anterior al glyph): en este slice se omite
//!   sin extraer de filas vecinas (límite documentado).
//! - Celdas `hidden` (contenido visualmente oculto): no se copian como
//!   glifo; se representan en blanco `' '`, consistente con el resaltado.
//! - Celdas en blanco dentro del rango emiten `' '` (fiel al resaltado).
//! - Fuera del rango no se emite nada: sin relleno hasta el borde ni
//!   espacios inventados.

use flux_terminal::{SnapshotCell, VisibleSnapshot};

/// Posición de celda en el espacio del snapshot visible (0-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub row: usize,
    pub col: usize,
}

/// Distancia en pulsaciones, no en columnas. Solo cruzar filas unidas por
/// wrap de la VT: arriba/abajo podrían recuperar comandos del historial.
/// No hay protocolo de edición universal; limitar la emulación a editores
/// de línea que anuncian bracketed paste en la pantalla normal.
pub fn cursor_steps(snapshot: &VisibleSnapshot, mut target: Position) -> Option<isize> {
    let mode = snapshot.mode;
    if snapshot.scrollback_offset != 0
        || !mode.bracketed_paste
        || mode.mouse_tracking
        || mode.alt_screen
        || !mode.show_cursor
        || mode.vi_mode
    {
        return None;
    }
    let cursor = snapshot.cursor?;
    let row = snapshot.rows.get(target.row)?;
    if row.get(target.col)?.wide_spacer {
        target.col = target.col.checked_sub(1)?;
    }
    // Un clic en el relleno de la derecha va al final visible, sin ráfagas
    // de flechas más allá del texto ni aceptar sugerencias por accidente.
    if !row.last()?.style.wrapped && target.row >= cursor.row {
        let end = row
            .iter()
            .rposition(|c| c.base != ' ' || c.wide_spacer)
            .map_or(0, |i| i + 1);
        let min = if target.row == cursor.row {
            cursor.column
        } else {
            0
        };
        target.col = target.col.min(end.max(min));
    }
    let from = (cursor.row, cursor.column);
    let to = (target.row, target.col);
    let (start, end) = (from.min(to), from.max(to));
    let mut steps = 0;
    for r in start.0..=end.0 {
        let line = snapshot.rows.get(r)?;
        if r < end.0 && !line.last()?.style.wrapped {
            return None;
        }
        let left = if r == start.0 { start.1 } else { 0 };
        let right = if r == end.0 { end.1 } else { line.len() };
        for cell in line.get(left..right)? {
            if !cell.wide_spacer && !cell.leading_wide_spacer {
                steps += 1;
                if steps > 1024 {
                    return None;
                }
            }
        }
    }
    Some(if to < from { -steps } else { steps })
}

/// Estado de la selección: celda de ancla (inicio del click/arrastre),
/// foco (última posición del puntero) y si el botón izquierdo sigue
/// presionado.
#[derive(Debug, Clone, Copy)]
pub struct Selection {
    pub anchor: Position,
    pub focus: Position,
    pub dragging: bool,
}

/// Rango normalizado inclusivo con `start <= end` (orden por fila y
/// columna); un click sin arrastre produce `start == end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionRange {
    pub start: Position,
    pub end: Position,
}

impl Selection {
    /// Inicio de selección con click izquierdo (ancla = foco, arrastre
    /// activo).
    pub fn start_at(pos: Position) -> Self {
        Self {
            anchor: pos,
            focus: pos,
            dragging: true,
        }
    }

    /// Extiende el foco durante el arrastre.
    pub fn extend_to(&mut self, pos: Position) {
        self.focus = pos;
    }

    /// Fin del arrastre; la selección permanece.
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// Rango normalizado (ancla y foco en cualquier orden).
    pub fn range(&self) -> SelectionRange {
        if (self.anchor.row, self.anchor.col) <= (self.focus.row, self.focus.col) {
            SelectionRange {
                start: self.anchor,
                end: self.focus,
            }
        } else {
            SelectionRange {
                start: self.focus,
                end: self.anchor,
            }
        }
    }

    /// ¿El rango cubre la celda `(row, col)`?
    ///
    /// Sin consumidor no-test todavía (la copia es tarea posterior); el
    /// lint de bin marca API pública sin uso.
    #[cfg(test)]
    pub fn contains(&self, row: usize, col: usize) -> bool {
        range_contains(&self.range(), row, col)
    }
}

/// Celda bajo un punto en píxeles físicos del framebuffer, o `None` si cae
/// fuera del grid (márgenes). El grid está anclado en `(0, 0)` con celdas
/// de borde floor, igual que [`crate::renderer::cell_edges`]: la columna es
/// la mayor `c` con `floor(c * cell_width) <= x`, de modo que un píxel
/// fraccionario dentro del rectángulo floor de una celda la_hit-testea a
/// esa celda aunque `x / cell_width` redondee a la anterior.
pub fn cell_at_point(
    x: f64,
    y: f64,
    cell_width: f64,
    cell_height: f64,
    columns: usize,
    rows: usize,
) -> Option<Position> {
    if columns == 0 || rows == 0 || cell_width <= 0.0 || cell_height <= 0.0 {
        return None;
    }
    if x < 0.0 || y < 0.0 {
        return None;
    }
    // Mayor c entera con floor(c * cw) <= x  <=>  c * cw < floor(x) + 1.
    let col = (((x.floor() + 1.0) / cell_width).ceil() as isize) - 1;
    let row = (((y.floor() + 1.0) / cell_height).ceil() as isize) - 1;
    if col < 0 || row < 0 {
        return None;
    }
    let col = col as usize;
    let row = row as usize;
    if col >= columns || row >= rows {
        return None;
    }
    Some(Position { row, col })
}

/// ¿El rango normalizado cubre la celda `(row, col)`?
fn range_contains(range: &SelectionRange, row: usize, col: usize) -> bool {
    if row < range.start.row || row > range.end.row {
        return false;
    }
    if row == range.start.row && col < range.start.col {
        return false;
    }
    if row == range.end.row && col > range.end.col {
        return false;
    }
    true
}

/// Extrae el texto de la selección de las filas del snapshot visible
/// (ver reglas explícitas en la documentación del módulo).
///
/// Consumida por el flujo de copia (`main.rs` → `clipboard`): el copy usa
/// exactamente el snapshot cacheado que se resaltó.
pub fn extract_text(rows: &[Vec<SnapshotCell>], range: &SelectionRange) -> String {
    let mut out = String::new();
    let mut first = true;
    for (row_idx, row) in rows.iter().enumerate() {
        if row_idx < range.start.row || row_idx > range.end.row {
            continue;
        }
        if !first {
            // Fila cortada por wrap de la VT (marca `wrapped` en la última
            // celda de la anterior): se une sin salto; en otro caso, salto
            // de línea por línea visible.
            let wrapped = rows[row_idx - 1].last().is_some_and(|c| c.style.wrapped);
            if !wrapped {
                out.push('\n');
            }
        }
        first = false;
        // Fila vacía dentro del rango: aporta una línea vacía, sin celdas
        // (nunca se indexa `[0]` de una fila vacía).
        if row.is_empty() {
            continue;
        }
        let last = row.len() - 1;
        let col_start = if row_idx == range.start.row {
            range.start.col.min(last)
        } else {
            0
        };
        let col_end = if row_idx == range.end.row {
            range.end.col.min(last)
        } else {
            last
        };
        for col in col_start..=col_end {
            let cell = &row[col];
            // `hidden`: contenido visualmente oculto no se copia como
            // glifo; se representa en blanco, consistente con el resaltado.
            if cell.style.hidden {
                out.push(' ');
                continue;
            }
            if cell.wide_spacer {
                // Espaciadora ancha: la base está en `col - 1` de la misma
                // fila. Si la selección no la incluye (arrastre desde la
                // espaciadora), se emite una sola vez aquí; si la incluye,
                // ya se emitió en su propia columna.
                if col > 0 && !range_contains(range, row_idx, col - 1) {
                    push_cell(&mut out, &row[col - 1]);
                }
                continue;
            }
            if cell.leading_wide_spacer {
                // Placeholder de wrap ancho: upstream lo coloca en la
                // última columna de la fila anterior al glyph. En este
                // slice se omite sin extraer de filas vecinas (límite
                // documentado).
                continue;
            }
            push_cell(&mut out, cell);
        }
    }
    out
}

/// Emite el texto de una celda (base + combinantes); `hidden` se
/// representa en blanco.
fn push_cell(out: &mut String, cell: &SnapshotCell) {
    if cell.style.hidden {
        out.push(' ');
    } else {
        out.push_str(&crate::renderer::cell_text(cell));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flux_terminal::{CellColor, CellStyle, SnapshotCell};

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

    #[test]
    fn clic_en_linea_activa_cuenta_glifos_y_solo_cruza_wrap() {
        use flux_terminal::{CoreDimensions, CursorShape, SnapshotCursor, TerminalMode};
        let mut snap = VisibleSnapshot {
            dimensions: CoreDimensions::new(4, 2),
            rows: vec![
                vec![
                    cell('a'),
                    wide('界'),
                    spacer(),
                    combining('e', &['\u{301}']),
                ],
                vec![cell('b'), cell('c'), cell(' '), cell(' ')],
            ],
            cursor: Some(SnapshotCursor {
                row: 1,
                column: 1,
                shape: CursorShape::Beam,
            }),
            mode: TerminalMode {
                show_cursor: true,
                bracketed_paste: true,
                ..Default::default()
            },
            scrollback_offset: 0,
        };
        let target = Position { row: 0, col: 2 };
        assert_eq!(cursor_steps(&snap, target), None);
        assert_eq!(cursor_steps(&snap, Position { row: 1, col: 3 }), Some(1));
        snap.rows[0][3].style.wrapped = true;
        assert_eq!(cursor_steps(&snap, target), Some(-3));
        snap.cursor.as_mut().unwrap().row = 0;
        assert_eq!(cursor_steps(&snap, Position { row: 1, col: 1 }), Some(3));
        snap.mode.mouse_tracking = true;
        assert_eq!(cursor_steps(&snap, target), None);
        snap.mode.mouse_tracking = false;
        snap.mode.alt_screen = true;
        assert_eq!(cursor_steps(&snap, target), None);
        snap.mode.alt_screen = false;
        snap.scrollback_offset = 1;
        assert_eq!(cursor_steps(&snap, target), None);
        snap.scrollback_offset = 0;
        snap.mode.bracketed_paste = false;
        assert_eq!(cursor_steps(&snap, target), None);
        snap.mode.bracketed_paste = true;
        snap.cursor = None;
        assert_eq!(cursor_steps(&snap, target), None);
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

    fn combining(base: char, marks: &[char]) -> SnapshotCell {
        SnapshotCell {
            combining: Some(marks.into()),
            ..cell(base)
        }
    }

    fn range(start: Position, end: Position) -> SelectionRange {
        SelectionRange { start, end }
    }

    /// Click sin arrastre: ancla = foco, rango de una celda, extracción de
    /// un carácter.
    #[test]
    fn click_sin_drag_selecciona_una_celda() {
        let rows = vec![vec![cell('a'), cell('b'), cell('c')]];
        let sel = Selection::start_at(Position { row: 0, col: 1 });
        assert!(sel.dragging);
        let text = extract_text(&rows, &sel.range());
        assert_eq!(text, "b");
        assert_eq!(
            sel.range(),
            range(Position { row: 0, col: 1 }, Position { row: 0, col: 1 })
        );
        assert!(sel.contains(0, 1));
        assert!(!sel.contains(0, 2));
    }

    /// Arrastre inverso (de abajo-derecha hacia arriba-izquierda): el rango
    /// se ordena y la extracción respeta el orden de filas y columnas.
    #[test]
    fn arrastre_inverso_ordina_rango() {
        let rows = vec![
            vec![cell('a'), cell('b'), cell('c'), cell('d')],
            vec![cell('e'), cell('f'), cell('g'), cell('h')],
            vec![cell('i'), cell('j'), cell('k'), cell('l')],
        ];
        let mut sel = Selection::start_at(Position { row: 2, col: 3 });
        sel.extend_to(Position { row: 0, col: 1 });
        sel.end_drag();
        assert_eq!(
            sel.range(),
            range(Position { row: 0, col: 1 }, Position { row: 2, col: 3 })
        );
        let text = extract_text(&rows, &sel.range());
        // Filas intermedias de una selección lineal cubren todas sus
        // columnas.
        assert_eq!(text, "bcd\nefgh\nijkl");
    }

    /// Selección wide empezando en la espaciadora: la espaciadora no emite
    /// nada por sí sola, pero emite la base una sola vez (lo resaltado es
    /// lo copiado); si el rango incluye la base, se emite una sola vez.
    #[test]
    fn seleccion_wide_desde_espaciador() {
        let rows = vec![vec![wide('A'), spacer(), cell('b'), cell('c')]];
        // Desde la espaciadora (col 1) hasta 'c' (col 3): la base 'A' no
        // está en el rango, la emite la espaciadora una sola vez.
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 1 }, Position { row: 0, col: 3 }),
        );
        assert_eq!(text, "Abc");
        // Incluyendo la base (col 0): 'A' una vez, la espaciadora no emite.
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 0, col: 2 }),
        );
        assert_eq!(text, "Ab");
        // Placeholder de wrap ancho (upstream: última columna de la fila
        // anterior al glyph): se omite sin extraer de filas vecinas.
        let mut placeholder = leading_spacer();
        placeholder.style.wrapped = true;
        let rows = vec![
            vec![cell('h'), placeholder],
            vec![wide('A'), spacer(), cell('y')],
        ];
        // Solo el placeholder: cadena vacía, sin copiar la fila anterior.
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 1 }, Position { row: 0, col: 1 }),
        );
        assert_eq!(text, "");
        // Placeholder + fila del glyph (wrap unido por `wrapped`): la base
        // ancha una sola vez.
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 1 }, Position { row: 1, col: 1 }),
        );
        assert_eq!(text, "A");
    }

    /// CJK ancho + combinantes: la base ancha se emite una sola vez (también
    /// desde su espaciadora) y los combinantes se conservan tras su base.
    #[test]
    fn cjk_y_combinantes() {
        let rows = vec![vec![wide('日'), spacer(), combining('e', &['\u{0301}'])]];
        // Base + espaciadora: un carácter ancho, sin espaciadora.
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 0, col: 1 }),
        );
        assert_eq!(text, "日");
        // Desde la espaciadora: la base una sola vez + combinante.
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 1 }, Position { row: 0, col: 2 }),
        );
        assert_eq!(text, "日e\u{0301}");
        assert_eq!(text.chars().count(), 3);
    }

    /// Líneas con y sin wrap: con `wrapped` en la última celda de la fila
    /// anterior las filas se unen sin salto; sin la marca, salto de línea
    /// por línea visible; una sola fila no añade saltos.
    #[test]
    fn lineas_con_y_sin_wrap() {
        // Wrap real de la VT: marca `wrapped` en la última celda.
        let mut wrapped_last = cell('c');
        wrapped_last.style.wrapped = true;
        let rows = vec![
            vec![cell('a'), cell('b'), wrapped_last],
            vec![cell('d'), cell('e'), cell('f')],
        ];
        let joined = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 1, col: 1 }),
        );
        assert_eq!(joined, "abcde");
        // Salto duro: sin `wrapped`, salto de línea entre filas visibles.
        let rows = vec![
            vec![cell('a'), cell('b'), cell('c')],
            vec![cell('d'), cell('e'), cell('f')],
        ];
        let split = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 1, col: 1 }),
        );
        assert_eq!(split, "abc\nde");
        // Una sola fila: sin saltos.
        let single = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 0, col: 2 }),
        );
        assert_eq!(single, "abc");
        assert!(!single.contains('\n'));
        // Fuera del rango no se rellena ni se inventan espacios.
        let partial = extract_text(
            &rows,
            &range(Position { row: 1, col: 1 }, Position { row: 1, col: 1 }),
        );
        assert_eq!(partial, "e");
    }

    /// `hidden`: contenido visualmente oculto no se copia como glifo; se
    /// representa en blanco.
    #[test]
    fn hidden_no_se_copia_como_glifo() {
        let mut hidden_cell = cell('s');
        hidden_cell.style.hidden = true;
        let rows = vec![vec![cell('a'), hidden_cell, cell('c')]];
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 0, col: 2 }),
        );
        assert_eq!(text, "a c");
        assert!(!text.contains('s'));
    }

    /// Filas vacías y rangos inválidos: sin pánico ni indexado `[0]` de
    /// filas vacías; columna más allá del ancho se recorta.
    #[test]
    fn filas_vacias_y_rangos_invalidos() {
        let rows = vec![vec![], vec![cell('a')], vec![]];
        let text = extract_text(
            &rows,
            &range(Position { row: 0, col: 0 }, Position { row: 2, col: 0 }),
        );
        assert_eq!(text, "\na\n");
        // Rango inválido (start > end): cadena vacía, sin pánico.
        let invalid = SelectionRange {
            start: Position { row: 2, col: 0 },
            end: Position { row: 0, col: 0 },
        };
        assert_eq!(extract_text(&rows, &invalid), "");
        // Columna más allá del ancho de la fila: se recorta.
        let out = extract_text(
            &rows,
            &range(Position { row: 1, col: 5 }, Position { row: 1, col: 9 }),
        );
        assert_eq!(out, "a");
    }

    /// Bordes y píxeles fraccionarios: hit-test coherente con los bordes
    /// floor del renderer; márgenes y fuera del grid devuelven `None`.
    #[test]
    fn bordes_y_pixeles_fraccionarios() {
        // Métricas fraccionarias (caso real con DPI no entero).
        let cw = 8.4_f64;
        let ch = 17.0_f64;
        // Borde exacto de la columna 1: floor(1 * 8.4) = 8.
        assert_eq!(
            cell_at_point(8.0, 0.0, cw, ch, 10, 5),
            Some(Position { row: 0, col: 1 })
        );
        // Píxel fraccionario dentro del rectángulo floor de la col 1
        // (8.0..16): 8.2 hit-testea a la col 1 aunque 8.2/8.4 = 0.97.
        assert_eq!(
            cell_at_point(8.2, 3.5, cw, ch, 10, 5),
            Some(Position { row: 0, col: 1 })
        );
        // Último píxel antes del borde derecho del grid.
        let last_col = 9;
        let x_last = (last_col as f64 * cw).floor();
        assert_eq!(
            cell_at_point(x_last + cw - 0.5, 0.0, cw, ch, 10, 5),
            Some(Position {
                row: 0,
                col: last_col
            })
        );
        // Fuera del grid por derecha y por abajo: None.
        assert!(cell_at_point(10.0 * cw, 0.0, cw, ch, 10, 5).is_none());
        assert!(cell_at_point(0.0, 5.0 * ch, cw, ch, 10, 5).is_none());
        // Margen izquierdo/superior (coordenadas negativas): None.
        assert!(cell_at_point(-1.0, 0.0, cw, ch, 10, 5).is_none());
        assert!(cell_at_point(0.0, -0.5, cw, ch, 10, 5).is_none());
        // Métricas enteras: bordes exactos.
        assert_eq!(
            cell_at_point(16.0, 34.0, 8.0, 17.0, 10, 5),
            Some(Position { row: 2, col: 2 })
        );
        assert!(cell_at_point(80.0, 0.0, 8.0, 17.0, 10, 5).is_none());
    }

    #[test]
    fn hit_test_metricas_nulas_y_limites_exactos() {
        assert!(cell_at_point(0.0, 0.0, 0.0, 17.0, 10, 5).is_none());
        assert!(cell_at_point(0.0, 0.0, 8.0, 0.0, 10, 5).is_none());
        assert!(cell_at_point(0.0, 0.0, 8.0, 17.0, 0, 5).is_none());
        assert!(cell_at_point(0.0, 0.0, 8.0, 17.0, 10, 0).is_none());
        assert_eq!(
            cell_at_point(0.0, 0.0, 8.0, 17.0, 1, 1),
            Some(Position { row: 0, col: 0 })
        );
        assert_eq!(
            cell_at_point(7.999, 16.999, 8.0, 17.0, 1, 1),
            Some(Position { row: 0, col: 0 })
        );
        assert!(cell_at_point(8.0, 0.0, 8.0, 17.0, 1, 1).is_none());
        assert!(cell_at_point(0.0, 17.0, 8.0, 17.0, 1, 1).is_none());
    }
}
