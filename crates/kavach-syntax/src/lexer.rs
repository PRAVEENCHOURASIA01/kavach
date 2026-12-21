use crate::diag::{Code, Diagnostic};
use crate::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    Ident(String),
    TypeIdent(String),
    Int(i64),
    Dec(String),
    Str(String),
    Underscore,
    Fn,
    Struct,
    Enum,
    Type,
    Const,
    Let,
    Var,
    If,
    Else,
    Match,
    While,
    For,
    In,
    Return,
    Break,
    Continue,
    Needs,
    And,
    Or,
    Not,
    True,
    False,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    Ne,
    Eq,
    Comma,
    Semi,
    Colon,
    Dot,
    Arrow,
    FatArrow,
    Question,
    Plus,
    PlusPlus,
    Minus,
    Star,
    Slash,
    Percent,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(s) | Tok::TypeIdent(s) => format!("identifier `{s}`"),
            Tok::Int(n) => format!("integer `{n}`"),
            Tok::Dec(d) => format!("decimal `{d}`"),
            Tok::Str(_) => "string literal".to_string(),
            Tok::Eof => "end of file".to_string(),
            other => format!("`{}`", other.text()),
        }
    }

    pub fn text(&self) -> &'static str {
        match self {
            Tok::Underscore => "_",
            Tok::Fn => "fn",
            Tok::Struct => "struct",
            Tok::Enum => "enum",
            Tok::Type => "type",
            Tok::Const => "const",
            Tok::Let => "let",
            Tok::Var => "var",
            Tok::If => "if",
            Tok::Else => "else",
            Tok::Match => "match",
            Tok::While => "while",
            Tok::For => "for",
            Tok::In => "in",
            Tok::Return => "return",
            Tok::Break => "break",
            Tok::Continue => "continue",
            Tok::Needs => "needs",
            Tok::And => "and",
            Tok::Or => "or",
            Tok::Not => "not",
            Tok::True => "true",
            Tok::False => "false",
            Tok::LParen => "(",
            Tok::RParen => ")",
            Tok::LBrace => "{",
            Tok::RBrace => "}",
            Tok::LBracket => "[",
            Tok::RBracket => "]",
            Tok::Lt => "<",
            Tok::Gt => ">",
            Tok::Le => "<=",
            Tok::Ge => ">=",
            Tok::EqEq => "==",
            Tok::Ne => "!=",
            Tok::Eq => "=",
            Tok::Comma => ",",
            Tok::Semi => ";",
            Tok::Colon => ":",
            Tok::Dot => ".",
            Tok::Arrow => "->",
            Tok::FatArrow => "=>",
            Tok::Question => "?",
            Tok::Plus => "+",
            Tok::PlusPlus => "++",
            Tok::Minus => "-",
            Tok::Star => "*",
            Tok::Slash => "/",
            Tok::Percent => "%",
            Tok::Ident(_)
            | Tok::TypeIdent(_)
            | Tok::Int(_)
            | Tok::Dec(_)
            | Tok::Str(_)
            | Tok::Eof => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub text: String,
    pub span: Span,
}

pub struct Lexed {
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn keyword(word: &str) -> Option<Tok> {
    Some(match word {
        "fn" => Tok::Fn,
        "struct" => Tok::Struct,
        "enum" => Tok::Enum,
        "type" => Tok::Type,
        "const" => Tok::Const,
        "let" => Tok::Let,
        "var" => Tok::Var,
        "if" => Tok::If,
        "else" => Tok::Else,
        "match" => Tok::Match,
        "while" => Tok::While,
        "for" => Tok::For,
        "in" => Tok::In,
        "return" => Tok::Return,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "needs" => Tok::Needs,
        "and" => Tok::And,
        "or" => Tok::Or,
        "not" => Tok::Not,
        "true" => Tok::True,
        "false" => Tok::False,
        _ => return None,
    })
}

pub fn is_value_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some('a'..='z'))
        && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_'))
}

pub fn is_type_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some('A'..='Z')) && chars.all(|c| c.is_ascii_alphanumeric())
}

fn snake_case(word: &str) -> String {
    let mut out = String::new();
    for (i, c) in word.trim_start_matches('_').chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    if out.is_empty() { "x".to_string() } else { out }
}

fn camel_case(word: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for c in word.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.push(c.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

pub fn lex(source: &str) -> Lexed {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut comments = Vec::new();
    let mut diagnostics = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' {
            i += 1;
            continue;
        }
        let start = i;
        if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            let text = source[start..i]
                .trim_end_matches([' ', '\t', '\r'])
                .to_string();
            comments.push(Comment {
                span: Span::new(start, start + text.len()),
                text,
            });
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &source[start..i];
            let span = Span::new(start, i);
            let tok = if let Some(k) = keyword(word) {
                k
            } else if word == "_" {
                Tok::Underscore
            } else if is_value_ident(word) {
                Tok::Ident(word.to_string())
            } else if is_type_ident(word) {
                Tok::TypeIdent(word.to_string())
            } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
                diagnostics.push(
                    Diagnostic::new(
                        Code::E0103,
                        span,
                        format!("`{word}` mixes cases: type and variant names are UpperCamelCase with no underscores"),
                    )
                    .with_suggestion(format!("rename it to `{}`", camel_case(word))),
                );
                Tok::TypeIdent(word.to_string())
            } else {
                diagnostics.push(
                    Diagnostic::new(
                        Code::E0103,
                        span,
                        format!("`{word}` is not a valid name: value and function names are lower_snake_case"),
                    )
                    .with_suggestion(format!("rename it to `{}`", snake_case(word))),
                );
                Tok::Ident(word.to_string())
            };
            tokens.push(Token { tok, span });
            continue;
        }
        if c.is_ascii_digit() {
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                    i += 1;
                }
                let text = &source[start..i];
                let span = Span::new(start, i);
                if let Err(msg) = check_decimal(text) {
                    diagnostics.push(Diagnostic::new(Code::E0104, span, msg));
                }
                tokens.push(Token {
                    tok: Tok::Dec(text.to_string()),
                    span,
                });
                continue;
            }
            let text = &source[start..i];
            let span = Span::new(start, i);
            let value = if !text.bytes().all(|b| b.is_ascii_digit()) {
                diagnostics.push(Diagnostic::new(
                    Code::E0104,
                    span,
                    format!("`{text}` is not a valid integer: only decimal digits are allowed"),
                ));
                0
            } else if text.len() > 1 && text.starts_with('0') {
                let trimmed = text.trim_start_matches('0');
                let canonical = if trimmed.is_empty() { "0" } else { trimmed };
                diagnostics.push(
                    Diagnostic::new(
                        Code::E0104,
                        span,
                        format!("integer `{text}` has a leading zero"),
                    )
                    .with_suggestion(format!("write `{canonical}`")),
                );
                canonical.parse().unwrap_or(0)
            } else {
                match text.parse::<i64>() {
                    Ok(v) => v,
                    Err(_) => {
                        diagnostics.push(Diagnostic::new(
                            Code::E0104,
                            span,
                            format!("integer `{text}` does not fit in 64 bits"),
                        ));
                        0
                    }
                }
            };
            tokens.push(Token {
                tok: Tok::Int(value),
                span,
            });
            continue;
        }
        if c == b'"' {
            i += 1;
            let mut value = String::new();
            let mut closed = false;
            while i < bytes.len() {
                let ch = source[i..].chars().next().unwrap_or('\0');
                if ch == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                if ch == '\n' {
                    break;
                }
                if ch == '\\' {
                    let esc_start = i;
                    i += 1;
                    let next = source[i..].chars().next();
                    match next {
                        Some('n') => {
                            value.push('\n');
                            i += 1;
                        }
                        Some('t') => {
                            value.push('\t');
                            i += 1;
                        }
                        Some('r') => {
                            value.push('\r');
                            i += 1;
                        }
                        Some('\\') => {
                            value.push('\\');
                            i += 1;
                        }
                        Some('"') => {
                            value.push('"');
                            i += 1;
                        }
                        Some('u') => {
                            i += 1;
                            let rest = &source[i..];
                            let parsed = if let Some(body) = rest.strip_prefix('{') {
                                body.find('}').and_then(|close| {
                                    let hex = &body[..close];
                                    if hex.is_empty() || hex.len() > 6 {
                                        return None;
                                    }
                                    u32::from_str_radix(hex, 16)
                                        .ok()
                                        .and_then(char::from_u32)
                                        .map(|c| (c, close + 2))
                                })
                            } else {
                                None
                            };
                            match parsed {
                                Some((ch, len)) => {
                                    value.push(ch);
                                    i += len;
                                }
                                None => diagnostics.push(Diagnostic::new(
                                    Code::E0104,
                                    Span::new(esc_start, i),
                                    "invalid unicode escape: write `\\u{HEX}` with 1 to 6 hex digits naming a valid character",
                                )),
                            }
                        }
                        Some(other) if other != '\n' => {
                            i += other.len_utf8();
                            diagnostics.push(Diagnostic::new(
                                Code::E0104,
                                Span::new(esc_start, i),
                                format!("unknown escape `\\{other}`: allowed escapes are \\n \\t \\r \\\\ \\\" \\u{{HEX}}"),
                            ));
                        }
                        _ => {}
                    }
                    continue;
                }
                value.push(ch);
                i += ch.len_utf8();
            }
            let span = Span::new(start, i);
            if !closed {
                diagnostics.push(Diagnostic::new(
                    Code::E0104,
                    span,
                    "unterminated string literal: strings must close on the same line",
                ));
            }
            tokens.push(Token {
                tok: Tok::Str(value),
                span,
            });
            continue;
        }
        let two = if i + 1 < bytes.len() {
            Some((c, bytes[i + 1]))
        } else {
            None
        };
        let double = match two {
            Some((b'-', b'>')) => Some(Tok::Arrow),
            Some((b'=', b'>')) => Some(Tok::FatArrow),
            Some((b'=', b'=')) => Some(Tok::EqEq),
            Some((b'!', b'=')) => Some(Tok::Ne),
            Some((b'<', b'=')) => Some(Tok::Le),
            Some((b'>', b'=')) => Some(Tok::Ge),
            Some((b'+', b'+')) => Some(Tok::PlusPlus),
            _ => None,
        };
        if let Some(tok) = double {
            i += 2;
            tokens.push(Token {
                tok,
                span: Span::new(start, i),
            });
            continue;
        }
        let single = match c {
            b'(' => Some(Tok::LParen),
            b')' => Some(Tok::RParen),
            b'{' => Some(Tok::LBrace),
            b'}' => Some(Tok::RBrace),
            b'[' => Some(Tok::LBracket),
            b']' => Some(Tok::RBracket),
            b'<' => Some(Tok::Lt),
            b'>' => Some(Tok::Gt),
            b'=' => Some(Tok::Eq),
            b',' => Some(Tok::Comma),
            b';' => Some(Tok::Semi),
            b':' => Some(Tok::Colon),
            b'.' => Some(Tok::Dot),
            b'?' => Some(Tok::Question),
            b'+' => Some(Tok::Plus),
            b'-' => Some(Tok::Minus),
            b'*' => Some(Tok::Star),
            b'/' => Some(Tok::Slash),
            b'%' => Some(Tok::Percent),
            _ => None,
        };
        if let Some(tok) = single {
            i += 1;
            tokens.push(Token {
                tok,
                span: Span::new(start, i),
            });
            continue;
        }
        if c == b'!'
            && i > 0
            && is_ident_byte(bytes[i - 1])
            && matches!(bytes.get(i + 1), Some(b'(' | b'['))
        {
            let mut name_start = i;
            while name_start > 0 && is_ident_byte(bytes[name_start - 1]) {
                name_start -= 1;
            }
            let name = &source[name_start..i];
            let hint = match name {
                "println" | "print" => {
                    "write with `stdout.println(text)` or `stdout.print(text)`; build the text with `++` and `int.to_str(n)`"
                }
                "eprintln" | "eprint" => {
                    "Kavach has no stderr; return `Err(...)` from main to report an error"
                }
                "format" => "build strings with `++`, converting numbers with `int.to_str(n)`",
                "vec" => "write a list literal: `[1, 2, 3]`",
                "panic" | "unreachable" | "todo" | "assert" | "assert_eq" => {
                    "return an `Err(...)` value instead"
                }
                _ => "Kavach has no macros; call a function instead",
            };
            diagnostics.push(
                Diagnostic::new(
                    Code::E0101,
                    Span::new(name_start, i + 1),
                    format!("Kavach has no macros: `{name}!`"),
                )
                .with_suggestion(hint),
            );
            if bytes.get(i + 1) == Some(&b'[')
                && tokens.last().is_some_and(|t| t.span.end as usize == i)
            {
                tokens.pop();
            }
            i += 1;
            continue;
        }
        let substitute = match two {
            Some((b'&', b'&')) => Some((Tok::And, 2, "`&&` is written `and` in Kavach")),
            Some((b'|', b'|')) => Some((Tok::Or, 2, "`||` is written `or` in Kavach")),
            _ if c == b'!' => Some((Tok::Not, 1, "`!` is written `not` in Kavach")),
            _ => None,
        };
        if let Some((tok, len, message)) = substitute {
            i += len;
            let span = Span::new(start, i);
            let word = tok.text();
            diagnostics.push(
                Diagnostic::new(Code::E0101, span, message)
                    .with_suggestion(format!("use `{word}`")),
            );
            tokens.push(Token { tok, span });
            continue;
        }
        let ch = source[i..].chars().next().unwrap_or('\0');
        i += ch.len_utf8().max(1);
        let hint = match ch {
            '&' => Some("use `and`"),
            '|' => Some("use `or`"),
            '!' => Some("use `not`"),
            '\'' => Some("strings use double quotes"),
            _ => None,
        };
        let mut d = Diagnostic::new(
            Code::E0101,
            Span::new(start, i),
            format!("unexpected character `{}`", ch.escape_debug()),
        );
        if let Some(h) = hint {
            d = d.with_suggestion(h);
        }
        diagnostics.push(d);
    }
    tokens.push(Token {
        tok: Tok::Eof,
        span: Span::new(bytes.len(), bytes.len()),
    });
    Lexed {
        tokens,
        comments,
        diagnostics,
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub const DEC_MAX_SCALE: usize = 18;
pub const DEC_MAX_DIGITS: usize = 38;

pub fn decimal_parts(text: &str) -> Option<(i128, u32)> {
    let (whole, frac) = text.split_once('.')?;
    if whole.is_empty() || frac.is_empty() || frac.len() > DEC_MAX_SCALE {
        return None;
    }
    if !whole
        .bytes()
        .chain(frac.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{whole}{frac}");
    let significant = digits.trim_start_matches('0');
    if significant.len() > DEC_MAX_DIGITS {
        return None;
    }
    let m = if significant.is_empty() {
        0
    } else {
        significant.parse::<i128>().ok()?
    };
    Some((m, frac.len() as u32))
}

fn check_decimal(text: &str) -> Result<(), String> {
    let (whole, frac) = text.split_once('.').unwrap_or((text, ""));
    if !whole
        .bytes()
        .chain(frac.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return Err(format!(
            "`{text}` is not a valid decimal: only digits and one `.` are allowed"
        ));
    }
    if whole.len() > 1 && whole.starts_with('0') {
        return Err(format!("decimal `{text}` has a leading zero"));
    }
    if frac.len() > DEC_MAX_SCALE {
        return Err(format!(
            "decimal `{text}` has more than {DEC_MAX_SCALE} decimal places"
        ));
    }
    if decimal_parts(text).is_none() {
        return Err(format!(
            "decimal `{text}` has more than {DEC_MAX_DIGITS} digits"
        ));
    }
    Ok(())
}
