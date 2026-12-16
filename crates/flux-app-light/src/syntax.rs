//! Resaltado léxico por línea para previews de texto literal.

use std::path::Path;

use cosmic_text::Color;

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Toml,
    Json,
    Yaml,
    Markdown,
    Shell,
    Python,
    CLike,
    Plain,
}

pub fn detect_lang(path: &Path) -> Lang {
    // La extensión se compara en ASCII, sin depender del locale.
    let Some(ext) = path.extension() else {
        return Lang::Plain;
    };
    match ext.as_encoded_bytes().to_ascii_lowercase().as_slice() {
        b"rs" => Lang::Rust,
        b"toml" => Lang::Toml,
        b"json" => Lang::Json,
        b"yaml" | b"yml" => Lang::Yaml,
        b"md" | b"markdown" => Lang::Markdown,
        b"sh" | b"bash" | b"zsh" => Lang::Shell,
        b"py" => Lang::Python,
        b"c" | b"h" | b"cc" | b"cpp" | b"hpp" | b"js" | b"jsx" | b"ts" | b"tsx" => Lang::CLike,
        _ => Lang::Plain,
    }
}

pub fn lang_label(lang: Lang) -> &'static str {
    match lang {
        Lang::Rust => "Rust",
        Lang::Toml => "TOML",
        Lang::Json => "JSON",
        Lang::Yaml => "YAML",
        Lang::Markdown => "Markdown",
        Lang::Shell => "Shell",
        Lang::Python => "Python",
        Lang::CLike => "Code",
        Lang::Plain => "Text",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    Type,
}

pub fn token_color(kind: TokenKind, theme: &Theme) -> Color {
    match kind {
        TokenKind::Plain => theme.text,
        TokenKind::Keyword => theme.magenta,
        TokenKind::String => theme.green,
        TokenKind::Comment => theme.muted,
        TokenKind::Number => theme.yellow,
        TokenKind::Type => theme.cyan,
    }
}

pub fn highlight_line(line: &str, lang: Lang) -> Vec<(TokenKind, String)> {
    let truncated = line
        .char_indices()
        .nth(160)
        .map_or(line, |(limit, _)| &line[..limit]);
    let safe = flux_files::escape_controls(truncated).replace('\n', "\\x0a");
    if lang == Lang::Plain {
        return vec![(TokenKind::Plain, safe)];
    }

    let trimmed = safe.trim_start();
    let start = safe.len() - trimmed.len();
    if lang == Lang::Markdown && trimmed.starts_with('#') {
        return vec![(TokenKind::Type, safe)];
    }

    let mut spans = Vec::new();
    push(&mut spans, TokenKind::Plain, &safe[..start]);
    let prefix = match lang {
        Lang::Markdown
            if ["- ", "* ", "> "]
                .iter()
                .any(|prefix| trimmed.starts_with(prefix)) =>
        {
            Some((TokenKind::Keyword, 2))
        }
        Lang::Toml if trimmed.starts_with('[') => {
            let end = trimmed.find(']').map_or(trimmed.len(), |i| i + 1);
            let end =
                end + usize::from(trimmed.starts_with("[[") && trimmed[end..].starts_with(']'));
            Some((TokenKind::Type, end))
        }
        Lang::Toml => key_end(trimmed, b'=').map(|end| (TokenKind::Keyword, end)),
        Lang::Yaml => key_end(trimmed, b':').map(|end| (TokenKind::Keyword, end)),
        _ => None,
    };
    let mut rest = trimmed;
    if let Some((kind, end)) = prefix {
        push(&mut spans, kind, &rest[..end]);
        rest = &rest[end..];
    }

    while let Some(first) = rest.chars().next() {
        let (kind, len) = if lang == Lang::Markdown {
            if let Some(after_tick) = rest.strip_prefix('`') {
                after_tick
                    .find('`')
                    .map_or((TokenKind::Plain, rest.len()), |i| {
                        (TokenKind::String, i + 2)
                    })
            } else {
                (TokenKind::Plain, rest.find('`').unwrap_or(rest.len()))
            }
        } else {
            code_token(rest, first, lang)
        };
        push(&mut spans, kind, &rest[..len]);
        rest = &rest[len..];
    }
    spans
}

fn push(spans: &mut Vec<(TokenKind, String)>, kind: TokenKind, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some((last_kind, last)) = spans.last_mut()
        && *last_kind == kind
    {
        last.push_str(text);
    } else {
        spans.push((kind, text.to_owned()));
    }
}

// Solo se busca una clave al inicio de la línea. Los delimitadores dentro
// de comillas o tras un comentario no cuentan.
fn key_end(text: &str, delimiter: u8) -> Option<usize> {
    if delimiter == b':' && text.starts_with(['[', '{']) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'#' => break,
            b'"' | b'\'' => i += quoted_len(&bytes[i..]),
            b if b == delimiter => {
                let end = text[..i].trim_end().len();
                return (end != 0).then_some(end);
            }
            _ => i += 1,
        }
    }
    None
}

fn quoted_len(bytes: &[u8]) -> usize {
    let quote = bytes[0];
    let mut escaped = false;
    for (i, &byte) in bytes.iter().enumerate().skip(1) {
        if escaped {
            escaped = false;
        } else if byte == quote {
            return i + 1;
        } else if byte == b'\\' {
            escaped = true;
        }
    }
    bytes.len()
}

fn code_token(rest: &str, first: char, lang: Lang) -> (TokenKind, usize) {
    use TokenKind::{Comment, Keyword, Number, Plain, String, Type};

    if (matches!(lang, Lang::Rust | Lang::CLike) && rest.starts_with("//"))
        || (matches!(lang, Lang::Toml | Lang::Yaml | Lang::Shell | Lang::Python) && first == '#')
    {
        return (Comment, rest.len());
    }
    if first == '"' || (first == '\'' && !matches!(lang, Lang::Rust | Lang::Json)) {
        let len = quoted_len(rest.as_bytes());
        let kind = if lang == Lang::Json && rest[len..].trim_start().starts_with(':') {
            Keyword
        } else {
            String
        };
        return (kind, len);
    }
    let bytes = rest.as_bytes();
    if first.is_ascii_digit()
        || (matches!(lang, Lang::Toml | Lang::Json | Lang::Yaml)
            && first == '-'
            && bytes.get(1).is_some_and(u8::is_ascii_digit))
    {
        return (Number, number_len(bytes, lang));
    }
    if ident_char(first) {
        let len = rest.find(|ch| !ident_char(ch)).unwrap_or(rest.len());
        let kind = if is_keyword(&rest[..len], lang) {
            Keyword
        } else if matches!(lang, Lang::Rust | Lang::Python | Lang::CLike)
            && first.is_ascii_uppercase()
        {
            Type
        } else {
            Plain
        };
        return (kind, len);
    }
    (Plain, first.len_utf8())
}

fn ident_char(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn number_len(bytes: &[u8], lang: Lang) -> usize {
    let start = usize::from(bytes[0] == b'-');
    let separators = lang != Lang::Json;
    let digits = |from: usize, hex: bool| {
        from + bytes[from..]
            .iter()
            .take_while(|b| {
                (if hex {
                    b.is_ascii_hexdigit()
                } else {
                    b.is_ascii_digit()
                }) || (separators && **b == b'_')
            })
            .count()
    };
    if lang != Lang::Json
        && matches!(bytes.get(start..start + 2), Some(b"0x" | b"0X"))
        && bytes.get(start + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        return digits(start + 2, true);
    }
    let mut end = digits(start, false);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end = digits(end + 1, false);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            end = digits(exponent, false);
        }
    }
    end
}

fn is_keyword(word: &str, lang: Lang) -> bool {
    match lang {
        Lang::Rust => matches!(
            word,
            "fn" | "pub"
                | "struct"
                | "enum"
                | "impl"
                | "trait"
                | "let"
                | "mut"
                | "const"
                | "static"
                | "use"
                | "mod"
                | "match"
                | "if"
                | "else"
                | "for"
                | "while"
                | "loop"
                | "return"
                | "async"
                | "await"
                | "where"
                | "type"
                | "ref"
                | "move"
                | "in"
                | "as"
                | "crate"
                | "self"
                | "Self"
                | "super"
                | "true"
                | "false"
                | "unsafe"
                | "extern"
        ),
        Lang::Toml => matches!(word, "true" | "false"),
        Lang::Json | Lang::Yaml => matches!(word, "true" | "false" | "null"),
        Lang::Shell => matches!(
            word,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "for"
                | "in"
                | "do"
                | "done"
                | "while"
                | "case"
                | "esac"
                | "function"
                | "local"
                | "export"
                | "return"
                | "set"
                | "exit"
        ),
        Lang::Python => matches!(
            word,
            "def"
                | "class"
                | "import"
                | "from"
                | "as"
                | "return"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "while"
                | "in"
                | "with"
                | "try"
                | "except"
                | "finally"
                | "raise"
                | "pass"
                | "yield"
                | "async"
                | "await"
                | "True"
                | "False"
                | "None"
                | "and"
                | "or"
                | "not"
        ),
        Lang::CLike => matches!(
            word,
            "fn" | "function"
                | "const"
                | "let"
                | "var"
                | "return"
                | "if"
                | "else"
                | "for"
                | "while"
                | "switch"
                | "case"
                | "break"
                | "continue"
                | "struct"
                | "enum"
                | "typedef"
                | "static"
                | "void"
                | "int"
                | "char"
                | "size_t"
                | "bool"
                | "true"
                | "false"
                | "null"
                | "export"
                | "import"
                | "from"
                | "class"
                | "interface"
                | "type"
                | "async"
                | "await"
        ),
        Lang::Markdown | Lang::Plain => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::{Comment, Keyword, Number, Plain, String, Type};

    const LANGS: &[(Lang, &str, &[&str])] = &[
        (Lang::Rust, "Rust", &["rs"]),
        (Lang::Toml, "TOML", &["toml"]),
        (Lang::Json, "JSON", &["json"]),
        (Lang::Yaml, "YAML", &["yaml", "yml"]),
        (Lang::Markdown, "Markdown", &["md", "markdown"]),
        (Lang::Shell, "Shell", &["sh", "bash", "zsh"]),
        (Lang::Python, "Python", &["py"]),
        (
            Lang::CLike,
            "Code",
            &["c", "h", "cc", "cpp", "hpp", "js", "jsx", "ts", "tsx"],
        ),
        (Lang::Plain, "Text", &["txt", "html"]),
    ];

    #[test]
    fn extensions_and_labels() {
        for &(lang, label, extensions) in LANGS {
            assert_eq!(lang_label(lang), label);
            for ext in extensions {
                for ext in [ext.to_string(), ext.to_ascii_uppercase()] {
                    assert_eq!(detect_lang(Path::new(&format!("dir/file.{ext}"))), lang);
                }
            }
        }
        assert_eq!(detect_lang(Path::new("README")), Lang::Plain);
    }

    fn check(lang: Lang, input: &str, expected: &[(TokenKind, &str)]) {
        let spans = highlight_line(input, lang);
        assert_eq!(
            spans
                .iter()
                .map(|(kind, s)| (*kind, s.as_str()))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            spans
                .into_iter()
                .map(|(_, s)| s)
                .collect::<std::string::String>(),
            input
        );
    }

    #[test]
    fn rust() {
        check(
            Lang::Rust,
            r#"pub fn main() -> Result<u32> "str" 42 // comment"#,
            &[
                (Keyword, "pub"),
                (Plain, " "),
                (Keyword, "fn"),
                (Plain, " main() -> "),
                (Type, "Result"),
                (Plain, "<u32> "),
                (String, "\"str\""),
                (Plain, " "),
                (Number, "42"),
                (Plain, " "),
                (Comment, "// comment"),
            ],
        );
        check(
            Lang::Rust,
            r#"Self 0x2a "\"//""#,
            &[
                (Keyword, "Self"),
                (Plain, " "),
                (Number, "0x2a"),
                (Plain, " "),
                (String, r#""\"//""#),
            ],
        );
    }

    #[test]
    fn config() {
        check(
            Lang::Toml,
            "  [package]",
            &[(Plain, "  "), (Type, "[package]")],
        );
        check(
            Lang::Toml,
            "name = \"flux\" # c",
            &[
                (Keyword, "name"),
                (Plain, " = "),
                (String, "\"flux\""),
                (Plain, " "),
                (Comment, "# c"),
            ],
        );
        check(
            Lang::Json,
            r#"{"key": "val", "n": 1}"#,
            &[
                (Plain, "{"),
                (Keyword, "\"key\""),
                (Plain, ": "),
                (String, "\"val\""),
                (Plain, ", "),
                (Keyword, "\"n\""),
                (Plain, ": "),
                (Number, "1"),
                (Plain, "}"),
            ],
        );
        check(
            Lang::Yaml,
            "  clave: null # c",
            &[
                (Plain, "  "),
                (Keyword, "clave"),
                (Plain, ": "),
                (Keyword, "null"),
                (Plain, " "),
                (Comment, "# c"),
            ],
        );
    }

    #[test]
    fn markdown() {
        check(Lang::Markdown, "  ## Título", &[(Type, "  ## Título")]);
        check(
            Lang::Markdown,
            "  - `code` y `abierto",
            &[
                (Plain, "  "),
                (Keyword, "- "),
                (String, "`code`"),
                (Plain, " y `abierto"),
            ],
        );
    }

    #[test]
    fn shell_python_y_clike() {
        check(
            Lang::Shell,
            "export N=42 '#literal' # c",
            &[
                (Keyword, "export"),
                (Plain, " N="),
                (Number, "42"),
                (Plain, " "),
                (String, "'#literal'"),
                (Plain, " "),
                (Comment, "# c"),
            ],
        );
        check(
            Lang::Python,
            "class Widget: pass",
            &[
                (Keyword, "class"),
                (Plain, " "),
                (Type, "Widget"),
                (Plain, ": "),
                (Keyword, "pass"),
            ],
        );
        check(
            Lang::CLike,
            "const Name = '//'; // c",
            &[
                (Keyword, "const"),
                (Plain, " "),
                (Type, "Name"),
                (Plain, " = "),
                (String, "'//'"),
                (Plain, "; "),
                (Comment, "// c"),
            ],
        );
    }

    #[test]
    fn literal_y_acotado_en_todos_los_lenguajes() {
        let tail = "é".repeat(157);
        let input = format!("\x1b\u{202e}\n{tail}NO MOSTRAR");
        let expected = format!(r"\x1b\u{{202e}}\x0a{tail}");
        for &(lang, _, _) in LANGS {
            let spans = highlight_line(&input, lang);
            assert!(spans.windows(2).all(|pair| pair[0].0 != pair[1].0));
            assert_eq!(
                spans
                    .into_iter()
                    .map(|(_, s)| s)
                    .collect::<std::string::String>(),
                expected
            );
        }
        check(Lang::Plain, "", &[(Plain, "")]);
    }
}
