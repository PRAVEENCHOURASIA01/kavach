//! Splits source text into tokens.

use crate::ast::{Pos, Problem};
use num_bigint::BigInt;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(BigInt),
    /// Digits with a point: the number without its point, and how many digits follow it.
    Decimal(BigInt, u32),
    Text(String),
    Name(String),
    Word(&'static str),
    Sym(&'static str),
    Newline,
    End,
}

const WORDS: &[&str] = &[
    "fn", "requires", "ensures", "let", "var", "if", "else", "return", "and", "or", "not",
    "implies", "true", "false", "result", "round", "for", "in", "while", "invariant", "all", "any",
    "sum", "len", "push", "struct", "enum", "match",
];

/// Part of the language plan, but not in this version yet.
const LATER: &[&str] = &["decreases"];

// Longest first, so `<=` is not read as `<` then `=`.
const SYMBOLS: &[&str] = &[
    "->", "=>", "..", "==", "!=", "<=", ">=", "<", ">", "=", "+", "-", "*", "/", "%", "(", ")", "{", "}", ",",
    ":", "[", "]", ".",
];

/// Habits from other languages, and what to write instead.
const HABITS: &[(&str, &str, &str)] = &[
    ("&&", "`&&` is not used in Kavach", "write `and`"),
    ("||", "`||` is not used in Kavach", "write `or`"),
    ("++", "`++` is not used in Kavach", "write `x = x + 1`"),
    ("+=", "`+=` is not used in Kavach", "write `x = x + ...`"),
    ("-=", "`-=` is not used in Kavach", "write `x = x - ...`"),
    ("*=", "`*=` is not used in Kavach", "write `x = x * ...`"),
    ("/=", "`/=` is not used in Kavach", "write `x = x / ...`"),
    ("/*", "Block comments are not used in Kavach", "start each comment line with `//`"),
    (";", "Kavach does not use semicolons", "remove `;` and put each statement on its own line"),
    ("!", "`!` is not used in Kavach", "write `not`"),
];

/// Characters that can make text look different from what it is. A contract
/// is approved by reading it, so these are never allowed.
fn is_deceptive(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
        || matches!(c,
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
            | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
}

pub fn lex(file: &str, source: &str) -> Result<Vec<(Tok, Pos)>, Problem> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens: Vec<(Tok, Pos)> = Vec::new();
    let (mut i, mut pos) = (0, Pos { line: 1, col: 1 });
    let problem = |pos: Pos, message: String, fix: &str| Problem {
        file: file.to_string(),
        line: pos.line,
        column: pos.col,
        message,
        fix: fix.to_string(),
    };

    let mut at = Pos { line: 1, col: 1 };
    for &c in &chars {
        if is_deceptive(c) {
            return Err(problem(
                at,
                format!("This file contains an invisible or control character (U+{:04X})", c as u32),
                "delete it; Kavach refuses characters that could make a rule look different from what it says",
            ));
        }
        at = if c == '\n' { Pos { line: at.line + 1, col: 1 } } else { Pos { col: at.col + 1, ..at } };
    }

    while i < chars.len() {
        let c = chars[i];
        let start = pos;
        let rest_starts = |s: &str| s.chars().enumerate().all(|(k, ch)| chars.get(i + k) == Some(&ch));

        if c == '\n' {
            tokens.push((Tok::Newline, start));
            i += 1;
            pos = Pos { line: pos.line + 1, col: 1 };
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            pos.col += 1;
            continue;
        }
        if rest_starts("//") {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        let mut end = i;
        let token = if c.is_ascii_digit() {
            while end < chars.len() && (chars[end].is_ascii_alphanumeric() || matches!(chars[end], '_' | '.')) {
                // `0..n` is a range, not a decimal.
                if chars[end] == '.' && chars.get(end + 1) == Some(&'.') {
                    break;
                }
                end += 1;
            }
            let text: String = chars[i..end].iter().collect();
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            match text.split_once('.') {
                None if digits(&text) => Tok::Int(text.parse().expect("only digits")),
                Some((whole, part)) if digits(whole) && digits(part) => {
                    Tok::Decimal(format!("{whole}{part}").parse().expect("only digits"), part.len() as u32)
                }
                _ => return Err(problem(start, format!("`{text}` is not a number"), "write digits only, like `1000000` or `0.05`")),
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
                end += 1;
            }
            let text: String = chars[i..end].iter().collect();
            if let Some(word) = WORDS.iter().find(|w| **w == text) {
                Tok::Word(word)
            } else if LATER.contains(&text.as_str()) {
                return Err(problem(start, format!("`{text}` is not in this version of Kavach yet"), "this version has `Int`, `Decimal`, `Bool`, `let`, `var`, `if` and `return`; if this was a name, choose another one"));
            } else {
                Tok::Name(text)
            }
        } else if c == '"' {
            end += 1;
            while end < chars.len() && chars[end] != '"' && chars[end] != '\n' {
                if chars[end] == '\\' && chars.get(end + 1).is_some_and(|ch| *ch != '\n') {
                    end += 1;
                }
                end += 1;
            }
            if chars.get(end) != Some(&'"') {
                return Err(problem(start, "This text has no closing quote".into(), "add `\"` before the end of the line"));
            }
            end += 1;
            let raw: String = chars[i..end].iter().collect();
            let text: String = serde_json::from_str(&raw).map_err(|_| problem(start,
                "This text uses an invalid escape or a raw control character".into(), "use JSON string escapes like `\\n`, `\\t`, `\\\"` or `\\\\`"))?;
            if text.chars().any(is_deceptive) {
                return Err(problem(start, "This text decodes to an invisible or control character".into(), "remove the character from the quoted text"));
            }
            Tok::Text(text)
        } else if let Some((_, message, fix)) = HABITS.iter().find(|(s, ..)| rest_starts(s) && !(*s == "!" && rest_starts("!="))) {
            return Err(problem(start, message.to_string(), fix));
        } else if let Some(sym) = SYMBOLS.iter().find(|s| rest_starts(s)) {
            end += sym.len();
            Tok::Sym(sym)
        } else {
            return Err(problem(start, format!("`{c}` has no meaning in Kavach"), "remove it"));
        };
        pos.col += (end - i) as u32;
        i = end;
        tokens.push((token, start));
    }
    tokens.push((Tok::Newline, pos));
    tokens.push((Tok::End, pos));
    Ok(join_lines(tokens))
}

/// A line break ends a statement, except where the statement clearly goes on:
/// inside brackets, after an operator, or before a line that starts with one.
fn join_lines(tokens: Vec<(Tok, Pos)>) -> Vec<(Tok, Pos)> {
    fn is_operator(t: &Tok) -> bool {
        matches!(
            t,
            Tok::Word("and" | "or" | "implies")
                | Tok::Sym("->" | "==" | "!=" | "<=" | ">=" | "<" | ">" | "=" | "+" | "-" | "*" | "/" | "%" | "," | ":")
        )
    }
    let mut out: Vec<(Tok, Pos)> = Vec::new();
    let mut brackets = 0i32;
    for (k, (tok, pos)) in tokens.iter().enumerate() {
        match tok {
            Tok::Sym("(" | "[") => brackets += 1,
            Tok::Sym(")" | "]") => brackets -= 1,
            // A block always starts fresh, so a missing `)` cannot swallow the rest of the file.
            Tok::Sym("{" | "}") => brackets = 0,
            _ => {}
        }
        if *tok == Tok::Newline {
            let next = tokens[k + 1..].iter().map(|(t, _)| t).find(|t| **t != Tok::Newline);
            let goes_on = brackets > 0
                || out.last().is_none_or(|(p, _)| *p == Tok::Newline || is_operator(p) || *p == Tok::Word("not"))
                || next.is_some_and(|n| is_operator(n) || *n == Tok::Word("else"));
            if goes_on {
                continue;
            }
        }
        out.push((tok.clone(), *pos));
    }
    out
}
