use crate::{Key, Value};
use std::collections::BTreeMap;
use std::rc::Rc;

pub const MAX_DEPTH: usize = 128;
pub const TOO_DEEP: &str = "json nesting deeper than 128 levels";

#[derive(Debug)]
pub struct Json {
    pub depth: usize,
    pub node: Node,
}

#[derive(Debug)]
pub enum Node {
    Null,
    Bool(bool),
    Num(Rc<str>),
    Str(Rc<str>),
    Arr(Rc<Vec<Value>>),
    Obj(Rc<BTreeMap<Key, Value>>),
}

pub fn node(v: &Value) -> &Json {
    match v {
        Value::Json(j) => j,
        other => panic!("expected Json, found {other:?}"),
    }
}

pub fn leaf(n: Node) -> Value {
    Value::Json(Rc::new(Json { depth: 0, node: n }))
}

pub fn container(n: Node) -> Option<Value> {
    let inner = match &n {
        Node::Arr(xs) => xs.iter().map(|x| node(x).depth).max(),
        Node::Obj(m) => m.values().map(|x| node(x).depth).max(),
        _ => Some(0),
    }
    .unwrap_or(0);
    (inner < MAX_DEPTH).then(|| {
        Value::Json(Rc::new(Json {
            depth: inner + 1,
            node: n,
        }))
    })
}

pub fn kind(j: &Json) -> &'static str {
    match j.node {
        Node::Null => "null",
        Node::Bool(_) => "boolean",
        Node::Num(_) => "number",
        Node::Str(_) => "string",
        Node::Arr(_) => "array",
        Node::Obj(_) => "object",
    }
}

pub fn mismatch(want: &str, j: &Json) -> String {
    let found = match kind(j) {
        "null" => "null".to_string(),
        k @ ("array" | "object") => format!("an {k}"),
        k => format!("a {k}"),
    };
    format!("json: expected {want}, found {found}")
}

struct Reader {
    c: Vec<char>,
    i: usize,
}

impl Reader {
    fn fail(&self, at: usize, what: &str) -> String {
        let before = &self.c[..at];
        let line = 1 + before.iter().filter(|c| **c == '\n').count();
        let col = 1 + before.iter().rev().take_while(|c| **c != '\n').count();
        format!("json: {what} at line {line}, column {col}")
    }

    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn skip_space(&mut self) {
        while let Some(' ' | '\t' | '\n' | '\r') = self.peek() {
            self.i += 1;
        }
    }

    fn keyword(&mut self, word: &str, n: Node) -> Result<Value, String> {
        let w: Vec<char> = word.chars().collect();
        if self.c[self.i..].starts_with(&w) {
            self.i += w.len();
            Ok(leaf(n))
        } else {
            Err(self.fail(self.i, "expected a value"))
        }
    }

    fn value(&mut self, level: usize) -> Result<Value, String> {
        self.skip_space();
        match self.peek() {
            Some('[') => self.array(level),
            Some('{') => self.object(level),
            Some('"') => Ok(leaf(Node::Str(self.string()?.into()))),
            Some('-' | '0'..='9') => self.number(),
            Some('t') => self.keyword("true", Node::Bool(true)),
            Some('f') => self.keyword("false", Node::Bool(false)),
            Some('n') => self.keyword("null", Node::Null),
            _ => Err(self.fail(self.i, "expected a value")),
        }
    }

    fn open(&mut self, level: usize) -> Result<(), String> {
        if level >= MAX_DEPTH {
            return Err(self.fail(self.i, "nesting deeper than 128 levels"));
        }
        self.i += 1;
        self.skip_space();
        Ok(())
    }

    fn array(&mut self, level: usize) -> Result<Value, String> {
        self.open(level)?;
        let mut xs = Vec::new();
        if self.peek() != Some(']') {
            loop {
                xs.push(self.value(level + 1)?);
                self.skip_space();
                match self.peek() {
                    Some(',') => self.i += 1,
                    Some(']') => break,
                    _ => return Err(self.fail(self.i, "expected `,` or `]`")),
                }
            }
        }
        self.i += 1;
        Ok(container(Node::Arr(Rc::new(xs))).expect("depth checked while reading"))
    }

    fn object(&mut self, level: usize) -> Result<Value, String> {
        self.open(level)?;
        let mut m = BTreeMap::new();
        if self.peek() != Some('}') {
            loop {
                self.skip_space();
                if self.peek() != Some('"') {
                    return Err(self.fail(self.i, "expected a string key"));
                }
                let k = self.string()?;
                self.skip_space();
                if self.peek() != Some(':') {
                    return Err(self.fail(self.i, "expected `:`"));
                }
                self.i += 1;
                let v = self.value(level + 1)?;
                m.insert(Key::Str(k.into()), v);
                self.skip_space();
                match self.peek() {
                    Some(',') => self.i += 1,
                    Some('}') => break,
                    _ => return Err(self.fail(self.i, "expected `,` or `}`")),
                }
            }
        }
        self.i += 1;
        Ok(container(Node::Obj(Rc::new(m))).expect("depth checked while reading"))
    }

    fn hex(&self, at: usize) -> Option<u32> {
        let h: String = self.c.get(at..at + 4)?.iter().collect();
        if !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(&h, 16).ok()
    }

    fn string(&mut self) -> Result<String, String> {
        let open = self.i;
        self.i += 1;
        let mut out = String::new();
        loop {
            let c = self
                .peek()
                .ok_or_else(|| self.fail(open, "unterminated string"))?;
            if c == '"' {
                self.i += 1;
                return Ok(out);
            }
            if (c as u32) < 0x20 {
                return Err(self.fail(self.i, "control character in string"));
            }
            if c != '\\' {
                out.push(c);
                self.i += 1;
                continue;
            }
            let at = self.i;
            let bad = || self.fail(at, "invalid escape");
            let e = self.c.get(at + 1).copied();
            let plain = match e {
                Some('"') => '"',
                Some('\\') => '\\',
                Some('/') => '/',
                Some('b') => '\u{8}',
                Some('f') => '\u{c}',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('u') => {
                    let hi = self.hex(at + 2).ok_or_else(bad)?;
                    let (code, used) = match hi {
                        0xD800..=0xDBFF => {
                            let low = match (self.c.get(at + 6), self.c.get(at + 7)) {
                                (Some('\\'), Some('u')) => self.hex(at + 8),
                                _ => None,
                            };
                            match low {
                                Some(lo @ 0xDC00..=0xDFFF) => {
                                    (0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00), 12)
                                }
                                _ => return Err(bad()),
                            }
                        }
                        0xDC00..=0xDFFF => return Err(bad()),
                        _ => (hi, 6),
                    };
                    out.push(char::from_u32(code).expect("a scalar value"));
                    self.i += used;
                    continue;
                }
                _ => return Err(bad()),
            };
            out.push(plain);
            self.i += 2;
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        while let Some('0'..='9' | '+' | '-' | '.' | 'e' | 'E') = self.peek() {
            self.i += 1;
        }
        let text: String = self.c[start..self.i].iter().collect();
        if valid_number(&text) {
            Ok(leaf(Node::Num(text.into())))
        } else {
            Err(self.fail(start, "invalid number"))
        }
    }
}

fn valid_number(s: &str) -> bool {
    let all_digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let s = s.strip_prefix('-').unwrap_or(s);
    let (mantissa, exponent) = match s.find(['e', 'E']) {
        Some(k) => (&s[..k], Some(&s[k + 1..])),
        None => (s, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (mantissa, None),
    };
    (whole == "0" || (all_digits(whole) && !whole.starts_with('0')))
        && fraction.is_none_or(all_digits)
        && exponent.is_none_or(|e| all_digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}

pub fn parse(text: &str) -> Result<Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut r = Reader {
        c: text.chars().collect(),
        i: 0,
    };
    let v = r.value(0)?;
    r.skip_space();
    if r.i < r.c.len() {
        return Err(r.fail(r.i, "unexpected text after the value"));
    }
    Ok(v)
}

fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn line_break(out: &mut String, indent: usize, level: usize) {
    if indent > 0 {
        out.push('\n');
        out.push_str(&" ".repeat(indent * level));
    }
}

pub fn render(v: &Value, indent: usize, level: usize, out: &mut String) {
    match &node(v).node {
        Node::Null => out.push_str("null"),
        Node::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Node::Num(n) => out.push_str(n),
        Node::Str(s) => quote(s, out),
        Node::Arr(xs) if xs.is_empty() => out.push_str("[]"),
        Node::Obj(m) if m.is_empty() => out.push_str("{}"),
        Node::Arr(xs) => {
            out.push('[');
            for (k, x) in xs.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                line_break(out, indent, level + 1);
                render(x, indent, level + 1, out);
            }
            line_break(out, indent, level);
            out.push(']');
        }
        Node::Obj(m) => {
            out.push('{');
            for (k, (name, x)) in m.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                line_break(out, indent, level + 1);
                let Key::Str(name) = name else {
                    panic!("json object keys are strings")
                };
                quote(name, out);
                out.push_str(if indent > 0 { ": " } else { ":" });
                render(x, indent, level + 1, out);
            }
            line_break(out, indent, level);
            out.push('}');
        }
    }
}

fn number(v: &Value) -> Result<Rc<str>, String> {
    match &node(v).node {
        Node::Num(t) => Ok(t.clone()),
        _ => Err(mismatch("a number", node(v))),
    }
}

pub fn get(v: &Value, key: &str) -> Result<Value, String> {
    match &node(v).node {
        Node::Obj(m) => m
            .get(&Key::Str(key.into()))
            .cloned()
            .ok_or_else(|| format!("json: field `{key}` is missing")),
        _ => Err(mismatch("an object", node(v))),
    }
}

pub fn at(v: &Value, i: i64) -> Result<Value, String> {
    match &node(v).node {
        Node::Arr(xs) => usize::try_from(i)
            .ok()
            .and_then(|k| xs.get(k))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "json: index {i} is out of range for an array of length {}",
                    xs.len()
                )
            }),
        _ => Err(mismatch("an array", node(v))),
    }
}

pub fn has(v: &Value, key: &str) -> bool {
    matches!(&node(v).node, Node::Obj(m) if m.contains_key(&Key::Str(key.into())))
}

pub fn read(v: &Value, want: &str) -> Result<Value, String> {
    match (&node(v).node, want) {
        (Node::Str(s), "a string") => Ok(Value::Str(s.clone())),
        (Node::Bool(b), "a boolean") => Ok(Value::Bool(*b)),
        (Node::Arr(xs), "an array") => Ok(Value::List(xs.clone())),
        (Node::Obj(m), "an object") => Ok(Value::Map(m.clone())),
        _ => Err(mismatch(want, node(v))),
    }
}

pub fn as_dec(v: &Value) -> Result<Value, String> {
    let t = number(v)?;
    crate::dec::Dec::parse(&t)
        .map(Value::Dec)
        .ok_or_else(|| format!("json: number `{t}` does not fit a Dec"))
}

pub fn as_int(v: &Value) -> Result<Value, String> {
    let t = number(v)?;
    let too_big = || format!("json: number `{t}` does not fit an Int");
    let d = crate::dec::Dec::parse(&t).ok_or_else(too_big)?;
    if d.m % 10i128.pow(d.s) != 0 {
        return Err(format!("json: number `{t}` is not a whole number"));
    }
    d.to_int().map(Value::Int).ok_or_else(too_big)
}
