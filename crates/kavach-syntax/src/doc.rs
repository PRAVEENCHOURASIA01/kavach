#[derive(Debug, Clone)]
pub enum Doc {
    Text(String),
    Line,
    SoftLine,
    HardLine,
    Concat(Vec<Doc>),
    Group(Box<Doc>),
    Nest(usize, Box<Doc>),
    IfBreak(&'static str, &'static str),
}

pub fn text(s: impl Into<String>) -> Doc {
    Doc::Text(s.into())
}

pub fn concat(parts: Vec<Doc>) -> Doc {
    Doc::Concat(parts)
}

pub fn group(d: Doc) -> Doc {
    Doc::Group(Box::new(d))
}

pub fn nest(d: Doc) -> Doc {
    Doc::Nest(4, Box::new(d))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flat,
    Break,
}

pub fn render(doc: &Doc, width: usize) -> String {
    let mut out = String::new();
    let mut col: usize = 0;
    let mut stack: Vec<(usize, Mode, &Doc)> = vec![(0, Mode::Break, doc)];
    while let Some((indent, mode, d)) = stack.pop() {
        match d {
            Doc::Text(s) => {
                out.push_str(s);
                col += s.chars().count();
            }
            Doc::Line | Doc::SoftLine | Doc::HardLine => {
                let flat = mode == Mode::Flat && !matches!(d, Doc::HardLine);
                if flat {
                    if matches!(d, Doc::Line) {
                        out.push(' ');
                        col += 1;
                    }
                } else {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\n');
                    out.extend(std::iter::repeat_n(' ', indent));
                    col = indent;
                }
            }
            Doc::Concat(parts) => {
                for p in parts.iter().rev() {
                    stack.push((indent, mode, p));
                }
            }
            Doc::Nest(n, inner) => stack.push((indent + n, mode, inner)),
            Doc::IfBreak(broken, flat) => {
                let s = if mode == Mode::Break { broken } else { flat };
                out.push_str(s);
                col += s.chars().count();
            }
            Doc::Group(inner) => {
                if mode == Mode::Flat {
                    stack.push((indent, Mode::Flat, inner));
                } else {
                    let remaining = width as isize - col as isize;
                    let m = if fits(remaining, (indent, Mode::Flat, inner), &stack) {
                        Mode::Flat
                    } else {
                        Mode::Break
                    };
                    stack.push((indent, m, inner));
                }
            }
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn fits(mut remaining: isize, first: (usize, Mode, &Doc), rest: &[(usize, Mode, &Doc)]) -> bool {
    let mut stack: Vec<(Mode, &Doc)> = vec![(first.1, first.2)];
    let mut rest_idx = rest.len();
    loop {
        if remaining < 0 {
            return false;
        }
        let (mode, d) = match stack.pop() {
            Some(x) => x,
            None => {
                if rest_idx == 0 {
                    return true;
                }
                rest_idx -= 1;
                (rest[rest_idx].1, rest[rest_idx].2)
            }
        };
        match d {
            Doc::Text(s) => remaining -= s.chars().count() as isize,
            Doc::Line | Doc::SoftLine => {
                if mode == Mode::Break {
                    return true;
                }
                if matches!(d, Doc::Line) {
                    remaining -= 1;
                }
            }
            Doc::HardLine => {
                return mode == Mode::Break;
            }
            Doc::Concat(parts) => {
                for p in parts.iter().rev() {
                    stack.push((mode, p));
                }
            }
            Doc::Nest(_, inner) | Doc::Group(inner) => stack.push((mode, inner)),
            Doc::IfBreak(broken, flat) => {
                let s = if mode == Mode::Break { broken } else { flat };
                remaining -= s.chars().count() as isize;
            }
        }
    }
}
