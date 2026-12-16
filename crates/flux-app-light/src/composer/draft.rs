//! Borrador multilinea pequeño y acotado del compositor (4 líneas × 64
//! columnas), con cursor sobre índices de byte siempre en frontera UTF-8.

/// Líneas máximas del borrador (pequeño y acotado).
pub const MAX_DRAFT_LINES: usize = 4;
/// Columnas máximas por línea del borrador.
pub const MAX_DRAFT_COLS: usize = 64;
/// Tope de bytes del borrador: 4 líneas de 64 más los saltos.
pub const MAX_DRAFT_BYTES: usize = MAX_DRAFT_LINES * MAX_DRAFT_COLS + (MAX_DRAFT_LINES - 1);

/// Borrador multilinea pequeño y acotado (4 líneas × 64 columnas).
#[derive(Default)]
pub struct Draft {
    text: String,
    cursor: usize,
}

impl Draft {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn line_start(&self, cursor: usize) -> usize {
        self.text[..cursor].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    fn line_end(&self, cursor: usize) -> usize {
        self.text[cursor..]
            .find('\n')
            .map(|i| cursor + i)
            .unwrap_or(self.text.len())
    }

    fn line_chars(&self, cursor: usize) -> usize {
        self.text[self.line_start(cursor)..cursor].chars().count()
    }

    pub(super) fn line_count(&self) -> usize {
        if self.text.is_empty() {
            1
        } else {
            self.text.matches('\n').count() + 1
        }
    }

    /// Inserta texto plano (sin saltos ni controles) en el cursor con tope de
    /// línea y de bytes; rechaza lo que excede el acotado. El chequeo de
    /// línea aplica a la línea actual completa (`line_start..line_end`), no
    /// sólo hasta el cursor.
    pub fn insert_str(&mut self, s: &str) -> bool {
        if s.chars().any(|c| c.is_control()) {
            return false;
        }
        if self.text.len() + s.len() > MAX_DRAFT_BYTES {
            return false;
        }
        let line_start = self.line_start(self.cursor);
        let full_line_chars = self.text[line_start..self.line_end(self.cursor)]
            .chars()
            .count();
        if full_line_chars + s.chars().count() > MAX_DRAFT_COLS {
            return false;
        }
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
        true
    }

    pub fn insert_newline(&mut self) -> bool {
        if self.line_count() >= MAX_DRAFT_LINES || self.text.len() + 1 > MAX_DRAFT_BYTES {
            return false;
        }
        self.text.insert(self.cursor, '\n');
        self.cursor += 1;
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let prev = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .expect("cursor en límite");
        self.text.drain(prev..self.cursor);
        self.cursor = prev;
        true
    }

    pub fn delete(&mut self) -> bool {
        let (next, _) = self.text[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(i, c)| (self.cursor + i, c))
            .unwrap_or((self.text.len(), '\0'));
        if next == self.cursor {
            return false;
        }
        self.text.drain(self.cursor..next);
        true
    }

    pub fn left(&mut self) {
        if self.cursor > 0 {
            self.cursor = self.text[..self.cursor]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .expect("cursor en límite");
        }
    }

    pub fn right(&mut self) {
        if let Some((next, _)) = self.text[self.cursor..].char_indices().nth(1) {
            self.cursor += next;
        }
    }

    pub fn home(&mut self) {
        self.cursor = self.line_start(self.cursor);
    }

    pub fn end(&mut self) {
        self.cursor = self.line_end(self.cursor);
    }

    pub fn cursor_line_col(&self) -> (usize, usize) {
        let line = self.text[..self.cursor].matches('\n').count();
        (line, self.line_chars(self.cursor))
    }
}
