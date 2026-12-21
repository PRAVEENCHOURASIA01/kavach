pub type Table = Vec<(usize, Vec<String>)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    RowStart,
    FieldStart,
    Unquoted,
    Quoted,
    QuoteSeen,
}

pub fn table(text: &str, sep: char) -> Result<Table, String> {
    let chars: Vec<char> = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .collect();
    let mut rows: Table = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let (mut line, mut row_line, mut quote_line) = (1, 1, 1);
    let mut state = State::RowStart;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let eol = match c {
            '\n' => 1,
            '\r' if chars.get(i + 1) == Some(&'\n') => 2,
            _ => 0,
        };
        state = match state {
            State::RowStart if eol > 0 => State::RowStart,
            State::RowStart | State::FieldStart => {
                if state == State::RowStart {
                    row_line = line;
                }
                if c == '"' {
                    quote_line = line;
                    State::Quoted
                } else if c == sep {
                    row.push(String::new());
                    State::FieldStart
                } else if eol > 0 {
                    finish(&mut rows, row_line, &mut row, &mut field);
                    State::RowStart
                } else {
                    field.push(c);
                    State::Unquoted
                }
            }
            State::Unquoted | State::QuoteSeen if c == sep => {
                row.push(std::mem::take(&mut field));
                State::FieldStart
            }
            State::Unquoted | State::QuoteSeen if eol > 0 => {
                finish(&mut rows, row_line, &mut row, &mut field);
                State::RowStart
            }
            State::QuoteSeen if c == '"' => {
                field.push('"');
                State::Quoted
            }
            State::Unquoted | State::QuoteSeen => {
                field.push(c);
                State::Unquoted
            }
            State::Quoted if c == '"' => State::QuoteSeen,
            State::Quoted => {
                field.push(c);
                State::Quoted
            }
        };
        if eol > 0 && state != State::Quoted {
            line += 1;
            i += eol;
        } else {
            if c == '\n' {
                line += 1;
            }
            i += 1;
        }
    }
    match state {
        State::RowStart => {}
        State::Quoted => {
            return Err(format!(
                "csv: unterminated quote starting on line {quote_line}"
            ));
        }
        _ => {
            row.push(field);
            rows.push((row_line, row));
        }
    }
    Ok(rows)
}

fn finish(rows: &mut Table, line: usize, row: &mut Vec<String>, field: &mut String) {
    row.push(std::mem::take(field));
    rows.push((line, std::mem::take(row)));
}

pub fn separator(sep: &str) -> Result<char, String> {
    let mut cs = sep.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) if c.is_ascii() && !matches!(c, '"' | '\r' | '\n') => Ok(c),
        _ => Err(
            "csv: the separator must be one ASCII character other than a quote or a line break"
                .into(),
        ),
    }
}

pub fn records(text: &str, sep: char) -> Result<Vec<Vec<(String, String)>>, String> {
    let rows = table(text, sep)?;
    let Some(((_, header), rest)) = rows.split_first() else {
        return Ok(Vec::new());
    };
    let mut seen = std::collections::HashSet::new();
    for name in header {
        if !seen.insert(name) {
            return Err(format!("csv: the header has `{name}` twice"));
        }
    }
    rest.iter()
        .map(|(line, row)| {
            if row.len() == header.len() {
                Ok(header.iter().cloned().zip(row.iter().cloned()).collect())
            } else {
                Err(format!(
                    "csv: line {line} has {} field{}, but the header has {}",
                    row.len(),
                    if row.len() == 1 { "" } else { "s" },
                    header.len()
                ))
            }
        })
        .collect()
}

pub fn render(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .map(|f| {
                let needs = f.contains([',', '"', '\n', '\r']) || (f.is_empty() && row.len() == 1);
                if needs {
                    format!("\"{}\"", f.replace('"', "\"\""))
                } else {
                    f.clone()
                }
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}
