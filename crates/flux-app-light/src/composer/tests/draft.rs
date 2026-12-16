use crate::composer::draft::{Draft, MAX_DRAFT_BYTES, MAX_DRAFT_COLS, MAX_DRAFT_LINES};

#[test]
fn borrador_acotado_4x64() {
    let mut draft = Draft::new();
    let wide = "x".repeat(MAX_DRAFT_COLS);
    assert!(draft.insert_str(&wide));
    assert!(!draft.insert_str("y"), "una línea de más de 64 se rechaza");
    assert!(draft.insert_newline());
    for _ in 0..MAX_DRAFT_LINES - 1 {
        assert!(draft.insert_str("ab"));
        assert!(draft.insert_newline() || draft.line_count() >= MAX_DRAFT_LINES);
    }
    assert!(!draft.insert_newline(), "quinta línea rechazada");
    assert!(draft.text().len() <= MAX_DRAFT_BYTES);
}

/// El chequeo de línea aplica a la línea completa (no sólo hasta el
/// cursor), `insert_str` rechaza saltos y controles y `insert_newline`
/// respeta `MAX_DRAFT_BYTES`.
#[test]
fn borrador_linea_completa_controles_y_bytes() {
    // Línea llena de 64 columnas: insertar al principio o en medio se
    // rechaza aunque el cursor no esté al final.
    let mut draft = Draft::new();
    assert!(draft.insert_str(&"x".repeat(MAX_DRAFT_COLS)));
    draft.left();
    draft.left();
    assert!(!draft.insert_str("y"), "línea llena en medio");
    draft.home();
    assert!(!draft.insert_str("y"), "línea llena al principio");

    // Línea parcial: insertar en medio respeta el ancho total.
    let mut draft = Draft::new();
    assert!(draft.insert_str(&"x".repeat(MAX_DRAFT_COLS - 2)));
    draft.home();
    assert!(draft.insert_str("ab"), "exactamente 64 cabe");
    assert!(!draft.insert_str("c"), "65 columnas se rechaza");

    // Saltos de línea y controles se rechazan (incluido `\n` y `\r`).
    let mut draft = Draft::new();
    assert!(!draft.insert_str("a\nb"));
    assert!(!draft.insert_str("a\rb"));
    assert!(!draft.insert_str("a\u{0000}b"));
    assert!(!draft.insert_str("\u{001b}[3~"));
    assert_eq!(draft.text(), "");

    // `insert_newline` nunca rebasa `MAX_DRAFT_BYTES`.
    let mut draft = Draft::new();
    while draft.insert_str(&"x".repeat(MAX_DRAFT_COLS)) && draft.insert_newline() {
        assert!(draft.text().len() <= MAX_DRAFT_BYTES);
    }
    assert!(draft.text().len() <= MAX_DRAFT_BYTES);
    assert!(draft.line_count() <= MAX_DRAFT_LINES);
}

#[test]
fn cursor_multilinea() {
    let mut draft = Draft::new();
    draft.insert_str("ab");
    draft.insert_newline();
    draft.insert_str("cd");
    draft.left();
    assert_eq!(draft.cursor_line_col(), (1, 1));
    draft.left();
    assert_eq!(draft.cursor_line_col(), (1, 0));
    draft.home();
    assert_eq!(draft.cursor_line_col(), (1, 0));
    draft.backspace();
    assert_eq!(draft.text(), "abcd");
}

#[test]
fn borrador_borrado_y_cursor_utf8() {
    let mut draft = Draft::new();
    assert!(!draft.backspace());
    assert!(!draft.delete());
    assert!(draft.insert_str("éa"));
    draft.end();
    assert_eq!(draft.cursor_line_col(), (0, 2));
    draft.left();
    assert_eq!(draft.cursor_line_col(), (0, 1));
    assert!(draft.delete());
    assert_eq!(draft.text(), "é");
    assert!(!draft.delete());
    draft.home();
    assert!(draft.delete());
    assert_eq!(draft.text(), "");
    assert!(!draft.delete());

    // Límite por columnas y por bytes UTF-8 en una línea ancha.
    let mut wide = Draft::new();
    assert!(wide.insert_str(&"😀".repeat(MAX_DRAFT_COLS)));
    assert!(!wide.insert_str("x"));
    assert!(wide.insert_newline());
    assert!(!wide.insert_str("😀"));
    assert!(wide.text().len() <= MAX_DRAFT_BYTES);
}
