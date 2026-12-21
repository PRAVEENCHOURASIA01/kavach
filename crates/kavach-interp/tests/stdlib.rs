use kavach_interp::{Io, Outcome as IOutcome};
use kavach_perm::Manifest;
use kavach_run::{Options, Outcome as ROutcome};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const HELPERS: &str = r#"fn show(xs: List<Dec>) -> List<Str> {
    var out: List<Str> = [];
    for x in xs {
        out = list.push(out, dec.to_str(x));
    }
    out
}

fn esc(s: Str) -> Str {
    str.join(str.split(str.join(str.split(s, "\r"), "\\r"), "\n"), "\\n")
}

fn rows(t: List<List<Str>>) -> Str {
    var out: List<Str> = [];
    for r in t {
        var cells: List<Str> = [];
        for f in r {
            cells = list.push(cells, esc(f));
        }
        out = list.push(out, "[" ++ str.join(cells, "|") ++ "]");
    }
    str.join(out, "")
}

fn recs(xs: List<Map<Str, Str>>) -> Str {
    var out: List<Str> = [];
    for m in xs {
        var cells: List<Str> = [];
        for k in map.keys(m) {
            let v = match map.get(m, k) {
                Some(x) => x,
                None => "?",
            };
            cells = list.push(cells, esc(k) ++ "=" ++ esc(v));
        }
        out = list.push(out, "{" ++ str.join(cells, "|") ++ "}");
    }
    str.join(out, "")
}

fn parsed(r: Result<List<List<Str>>, Error>) -> Str {
    match r {
        Ok(t) => rows(t),
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

fn records(r: Result<List<Map<Str, Str>>, Error>) -> Str {
    match r {
        Ok(t) => recs(t),
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

"#;

fn program(body: &str) -> String {
    format!("{HELPERS}fn main() -> Result<Unit, Error> needs stdout {{\n{body}\n    Ok(())\n}}\n")
}

fn run_both(source: &str) -> (String, String) {
    let manifest =
        Manifest::parse("[package]\nname = \"t\"\n[permissions]\nstdout = true\n").unwrap();
    let parsed = kavach_syntax::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "does not parse: {:?}\n{source}",
        parsed.diagnostics
    );
    let checked = kavach_check::check_program_with(&parsed.program, Some(&manifest));
    if let Some(d) = checked.diagnostics.first() {
        panic!("does not check:\n{}", d.render("t.kv", source));
    }
    let mut io = Io::new(b"");
    let interp = kavach_interp::run(&parsed.program, &checked, &mut io);
    let interp = format!(
        "{}{}",
        String::from_utf8_lossy(&io.stdout),
        match interp {
            IOutcome::Ok => String::new(),
            IOutcome::Failed(m) => format!("error: {m}"),
            IOutcome::Trapped(m) => format!("trap: {m}"),
        }
    );
    let wasm = kavach_codegen::compile(&parsed.program, &checked).unwrap();
    let out = Buf::default();
    let mut opts = Options::new(".");
    opts.stdout = Box::new(out.clone());
    opts.env = Vec::new();
    let got = kavach_run::run(&wasm, &manifest, opts);
    let compiled = format!(
        "{}{}",
        String::from_utf8_lossy(&out.0.lock().unwrap()),
        match got {
            ROutcome::Ok => String::new(),
            ROutcome::Failed(m) => format!("error: {m}"),
            ROutcome::Trapped(m) => format!("trap: {m}"),
            other => format!("{other:?}"),
        }
    );
    (interp, compiled)
}

fn expect(body: &str, want: &str) {
    let source = program(body);
    let (interp, compiled) = run_both(&source);
    assert_eq!(interp, want, "interpreter output for:\n{source}");
    assert_eq!(compiled, want, "compiled output for:\n{source}");
}

fn lines(exprs: &[&str]) -> String {
    exprs
        .iter()
        .map(|e| format!("    stdout.println({e});\n"))
        .collect()
}

#[test]
fn decimal_literals_keep_their_places() {
    expect(
        &lines(&[
            "dec.to_str(1.50)",
            "dec.to_str(0.05)",
            "dec.to_str(-0.5)",
            "dec.to_str(0.0)",
            "dec.to_str(12.000)",
        ]),
        "1.50\n0.05\n-0.5\n0.0\n12.000\n",
    );
}

#[test]
fn decimal_arithmetic_is_exact() {
    expect(
        &lines(&[
            "dec.to_str(1.5 + 2.25)",
            "dec.to_str(1.50 - 2.0)",
            "dec.to_str(1.25 * 4.0)",
            "dec.to_str(0.1 + 0.2)",
            "if (0.1 + 0.2) == 0.3 { \"exact\" } else { \"inexact\" }",
            "dec.to_str(-(2.5 * 0.5))",
            "dec.to_str(0.000000001 * 0.000000001)",
            "dec.to_str(0.0000000001 * 0.000000001)",
            "dec.to_str(0.0000000005 * 0.000000001)",
        ]),
        "3.75\n-0.50\n5.000\n0.3\nexact\n-1.25\n0.000000000000000001\n0.000000000000000000\n0.000000000000000001\n",
    );
}

#[test]
fn rounding_is_half_away_from_zero() {
    expect(
        &lines(&[
            "dec.to_str(dec.round(2.345, 2))",
            "dec.to_str(dec.round(-2.345, 2))",
            "dec.to_str(dec.round(2.5, 0))",
            "dec.to_str(dec.round(-2.5, 0))",
            "dec.to_str(dec.round(2.4999, 0))",
            "dec.to_str(dec.round(12.0, 2))",
        ]),
        "2.35\n-2.35\n3\n-3\n2\n12.00\n",
    );
}

#[test]
fn decimal_division_rounds_to_the_places_asked_for() {
    expect(
        &lines(&[
            "dec.to_str(dec.div(10.0, 3.0, 4))",
            "dec.to_str(dec.div(2.0, 3.0, 2))",
            "dec.to_str(dec.div(-2.0, 3.0, 2))",
            "dec.to_str(dec.div(1.0, 8.0, 2))",
            "dec.to_str(dec.div(7.50, 0.25, 0))",
            "dec.to_str(dec.div(1.0, -0.003, 3))",
        ]),
        "3.3333\n0.67\n-0.67\n0.13\n30\n-333.333\n",
    );
}

#[test]
fn decimal_comparisons_are_numeric() {
    expect(
        &lines(&[
            "if 1.5 == 1.50 { \"eq\" } else { \"ne\" }",
            "if 2.0 > 1.99 { \"gt\" } else { \"le\" }",
            "if -1.5 < -1.0 { \"lt\" } else { \"ge\" }",
            "if 0.0 != -0.0 { \"ne\" } else { \"eq\" }",
            "if 3.10 >= 3.1 { \"ge\" } else { \"lt\" }",
        ]),
        "eq\ngt\nlt\neq\nge\n",
    );
}

#[test]
fn decimals_parse_from_text() {
    expect(
        &format!(
            "{}    match dec.parse(\"abc\") {{\n        Ok(d) => stdout.println(dec.to_str(d)),\n        Err(_) => stdout.println(\"bad\"),\n    }}\n    let d = dec.parse(\" 1\")?;\n    stdout.println(dec.to_str(d));\n",
            lines(&[
                "dec.to_str(dec.parse(\"12.50\")?)",
                "dec.to_str(dec.parse(\"-3\")?)",
                "dec.to_str(dec.parse(\"+.5\")?)",
                "dec.to_str(dec.parse(\"5.\")?)",
                "dec.to_str(dec.parse(\"1e3\")?)",
                "dec.to_str(dec.parse(\"2.5E-3\")?)",
                "dec.to_str(dec.parse(\"1.000e2\")?)",
                "dec.to_str(dec.parse(\"0e-99999999999\")?)",
                "dec.to_str(dec.parse(\"00012.30\")?)",
            ])
        ),
        "12.50\n-3\n0.5\n5\n1000\n0.0025\n100.0\n0.000000000000000000\n12.30\nbad\nerror: BadInput(\"invalid decimal:  1\")",
    );
}

#[test]
fn decimals_reject_what_they_cannot_hold() {
    for text in [
        "1e-19",
        "1e39",
        "1.2.3",
        "1e",
        "e5",
        "",
        "-",
        "1,000",
        "Infinity",
        "0x10",
        "123456789012345678901234567890123456789",
    ] {
        expect(
            &format!(
                "    match dec.parse(\"{text}\") {{\n        Ok(d) => stdout.println(dec.to_str(d)),\n        Err(_) => stdout.println(\"bad\"),\n    }}\n"
            ),
            "bad\n",
        );
    }
}

#[test]
fn decimals_convert_sort_and_take_absolute_values() {
    expect(
        &lines(&[
            "int.to_str(dec.to_int(-7.9))",
            "int.to_str(dec.to_int(7.9))",
            "dec.to_str(dec.from_int(42))",
            "dec.to_str(dec.abs(-3.10))",
            "str.join(list_strs(list.sort([2.5, -1.0, 2.25, 0.0, -1.5])), \" \")",
        ])
        .replace("list_strs", "show"),
        "-7\n7\n42\n3.10\n-1.5 -1.0 0.0 2.25 2.5\n",
    );
}

#[test]
fn decimal_faults_trap() {
    expect(
        &lines(&["dec.to_str(99999999999999999999.0 * 99999999999999999999.0)"]),
        "trap: decimal overflow",
    );
    expect(
        &lines(&["dec.to_str(dec.round(1.5, 19))"]),
        "trap: decimal places must be between 0 and 18",
    );
    expect(
        &lines(&["dec.to_str(dec.round(1.5, -1))"]),
        "trap: decimal places must be between 0 and 18",
    );
    expect(
        &lines(&["dec.to_str(dec.div(1.0, 0.0, 2))"]),
        "trap: division by zero",
    );
    expect(
        &lines(&["int.to_str(dec.to_int(dec.parse(\"1e20\")?))"]),
        "trap: integer overflow",
    );
}

struct Seq(u64);

impl Seq {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn digits(&mut self, n: u64) -> String {
        (0..n)
            .map(|_| char::from(b'0' + self.below(10) as u8))
            .collect()
    }
    fn decimal(&mut self) -> String {
        let whole = match self.below(3) {
            0 => "0".to_string(),
            _ => {
                let (lead, n) = (1 + self.below(9), self.below(6));
                format!("{lead}{}", self.digits(n))
            }
        };
        let n = self.below(12);
        let frac = format!("{}{}", self.digits(n), 1 + self.below(9));
        let lit = format!("{whole}.{frac}");
        if self.below(2) == 0 {
            format!("(-{lit})")
        } else {
            lit
        }
    }
}

#[test]
fn random_decimal_operations_agree() {
    let mut r = Seq(0x9E37_79B9_7F4A_7C15);
    for _ in 0..12 {
        let mut body = String::new();
        for _ in 0..60 {
            let (a, b) = (r.decimal(), r.decimal());
            let e = match r.below(8) {
                0 => format!("dec.to_str({a} + {b})"),
                1 => format!("dec.to_str({a} - {b})"),
                2 => format!("dec.to_str({a} * {b})"),
                3 => format!("dec.to_str(dec.round({a}, {}))", r.below(19)),
                4 => format!("dec.to_str(dec.div({a}, {b}, {}))", r.below(7)),
                5 => format!("if {a} < {b} {{ \"lt\" }} else {{ \"ge\" }}"),
                6 => format!("dec.to_str(dec.parse(dec.to_str({a}))?)"),
                _ => format!("int.to_str(dec.to_int({a}))"),
            };
            body.push_str(&format!("    stdout.println({e});\n"));
        }
        let source = program(&body);
        let (interp, compiled) = run_both(&source);
        assert!(!interp.contains("trap"), "{interp}");
        assert_eq!(interp, compiled, "for:\n{source}");
    }
}

fn kv_lit(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[test]
fn csv_reads_quotes_line_breaks_and_blank_lines() {
    expect(
        &lines(&[
            r#"parsed(csv.parse("a,b\n1,2\n"))"#,
            r#"parsed(csv.parse("\"x, y\",\"say \"\"hi\"\"\",\"two\nlines\"\r\n3,4,5"))"#,
            r#"parsed(csv.parse("a,,c\n\n\r\n,\nlast"))"#,
            r#"parsed(csv.parse("\u{feff}name\r\nAda\r\n"))"#,
            r#"parsed(csv.parse("\"ab\"cd,x\"y,\"\"\nlone\rcr\r"))"#,
            r#"parsed(csv.parse("a,"))"#,
            r#"parsed(csv.parse(" padded , é,日本"))"#,
            r#"parsed(csv.parse(""))"#,
        ]),
        "[a|b][1|2]\n[x, y|say \"hi\"|two\\nlines][3|4|5]\n[a||c][|][last]\n[name][Ada]\n[abcd|x\"y|][lone\\rcr\\r]\n[a|]\n[ padded | é|日本]\n\n",
    );
}

#[test]
fn csv_reports_unterminated_quotes_with_their_line() {
    expect(
        &lines(&[
            r#"parsed(csv.parse("a,\"open\nstill open"))"#,
            r#"parsed(csv.parse("ok\n\n\"x\"\"\n"))"#,
            r#"parsed(csv.parse("\""))"#,
        ]),
        "csv: unterminated quote starting on line 1\ncsv: unterminated quote starting on line 3\ncsv: unterminated quote starting on line 1\n",
    );
}

#[test]
fn csv_takes_other_separators() {
    let bad = "csv: the separator must be one ASCII character other than a quote or a line break";
    expect(
        &lines(&[
            r#"parsed(csv.parse_sep("a;b;\"c;d\"\n1;2,5;3", ";"))"#,
            r#"parsed(csv.parse_sep("a\tb\n1\t2", "\t"))"#,
            r#"records(csv.records_sep("k;v\nx;1,5", ";"))"#,
            r#"parsed(csv.parse_sep("a,b", ";;"))"#,
            r#"parsed(csv.parse_sep("a,b", ""))"#,
            r#"parsed(csv.parse_sep("a,b", "\""))"#,
            r#"parsed(csv.parse_sep("a,b", "\n"))"#,
            r#"records(csv.records_sep("a,b", "é"))"#,
        ]),
        &format!(
            "[a|b|c;d][1|2,5|3]\n[a|b][1|2]\n{{k=x|v=1,5}}\n{bad}\n{bad}\n{bad}\n{bad}\n{bad}\n"
        ),
    );
}

#[test]
fn csv_records_are_keyed_by_the_header() {
    expect(
        r#"    let recs = csv.records("name,amount\nAda,12.50\n\"Lovelace, A\",3\n")?;
    for r in recs {
        let name = match map.get(r, "name") {
            Some(n) => n,
            None => "?",
        };
        let amount = match map.get(r, "amount") {
            Some(a) => dec.to_str(dec.parse(a)?),
            None => "?",
        };
        stdout.println(name ++ " = " ++ amount);
    }
    stdout.println(records(csv.records("only,header")));
    stdout.println(records(csv.records("")));
    stdout.println(records(csv.records("a,b\n1,2\n\n3\n")));
    stdout.println(records(csv.records("a,b\n1,2,3\n")));
    stdout.println(records(csv.records("a,b,a\n1,2,3")));
"#,
        "Ada = 12.50\nLovelace, A = 3\n\n\ncsv: line 4 has 1 field, but the header has 2\ncsv: line 2 has 3 fields, but the header has 2\ncsv: the header has `a` twice\n",
    );
}

#[test]
fn csv_writes_what_it_reads() {
    expect(
        r#"    stdout.print(csv.to_str([["name", "note"], ["Ada", "says \"hi\", twice"], ["", "two\nlines"], [""], ["x"], ["cr\r"]]));
    let t = [["a", "b,c"], ["\"q\"", ""], [""], [" sp ", "cr\rlf", "é"]];
    let back = csv.parse(csv.to_str(t))?;
    stdout.println(if rows(back) == rows(t) { "same" } else { rows(back) });
"#,
        "name,note\nAda,\"says \"\"hi\"\", twice\"\n,\"two\nlines\"\n\"\"\nx\n\"cr\r\"\nsame\n",
    );
}

#[test]
fn random_csv_text_reads_the_same_both_ways() {
    let mut r = Seq(0xD1B5_4A32_D192_ED03);
    let alphabet = [
        "a", "b", ",", ",", "\"", "\"", "\n", "\r\n", "\r", " ", ";", "é",
    ];
    for _ in 0..10 {
        let mut body = String::new();
        for _ in 0..40 {
            let len = r.below(24);
            let text: String = (0..len)
                .map(|_| alphabet[r.below(alphabet.len() as u64) as usize])
                .collect();
            let lit = kv_lit(&text);
            body.push_str(&format!("    stdout.println(parsed(csv.parse({lit})));\n"));
            body.push_str(&format!(
                "    stdout.println(records(csv.records_sep({lit}, \";\")));\n"
            ));
        }
        let source = program(&body);
        let (interp, compiled) = run_both(&source);
        assert!(
            !interp.contains("trap") && !interp.contains("other error"),
            "{interp}"
        );
        assert_eq!(interp, compiled, "for:\n{source}");
    }
}

#[test]
fn random_tables_survive_a_round_trip() {
    let mut r = Seq(0x2545_F491_4F6C_DD1D);
    let alphabet = ["a", ",", "\"", "\n", "\r", " ", "é", "x"];
    for _ in 0..8 {
        let mut body = String::new();
        for _ in 0..25 {
            let table: Vec<String> = (0..1 + r.below(4))
                .map(|_| {
                    let fields: Vec<String> = (0..1 + r.below(4))
                        .map(|_| {
                            let len = r.below(5);
                            kv_lit(
                                &(0..len)
                                    .map(|_| alphabet[r.below(alphabet.len() as u64) as usize])
                                    .collect::<String>(),
                            )
                        })
                        .collect();
                    format!("[{}]", fields.join(", "))
                })
                .collect();
            body.push_str(&format!(
                "    let t = [{}];\n    let text = csv.to_str(t);\n    stdout.println(esc(text));\n    stdout.println(if parsed(csv.parse(text)) == rows(t) {{ \"same\" }} else {{ \"differs\" }});\n",
                table.join(", ")
            ));
        }
        let source = program(&body);
        let (interp, compiled) = run_both(&source);
        assert!(
            !interp.contains("differs") && !interp.contains("trap"),
            "{interp}"
        );
        assert_eq!(interp, compiled, "for:\n{source}");
    }
}
