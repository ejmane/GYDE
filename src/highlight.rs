//! Tiny, dependency-free syntax highlighter for the code blocks in a guide.
//!
//! It is deliberately approximate: it recognizes comments, strings, numbers,
//! keywords and a few identifier shapes for the languages that show up in
//! generated guides. The input is always escaped, so the output is safe to
//! embed in the generated page.

use crate::util::escape_html;

struct Profile {
    line_comments: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
    case_insensitive: bool,
    markup: bool,
    /// Color identifiers and strings that are followed by `:` or `=` as keys
    /// (JSON, YAML, TOML, CSS).
    keys: bool,
}

impl Profile {
    const PLAIN: Profile = Profile {
        line_comments: &[],
        block: None,
        quotes: &[],
        keywords: &[],
        case_insensitive: false,
        markup: false,
        keys: false,
    };
}

const RUST_KW: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "trait",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    "union",
    "macro_rules",
    "unsized",
];

const PYTHON_KW: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass", "raise", "return", "self", "try", "while", "with", "yield",
    "match", "case",
];

const JS_KW: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "of",
    "return",
    "set",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "type",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "enum",
    "namespace",
    "declare",
    "readonly",
    "private",
    "public",
    "protected",
];

const GO_KW: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];

const C_LIKE_KW: &[&str] = &[
    "auto",
    "break",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "foreach",
    "fun",
    "function",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "let",
    "long",
    "namespace",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "try",
    "typedef",
    "union",
    "unsigned",
    "val",
    "var",
    "void",
    "volatile",
    "while",
];

const SHELL_KW: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "function", "in", "select", "time", "coproc", "local", "export", "readonly", "declare",
    "return", "exit", "set", "unset", "shift", "source", "eval", "exec", "trap",
];

const SQL_KW: &[&str] = &[
    "select",
    "from",
    "where",
    "and",
    "or",
    "not",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "table",
    "alter",
    "drop",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "on",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "as",
    "distinct",
    "union",
    "all",
    "case",
    "when",
    "then",
    "else",
    "end",
    "is",
    "null",
    "like",
    "in",
    "exists",
    "primary",
    "key",
    "foreign",
    "references",
    "index",
    "view",
    "begin",
    "commit",
    "rollback",
    "with",
];

fn profile(lang: &str) -> Profile {
    match lang {
        "rust" | "rs" => Profile {
            line_comments: &["//"],
            block: Some(("/*", "*/")),
            quotes: &['"', '\''],
            keywords: RUST_KW,
            ..Profile::PLAIN
        },
        "python" | "py" => Profile {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: PYTHON_KW,
            ..Profile::PLAIN
        },
        "javascript" | "js" | "jsx" | "typescript" | "ts" | "tsx" => Profile {
            line_comments: &["//"],
            block: Some(("/*", "*/")),
            quotes: &['"', '\'', '`'],
            keywords: JS_KW,
            ..Profile::PLAIN
        },
        "go" | "golang" => Profile {
            line_comments: &["//"],
            block: Some(("/*", "*/")),
            quotes: &['"', '\'', '`'],
            keywords: GO_KW,
            ..Profile::PLAIN
        },
        "c" | "h" | "cpp" | "c++" | "hpp" | "java" | "kotlin" | "kt" | "swift" | "cs"
        | "csharp" | "scala" => Profile {
            line_comments: &["//"],
            block: Some(("/*", "*/")),
            quotes: &['"', '\''],
            keywords: C_LIKE_KW,
            ..Profile::PLAIN
        },
        "bash" | "sh" | "shell" | "zsh" | "console" | "terminal" => Profile {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: SHELL_KW,
            ..Profile::PLAIN
        },
        "sql" => Profile {
            line_comments: &["--"],
            block: Some(("/*", "*/")),
            quotes: &['\''],
            keywords: SQL_KW,
            case_insensitive: true,
            ..Profile::PLAIN
        },
        "json" => Profile {
            quotes: &['"'],
            keys: true,
            ..Profile::PLAIN
        },
        "yaml" | "yml" => Profile {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keys: true,
            ..Profile::PLAIN
        },
        "toml" => Profile {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keys: true,
            ..Profile::PLAIN
        },
        "css" | "scss" | "less" => Profile {
            block: Some(("/*", "*/")),
            quotes: &['"', '\''],
            keys: true,
            ..Profile::PLAIN
        },
        "html" | "xml" | "svg" | "vue" | "svelte" => Profile {
            markup: true,
            ..Profile::PLAIN
        },
        "diff" | "patch" => Profile {
            line_comments: &["#"],
            ..Profile::PLAIN
        },
        // text, markdown, logs and anything unknown: no spans at all.
        _ => Profile::PLAIN,
    }
}

/// Highlight `code` as `lang`, returning escaped HTML with token spans.
pub fn highlight(code: &str, lang: &str) -> String {
    let profile = profile(&lang.to_ascii_lowercase());
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len() + code.len() / 3);
    let mut i = 0;

    while i < chars.len() {
        if profile.markup {
            i = markup(&chars, i, &mut out);
            continue;
        }

        let c = chars[i];

        if let Some((open, close)) = profile.block {
            if matches_at(&chars, i, open) {
                let end = find_from(&chars, i + open.chars().count(), close)
                    .map(|e| e + close.chars().count())
                    .unwrap_or(chars.len());
                push_span(&mut out, "tok-com", &chars[i..end]);
                i = end;
                continue;
            }
        }

        if let Some(token) = profile
            .line_comments
            .iter()
            .find(|t| matches_at(&chars, i, t))
        {
            let is_hash = token.starts_with('#');
            let hash_is_comment = i == 0 || chars[i - 1].is_whitespace();
            if !is_hash || hash_is_comment {
                let end = chars[i..]
                    .iter()
                    .position(|&ch| ch == '\n')
                    .map(|p| i + p)
                    .unwrap_or(chars.len());
                push_span(&mut out, "tok-com", &chars[i..end]);
                i = end;
                continue;
            }
        }

        // A Rust lifetime (`&'a str`) is not a char literal.
        if c == '\''
            && chars
                .get(i + 1)
                .map(|ch| ch.is_alphabetic() || *ch == '_')
                .unwrap_or(false)
            && chars.get(i + 2) != Some(&'\'')
        {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
                end += 1;
            }
            push_span(&mut out, "tok-type", &chars[i..end]);
            i = end;
            continue;
        }

        if profile.quotes.contains(&c) {
            let end = string_end(&chars, i, c);
            let class = if profile.keys && next_non_space(&chars, end) == Some(':') {
                "tok-key"
            } else {
                "tok-str"
            };
            push_span(&mut out, class, &chars[i..end]);
            i = end;
            continue;
        }

        if c.is_ascii_digit() {
            let mut end = i + 1;
            while end < chars.len() {
                let ch = chars[end];
                if ch.is_ascii_alphanumeric()
                    || ch == '_'
                    || (ch == '.' && chars.get(end + 1) != Some(&'.'))
                {
                    end += 1;
                } else {
                    break;
                }
            }
            push_span(&mut out, "tok-num", &chars[i..end]);
            i = end;
            continue;
        }

        if c.is_alphabetic() || c == '_' {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
                end += 1;
            }
            let word: String = chars[i..end].iter().collect();
            let lookup = if profile.case_insensitive {
                word.to_ascii_lowercase()
            } else {
                word.clone()
            };
            let class = if is_literal(&lookup) {
                Some("tok-lit")
            } else if profile.keywords.contains(&lookup.as_str()) {
                Some("tok-kw")
            } else if next_non_space(&chars, end) == Some('(') {
                Some("tok-fn")
            } else if profile.keys && matches!(next_non_space(&chars, end), Some(':') | Some('=')) {
                Some("tok-key")
            } else if word
                .chars()
                .next()
                .map(|ch| ch.is_uppercase())
                .unwrap_or(false)
            {
                Some("tok-type")
            } else {
                None
            };
            match class {
                Some(class) => push_span(&mut out, class, &chars[i..end]),
                None => push_escaped(&mut out, &chars[i..end]),
            }
            i = end;
            continue;
        }

        push_escaped_char(&mut out, c);
        i += 1;
    }
    out
}

fn is_literal(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "true" | "false" | "null" | "none" | "nil" | "undefined" | "nan" | "infinity"
    )
}

fn markup(chars: &[char], start: usize, out: &mut String) -> usize {
    if matches_at(chars, start, "<!--") {
        let end = find_from(chars, start + 4, "-->")
            .map(|i| i + 3)
            .unwrap_or(chars.len());
        push_span(out, "tok-com", &chars[start..end]);
        return end;
    }
    if chars[start] != '<' {
        push_escaped_char(out, chars[start]);
        return start + 1;
    }

    push_escaped_char(out, '<');
    let mut i = start + 1;
    if matches!(chars.get(i), Some('/') | Some('!') | Some('?')) {
        push_escaped_char(out, chars[i]);
        i += 1;
    }
    let mut end = i;
    while end < chars.len()
        && (chars[end].is_alphanumeric() || matches!(chars[end], '-' | ':' | '_'))
    {
        end += 1;
    }
    if end > i {
        push_span(out, "tok-type", &chars[i..end]);
        i = end;
    }
    while i < chars.len() && chars[i] != '>' {
        let c = chars[i];
        if c.is_whitespace() {
            push_escaped_char(out, c);
            i += 1;
        } else if c == '"' || c == '\'' {
            let end = string_end(chars, i, c);
            push_span(out, "tok-str", &chars[i..end]);
            i = end;
        } else if c.is_alphanumeric() || matches!(c, '-' | ':' | '_' | '@' | '.' | '#') {
            let mut end = i;
            while end < chars.len()
                && !chars[end].is_whitespace()
                && !matches!(chars[end], '=' | '>' | '"' | '\'')
            {
                end += 1;
            }
            push_span(out, "tok-attr", &chars[i..end]);
            i = end;
        } else {
            push_escaped_char(out, c);
            i += 1;
        }
    }
    if i < chars.len() {
        push_escaped_char(out, '>');
        i += 1;
    }
    i
}

fn matches_at(chars: &[char], start: usize, token: &str) -> bool {
    token
        .chars()
        .enumerate()
        .all(|(offset, tc)| chars.get(start + offset) == Some(&tc))
}

fn find_from(chars: &[char], from: usize, token: &str) -> Option<usize> {
    (from..chars.len()).find(|&i| matches_at(chars, i, token))
}

fn next_non_space(chars: &[char], mut i: usize) -> Option<char> {
    while i < chars.len() {
        if !chars[i].is_whitespace() {
            return Some(chars[i]);
        }
        i += 1;
    }
    None
}

fn string_end(chars: &[char], start: usize, quote: char) -> usize {
    let triple = matches!(quote, '"' | '\'')
        && chars.get(start + 1) == Some(&quote)
        && chars.get(start + 2) == Some(&quote);
    let mut i = start + if triple { 3 } else { 1 };
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            i += 2;
            continue;
        }
        if triple {
            if c == quote && chars.get(i + 1) == Some(&quote) && chars.get(i + 2) == Some(&quote) {
                return i + 3;
            }
        } else if c == quote {
            return i + 1;
        }
        i += 1;
    }
    chars.len()
}

fn push_span(out: &mut String, class: &str, chars: &[char]) {
    out.push_str("<span class=\"");
    out.push_str(class);
    out.push_str("\">");
    push_escaped(out, chars);
    out.push_str("</span>");
}

fn push_escaped(out: &mut String, chars: &[char]) {
    for &c in chars {
        push_escaped_char(out, c);
    }
}

fn push_escaped_char(out: &mut String, c: char) {
    out.push_str(&escape_html(&c.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_tokens() {
        let html = highlight("fn main() { // hi\n    let x = 42;\n}", "rust");
        assert!(html.contains("tok-kw"));
        assert!(html.contains("tok-fn"));
        assert!(html.contains("tok-com"));
        assert!(html.contains("tok-num"));
    }

    #[test]
    fn escapes_html_inside_strings() {
        let html = highlight("let s = \"<script>alert(1)</script>\";", "rust");
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn lifetimes_are_not_strings() {
        let html = highlight("fn f<'a>(x: &'a str) -> &'a str { x }", "rust");
        assert!(html.contains("tok-type"));
        assert!(!html.contains("tok-str"));
    }

    #[test]
    fn python_comment_and_string() {
        let html = highlight("x = 1  # note\ny = 'hi'\n", "python");
        assert!(html.contains("tok-com"));
        assert!(html.contains("tok-str"));
        assert!(html.contains("tok-num"));
    }

    #[test]
    fn json_keys_and_values() {
        let html = highlight("{\"name\": \"value\", \"n\": 3}", "json");
        assert!(html.contains("tok-key"));
        assert!(html.contains("tok-str"));
        assert!(html.contains("tok-num"));
    }

    #[test]
    fn markup_tags() {
        let html = highlight("<a href=\"#x\">go</a>", "html");
        assert!(html.contains("tok-type"));
        assert!(html.contains("tok-attr"));
        assert!(html.contains("tok-str"));
    }

    #[test]
    fn plain_text_has_no_spans() {
        let html = highlight("just some \"prose\" -- nothing to color", "text");
        assert!(!html.contains("<span"));
        assert_eq!(html, "just some &quot;prose&quot; -- nothing to color");
    }
}
