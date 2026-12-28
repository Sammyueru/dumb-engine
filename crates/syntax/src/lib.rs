//! A small highlighter for the languages Dumb Engine projects use. It works on tokens, not on parse
//! trees, so it is fast enough to run on every keystroke and never fails on unfinished code.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Plain,
    Keyword,
    Type,
    Function,
    Property,
    String,
    Number,
    Comment,
    Attribute,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Lang {
    Rust,
    Swift,
    C,
    Wgsl,
    Toml,
    /// Scenes and circuits.
    Dumb,
    Shell,
    Plain,
}

impl Lang {
    /// From a file extension or a Markdown fence tag.
    pub fn from_tag(s: &str) -> Lang {
        match s {
            "rs" | "rust" => Lang::Rust,
            "swift" => Lang::Swift,
            "c" | "h" | "cpp" => Lang::C,
            "wgsl" => Lang::Wgsl,
            "toml" => Lang::Toml,
            "scene" | "circuit" | "shader" => Lang::Dumb,
            "sh" | "shell" | "console" | "bash" => Lang::Shell,
            _ => Lang::Plain,
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Lang::Rust => &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl",
                "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
                "true", "type", "unsafe", "use", "where", "while",
            ],
            Lang::Swift => &[
                "as", "associatedtype", "async", "await", "break", "case", "catch", "class", "continue", "default", "defer", "deinit", "do", "else",
                "enum", "extension", "false", "fileprivate", "for", "func", "guard", "if", "import", "in", "init", "inout", "internal", "is", "let",
                "mutating", "nil", "nonisolated", "open", "operator", "private", "protocol", "public", "repeat", "return", "self", "Self", "some",
                "static", "struct", "subscript", "super", "switch", "throw", "throws", "true", "try", "typealias", "unsafe", "var", "where", "while",
            ],
            Lang::C => &[
                "auto", "bool", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "if",
                "int", "long", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef", "union", "unsigned", "void", "while",
            ],
            Lang::Wgsl => &[
                "const", "else", "enable", "false", "fn", "for", "if", "let", "loop", "override", "return", "struct", "true", "var", "while",
            ],
            Lang::Toml => &["true", "false"],
            Lang::Dumb => &["chip", "wire", "var", "true", "false", "none", "dumbscene", "dumbcircuit"],
            Lang::Shell => &["cd", "export", "if", "then", "else", "fi", "for", "do", "done"],
            Lang::Plain => &[],
        }
    }
}

/// Splits `src` into consecutive pieces: each is the byte offset where it ends, and its kind.
pub fn highlight(lang: Lang, src: &str) -> Vec<(usize, Kind)> {
    let mut out: Vec<(usize, Kind)> = vec![];
    if lang == Lang::Plain {
        return if src.is_empty() { out } else { vec![(src.len(), Kind::Plain)] };
    }
    let b = src.as_bytes();
    let hash_comments = matches!(lang, Lang::Toml | Lang::Dumb | Lang::Shell);
    let keywords = lang.keywords();
    let mut i = 0;
    let push = |out: &mut Vec<(usize, Kind)>, end: usize, k: Kind| match out.last_mut() {
        Some(l) if l.1 == k => l.0 = end,
        _ => out.push((end, k)),
    };
    let line_end = |i: usize| src[i..].find('\n').map_or(src.len(), |n| i + n);
    while i < b.len() {
        let rest = &src[i..];
        let line_start = i == 0 || b[i - 1] == b'\n';
        let c = b[i];
        let (end, kind) = if (!hash_comments && rest.starts_with("//")) || (hash_comments && c == b'#') {
            (line_end(i), Kind::Comment)
        } else if !hash_comments && rest.starts_with("/*") {
            (block_comment(src, i), Kind::Comment)
        } else if let Some(end) = string(lang, src, i) {
            (end, Kind::String)
        } else if c == b'#' && lang == Lang::Rust && (rest.starts_with("#[") || rest.starts_with("#![")) {
            (rest.find(']').map_or(src.len(), |n| i + n + 1), Kind::Attribute)
        } else if c == b'#' {
            (word(b, i + 1).max(i + 1), Kind::Attribute)
        } else if c == b'@' && lang == Lang::Dumb {
            (word(b, i + 1), Kind::Number)
        } else if c == b'@' {
            (word(b, i + 1), Kind::Attribute)
        } else if c == b'[' && lang == Lang::Toml && line_start {
            (line_end(i), Kind::Type)
        } else if c.is_ascii_digit() || (c == b'-' && hash_comments && lang != Lang::Shell && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut e = i + 1;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_' || (b[e] == b'.' && b.get(e + 1).is_some_and(u8::is_ascii_digit))) {
                e += 1;
            }
            (e, Kind::Number)
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let e = word(b, i);
            let w = &src[i..e];
            let next = b.get(e).copied().unwrap_or(0);
            let after_dot = i > 0 && b[i - 1] == b'.';
            let kind = if hash_comments && next == b'=' || lang == Lang::Toml && src[e..].trim_start_matches(' ').starts_with('=') {
                Kind::Property
            } else if keywords.contains(&w) && !(after_dot && lang == Lang::Swift) {
                Kind::Keyword
            } else if lang == Lang::Shell {
                if line_start { Kind::Function } else { Kind::Plain }
            } else if lang == Lang::Dumb {
                if line_start && c.is_ascii_uppercase() { Kind::Type } else { Kind::Plain }
            } else if next == b'!' && lang == Lang::Rust && b.get(e + 1) != Some(&b'=') {
                Kind::Attribute
            } else if c.is_ascii_uppercase() || is_primitive(lang, w) {
                Kind::Type
            } else if next == b'(' {
                Kind::Function
            } else if after_dot {
                Kind::Property
            } else {
                Kind::Plain
            };
            (e, kind)
        } else {
            let n = rest.chars().next().unwrap().len_utf8();
            (i + n, Kind::Plain)
        };
        push(&mut out, end, kind);
        i = end;
    }
    out
}

fn is_primitive(lang: Lang, w: &str) -> bool {
    match lang {
        Lang::Rust => matches!(
            w,
            "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64" | "bool" | "char" | "str"
        ),
        Lang::Wgsl => w == "f32" || w == "u32" || w == "i32" || w == "bool" || w.starts_with("vec") || w.starts_with("mat"),
        Lang::C => w.ends_with("_t"),
        _ => false,
    }
}

fn word(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    i
}

/// Rust and Swift nest block comments; C does not, but nesting is rare enough there.
fn block_comment(src: &str, start: usize) -> usize {
    let b = src.as_bytes();
    let (mut i, mut depth) = (start, 0);
    while i < b.len() {
        match (b[i], b.get(i + 1)) {
            (b'/', Some(b'*')) => (i, depth) = (i + 2, depth + 1),
            (b'*', Some(b'/')) => {
                (i, depth) = (i + 2, depth - 1);
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    src.len()
}

/// The end of a string or character literal starting at `i`, if there is one.
fn string(lang: Lang, src: &str, i: usize) -> Option<usize> {
    let b = src.as_bytes();
    let rest = &src[i..];
    // An `r` or `b` inside a word is not a prefix.
    let fresh = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
    if lang == Lang::Rust && fresh && (rest.starts_with("r\"") || rest.starts_with("r#")) {
        let hashes = rest[1..].bytes().take_while(|c| *c == b'#').count();
        if b.get(i + 1 + hashes) != Some(&b'"') {
            return None;
        }
        let close = format!("\"{}", "#".repeat(hashes));
        let body = i + 2 + hashes;
        return Some(src[body..].find(&close).map_or(src.len(), |n| body + n + close.len()));
    }
    let start = if lang == Lang::Rust && fresh && (rest.starts_with("b\"") || rest.starts_with("c\"")) { i + 1 } else { i };
    match b[start] {
        b'"' => {
            if lang == Lang::Swift && rest.starts_with("\"\"\"") {
                return Some(src[i + 3..].find("\"\"\"").map_or(src.len(), |n| i + 3 + n + 3));
            }
            let mut e = start + 1;
            while e < b.len() {
                match b[e] {
                    b'\\' => e += 2,
                    b'"' => return Some(e + 1),
                    // An unfinished string should not swallow the rest of the file while typing.
                    b'\n' if lang != Lang::Rust => return Some(e),
                    _ => e += 1,
                }
            }
            Some(src.len())
        }
        // 'a' and '\n' are characters; 'a without a closing quote is a lifetime.
        b'\'' if matches!(lang, Lang::Rust | Lang::C) => {
            let mut it = rest[1..].char_indices();
            let (_, first) = it.next()?;
            if first == '\\' {
                return rest[2..].find('\'').filter(|n| *n < 12).map(|n| {
                    // '\'' ends at the second quote.
                    let e = i + 2 + n + 1;
                    if n == 0 { (e + 1).min(src.len()) } else { e }
                });
            }
            it.next().filter(|(_, c)| *c == '\'' && first != '\'').map(|(n, _)| i + 1 + n + 1)
        }
        b'\'' if matches!(lang, Lang::Toml | Lang::Shell) => Some(rest[1..].find('\'').map_or(i + 1, |n| i + n + 2)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(lang: Lang, s: &str) -> Vec<(&str, Kind)> {
        let mut at = 0;
        highlight(lang, s)
            .into_iter()
            .map(|(e, k)| {
                let p = &s[at..e];
                at = e;
                (p, k)
            })
            .filter(|p| p.1 != Kind::Plain)
            .collect()
    }

    #[test]
    fn rust() {
        use Kind::*;
        assert_eq!(
            pieces(Lang::Rust, "#[test]\npub fn go<'a>(x: &'a str) -> f32 { print!(\"a\\\"b\"); x.len; '\\'' } // hi"),
            [
                ("#[test]", Attribute), ("pub", Keyword), ("fn", Keyword), ("str", Type), ("f32", Type), ("print", Attribute), ("\"a\\\"b\"", String),
                ("len", Property), ("'\\''", String), ("// hi", Comment),
            ]
        );
        assert_eq!(pieces(Lang::Rust, "r#\"a\"b\"# /* /* */ */ 1.5e3"), [("r#\"a\"b\"#", String), ("/* /* */ */", Comment), ("1.5e3", Number)]);
    }

    #[test]
    fn data_files() {
        use Kind::*;
        assert_eq!(pieces(Lang::Toml, "[a.b]\nk = \"v\" # c"), [("[a.b]", Type), ("k", Property), ("\"v\"", String), ("# c", Comment)]);
        assert_eq!(pieces(Lang::Dumb, "@1\nLight range=-2.5"), [("@1", Number), ("Light", Type), ("range", Property), ("-2.5", Number)]);
    }

    #[test]
    fn any_input_is_covered_exactly_and_on_char_boundaries() {
        let nasty = ["", "'", "\"", "\\", "r#", "r#\"", "/*", "*/", "é'ü'\"ß", "@", "#", "#[", "\"\"\"", "b'", "'\\", "\"\\", "'\\é'", "1.", "🦀fn"];
        let langs = [Lang::Rust, Lang::Swift, Lang::C, Lang::Wgsl, Lang::Toml, Lang::Dumb, Lang::Shell, Lang::Plain];
        for a in nasty {
            for b in nasty {
                let s = format!("{a}{b}");
                for l in langs {
                    let mut last = 0;
                    for (e, _) in highlight(l, &s) {
                        assert!(e > last && s.is_char_boundary(e), "{l:?} {s:?}");
                        last = e;
                    }
                    assert_eq!(last, s.len(), "{l:?} {s:?}");
                }
            }
        }
    }
}
