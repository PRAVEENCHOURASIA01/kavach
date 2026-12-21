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

fn jv(r: Result<Json, Error>) -> Str {
    match r {
        Ok(j) => json.to_str(j),
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

fn iv(r: Result<Int, Error>) -> Str {
    match r {
        Ok(n) => int.to_str(n),
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

fn dv(r: Result<Dec, Error>) -> Str {
    match r {
        Ok(d) => dec.to_str(d),
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

fn sv(r: Result<Str, Error>) -> Str {
    match r {
        Ok(x) => x,
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

fn dt(r: Result<Date, Error>) -> Str {
    match r {
        Ok(d) => date.to_str(d),
        Err(BadInput(m)) => m,
        Err(_) => "other error",
    }
}

fn date_info(d: Date) -> Str {
    str.join([date.to_str(d), int.to_str(date.year(d)), int.to_str(date.month(d)), int.to_str(date.day(d)), int.to_str(date.weekday(d)), int.to_str(date.to_ms(d))], " ")
}

fn walk(j: Json) -> Str {
    let k = json.kind(j);
    var out: List<Str> = [k];
    match json.as_list(j) {
        Ok(xs) => {
            for x in xs {
                out = list.push(out, walk(x));
            }
        }
        Err(_) => {}
    }
    match json.as_map(j) {
        Ok(m) => {
            for name in map.keys(m) {
                let v = match map.get(m, name) {
                    Some(x) => walk(x),
                    None => "?",
                };
                out = list.push(out, esc(name) ++ ":" ++ v);
            }
        }
        Err(_) => {}
    }
    if k == "number" {
        out = list.push(out, iv(json.as_int(j)) ++ "/" ++ dv(json.as_dec(j)));
    }
    if k == "string" {
        out = list.push(out, esc(sv(json.as_str(j))));
    }
    "(" ++ str.join(out, " ") ++ ")"
}

fn check(t: Str) -> Str {
    match json.parse(t) {
        Ok(j) => {
            let again = match json.parse(json.pretty(j)) {
                Ok(k) => {
                    if json.to_str(k) == json.to_str(j) { "stable" } else { "changed" }
                }
                Err(_) => "unreadable",
            };
            esc(json.to_str(j)) ++ "\n" ++ esc(json.pretty(j)) ++ "\n" ++ walk(j) ++ "\n" ++ again
        }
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

#[test]
fn json_reads_and_writes_documents() {
    expect(
        r#"    let doc = json.parse(" {\"name\": \"Ada\", \"tags\": [\"x\", \"y\"], \"n\": 12.50, \"ok\": true, \"none\": null, \"big\": 1E+400, \"a\": 1, \"a\": 2} ")?;
    stdout.println(json.to_str(doc));
    stdout.println(json.pretty(doc));
    stdout.println(json.as_str(json.get(doc, "name")?)?);
    stdout.println(dec.to_str(json.as_dec(json.get(doc, "n")?)?));
    stdout.println(json.as_str(json.at(json.get(doc, "tags")?, 1)?)?);
    stdout.println(json.kind(json.get(doc, "none")?));
    stdout.println(if json.has(doc, "ok") and (not json.has(doc, "missing")) { "has" } else { "no" });
    stdout.println(if json.as_bool(json.get(doc, "ok")?)? { "true" } else { "false" });
    stdout.println(int.to_str(list.len(json.as_list(json.get(doc, "tags")?)?)));
    stdout.println(str.join(map.keys(json.as_map(doc)?), ","));
"#,
        r#"{"a":2,"big":1E+400,"n":12.50,"name":"Ada","none":null,"ok":true,"tags":["x","y"]}
{
  "a": 2,
  "big": 1E+400,
  "n": 12.50,
  "name": "Ada",
  "none": null,
  "ok": true,
  "tags": [
    "x",
    "y"
  ]
}
Ada
12.50
y
null
has
true
2
a,big,n,name,none,ok,tags
"#,
    );
}

#[test]
fn json_text_round_trips_escapes_and_numbers() {
    expect(
        &lines(&[
            r#"jv(json.parse("  [ ]  "))"#,
            r#"jv(json.parse("{\"a\":{},\"b\":[[]]}"))"#,
            r#"jv(json.parse("\"\\u00e9\\ud83d\\ude00\\/\\b\\f\\n\\r\\t\\\"\\\\\""))"#,
            r#"jv(json.parse("[-0,0,1.5e-3,2E10,-12.0]"))"#,
            r#"jv(json.parse("\u{feff}[1]"))"#,
            r#"jv(json.parse("\"é日本\""))"#,
            r#"json.to_str(json.string("\u{1}\u{1f}é"))"#,
            r#"int.to_str(str.len(json.to_str(json.string("\u{7f}"))))"#,
        ]),
        r#"[]
{"a":{},"b":[[]]}
"é😀/\b\f\n\r\t\"\\"
[-0,0,1.5e-3,2E10,-12.0]
[1]
"é日本"
"\u0001\u001fé"
3
"#,
    );
}

#[test]
fn json_errors_name_the_line_and_column() {
    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    let cases = [
        (r#""""#.to_string(), "expected a value at line 1, column 1"),
        (
            r#""  \n ""#.to_string(),
            "expected a value at line 2, column 2",
        ),
        (
            r#""[1,]""#.to_string(),
            "expected a value at line 1, column 4",
        ),
        (
            r#""{\"a\":1,}""#.to_string(),
            "expected a string key at line 1, column 8",
        ),
        (
            r#""{\"a\" 1}""#.to_string(),
            "expected `:` at line 1, column 6",
        ),
        (
            r#""[1 2]""#.to_string(),
            "expected `,` or `]` at line 1, column 4",
        ),
        (
            r#""{\"a\":1 \"b\":2}""#.to_string(),
            "expected `,` or `}` at line 1, column 8",
        ),
        (r#""01""#.to_string(), "invalid number at line 1, column 1"),
        (
            r#""[1.]""#.to_string(),
            "invalid number at line 1, column 2",
        ),
        (r#""-""#.to_string(), "invalid number at line 1, column 1"),
        (
            r#""[1e+]""#.to_string(),
            "invalid number at line 1, column 2",
        ),
        (
            r#""[+1]""#.to_string(),
            "expected a value at line 1, column 2",
        ),
        (
            r#""\"abc""#.to_string(),
            "unterminated string at line 1, column 1",
        ),
        (
            r#""\"a\\qb\"""#.to_string(),
            "invalid escape at line 1, column 3",
        ),
        (
            r#""\"\\ud800\"""#.to_string(),
            "invalid escape at line 1, column 2",
        ),
        (
            r#""\"\\ud800\\u0041\"""#.to_string(),
            "invalid escape at line 1, column 2",
        ),
        (
            r#""\"\\udc00x\"""#.to_string(),
            "invalid escape at line 1, column 2",
        ),
        (
            r#""\"\\u12g4\"""#.to_string(),
            "invalid escape at line 1, column 2",
        ),
        (
            r#""\"\\u+123\"""#.to_string(),
            "invalid escape at line 1, column 2",
        ),
        (
            r#""\"tab\there\"""#.to_string(),
            "control character in string at line 1, column 5",
        ),
        (
            r#""[true, nul]""#.to_string(),
            "expected a value at line 1, column 8",
        ),
        (
            r#""{} x""#.to_string(),
            "unexpected text after the value at line 1, column 4",
        ),
        (
            r#""[\"é\", ?]""#.to_string(),
            "expected a value at line 1, column 7",
        ),
        (
            r#""[\r\n  1,\r\n  x\n]""#.to_string(),
            "expected a value at line 3, column 3",
        ),
        (
            format!("\"{}\"", deep(129)),
            "nesting deeper than 128 levels at line 1, column 129",
        ),
    ];
    let body: String = cases
        .iter()
        .map(|(t, _)| format!("    stdout.println(jv(json.parse({t})));\n"))
        .collect();
    let want: String = cases.iter().map(|(_, m)| format!("json: {m}\n")).collect();
    expect(&body, &want);
    expect(
        &format!(
            "    stdout.println(int.to_str(str.len(json.to_str(json.parse(\"{}\")?))));\n",
            deep(128)
        ),
        "256\n",
    );
}

#[test]
fn json_accessors_say_what_they_found() {
    expect(
        &lines(&[
            r#"jv(json.get(json.parse("[1]")?, "a"))"#,
            r#"jv(json.get(json.parse("{}")?, "a"))"#,
            r#"jv(json.at(json.parse("[1,2]")?, 2))"#,
            r#"jv(json.at(json.parse("[1,2]")?, -1))"#,
            r#"jv(json.at(json.parse("{}")?, 0))"#,
            r#"sv(json.as_str(json.parse("5")?))"#,
            r#"sv(json.as_str(json.parse("null")?))"#,
            r#"sv(json.as_str(json.parse("true")?))"#,
            r#"iv(json.as_int(json.parse("\"5\"")?))"#,
            r#"iv(json.as_int(json.parse("12")?))"#,
            r#"iv(json.as_int(json.parse("-3.000")?))"#,
            r#"iv(json.as_int(json.parse("2.5e1")?))"#,
            r#"iv(json.as_int(json.parse("1.5")?))"#,
            r#"iv(json.as_int(json.parse("9223372036854775808")?))"#,
            r#"iv(json.as_int(json.parse("-9223372036854775808")?))"#,
            r#"iv(json.as_int(json.parse("1e400")?))"#,
            r#"dv(json.as_dec(json.parse("0.1")?))"#,
            r#"dv(json.as_dec(json.parse("-2.50E2")?))"#,
            r#"dv(json.as_dec(json.parse("1e-19")?))"#,
            r#"dv(json.as_dec(json.parse("[]")?))"#,
            r#"str.join([json.kind(json.null()), json.kind(json.bool(true)), json.kind(json.int(1)), json.kind(json.string("")), json.kind(json.array([])), json.kind(json.object(map.empty()))], ",")"#,
        ]),
        "json: expected an object, found an array
json: field `a` is missing
json: index 2 is out of range for an array of length 2
json: index -1 is out of range for an array of length 2
json: expected an array, found an object
json: expected a string, found a number
json: expected a string, found null
json: expected a string, found a boolean
json: expected a number, found a string
12
-3
25
json: number `1.5` is not a whole number
json: number `9223372036854775808` does not fit an Int
-9223372036854775808
json: number `1e400` does not fit an Int
0.1
-250
json: number `1e-19` does not fit a Dec
json: expected a number, found an array
null,boolean,number,string,array,object
",
    );
}

#[test]
fn json_values_are_built_and_printed() {
    expect(
        r#"    var o: Map<Str, Json> = map.empty();
    o = map.set(o, "name", json.string("Ada \"A\" L\n"));
    o = map.set(o, "n", json.int(-42));
    o = map.set(o, "price", json.dec(12.50));
    o = map.set(o, "zero", json.dec(-0.00));
    o = map.set(o, "ok", json.bool(false));
    o = map.set(o, "nothing", json.null());
    o = map.set(o, "list", json.array([json.int(1), json.array([]), json.object(map.empty())]));
    let doc = json.object(o);
    stdout.println(json.to_str(doc));
    stdout.println(json.pretty(json.array([])));
    stdout.println(json.pretty(json.object(map.empty())));
    stdout.println(json.pretty(json.array([json.array([json.null()]), json.int(2)])));
    let back = json.parse(json.pretty(doc))?;
    stdout.println(if json.to_str(back) == json.to_str(doc) { "same" } else { "differs" });
"#,
        r#"{"list":[1,[],{}],"n":-42,"name":"Ada \"A\" L\n","nothing":null,"ok":false,"price":12.50,"zero":0.00}
[]
{}
[
  [
    null
  ],
  2
]
same
"#,
    );
}

#[test]
fn json_nesting_is_limited_when_building() {
    let deep = format!("{}{}", "[".repeat(128), "]".repeat(128));
    expect(
        "    var j = json.null();\n    for i in list.range(0, 128) {\n        j = json.array([j]);\n    }\n    stdout.println(int.to_str(str.len(json.to_str(j))));\n    j = json.array([j]);\n    stdout.println(\"unreachable\");\n",
        "260\ntrap: json nesting deeper than 128 levels",
    );
    expect(
        &format!(
            "    var m: Map<Str, Json> = map.empty();\n    m = map.set(m, \"k\", json.parse(\"{deep}\")?);\n    let j = json.object(m);\n    stdout.println(\"unreachable\");\n"
        ),
        "trap: json nesting deeper than 128 levels",
    );
}

fn random_json(r: &mut Seq, depth: u32, out: &mut String) {
    let space = [" ", "", "", "\n", "\t", "\r\n"];
    out.push_str(space[r.below(space.len() as u64) as usize]);
    let pick = if depth >= 4 { r.below(4) } else { r.below(7) };
    match pick {
        0 => out.push_str(["null", "true", "false"][r.below(3) as usize]),
        1 => out.push_str(
            [
                "0",
                "-0",
                "1",
                "-1",
                "12.50",
                "1e3",
                "1E+3",
                "2.5e-3",
                "1e-19",
                "1e400",
                "0.1",
                "3.000",
                "1.5",
                "123456789012345678901234567890123456789",
                "9223372036854775807",
                "9223372036854775808",
                "-9223372036854775808",
                "0.000000000000000001",
            ][r.below(18) as usize],
        ),
        2 | 3 => {
            out.push('"');
            for _ in 0..r.below(5) {
                out.push_str(
                    [
                        "a",
                        "Z",
                        " ",
                        "é",
                        "日",
                        "\\n",
                        "\\\"",
                        "\\\\",
                        "\\/",
                        "\\u00e9",
                        "\\ud83d\\ude00",
                        "\\u0001",
                        ",",
                        "{",
                    ][r.below(14) as usize],
                );
            }
            out.push('"');
        }
        4 | 5 => {
            out.push('[');
            for k in 0..r.below(4) {
                if k > 0 {
                    out.push(',');
                }
                random_json(r, depth + 1, out);
            }
            out.push(']');
        }
        _ => {
            out.push('{');
            for k in 0..r.below(4) {
                if k > 0 {
                    out.push(',');
                }
                out.push_str(
                    ["\"a\"", "\"b\"", "\"é\"", "\"\"", "\"a\\u0062\""][r.below(5) as usize],
                );
                out.push_str(space[r.below(space.len() as u64) as usize]);
                out.push(':');
                random_json(r, depth + 1, out);
            }
            out.push('}');
        }
    }
    out.push_str(space[r.below(space.len() as u64) as usize]);
}

#[test]
fn random_json_reads_the_same_both_ways() {
    let mut r = Seq(0x853C_49E6_748F_EA9B);
    let noise = [
        "[", "]", "{", "}", ":", ",", "\"", "\\", "-", ".", "e", "0", "9", "t", "n", " ", "\t",
        "\n", "é", "x", "+",
    ];
    let (mut good, mut bad) = (0, 0);
    for _ in 0..12 {
        let mut body = String::new();
        for _ in 0..30 {
            let mut text = String::new();
            random_json(&mut r, 0, &mut text);
            let mut chars: Vec<char> = text.chars().collect();
            for _ in 0..r.below(3) {
                let at = r.below(chars.len() as u64 + 1) as usize;
                match r.below(3) {
                    0 if at < chars.len() => {
                        chars.remove(at);
                    }
                    _ => {
                        for c in noise[r.below(noise.len() as u64) as usize].chars().rev() {
                            chars.insert(at, c);
                        }
                    }
                }
            }
            let text: String = chars.into_iter().collect();
            body.push_str(&format!("    stdout.println(check({}));\n", kv_lit(&text)));
        }
        let source = program(&body);
        let (interp, compiled) = run_both(&source);
        assert!(
            !interp.contains("trap") && !interp.contains("other error"),
            "{interp}"
        );
        assert!(
            !interp.contains("changed") && !interp.contains("unreadable"),
            "{interp}"
        );
        assert_eq!(interp, compiled, "for:\n{source}");
        good += interp.matches("stable").count();
        bad += interp.lines().filter(|l| l.starts_with("json: ")).count();
    }
    assert!(
        good > 100 && bad > 50,
        "{good} documents read, {bad} rejected"
    );
}

#[test]
fn dates_parse_print_and_take_apart() {
    let bad = |t: &str| format!("invalid date: {t} (expected YYYY-MM-DD)\n");
    let want = format!(
        "2024-02-29\n{}{}{}0001-01-01\n9999-12-31\n{}{}{}{}invalid date: year 2024, month 2, day 30\ninvalid date: year 1900, month 2, day 29\n2000-02-29\ninvalid date: year -5, month 1, day 1\n",
        bad("2023-02-29"),
        bad("2024-13-01"),
        bad("0000-01-01"),
        bad("2024-1-01"),
        bad(" 2024-01-01"),
        bad("2024-01-01T00:00:00Z"),
        bad("15/03/2024"),
    );
    expect(
        &lines(&[
            r#"dt(date.parse("2024-02-29"))"#,
            r#"dt(date.parse("2023-02-29"))"#,
            r#"dt(date.parse("2024-13-01"))"#,
            r#"dt(date.parse("0000-01-01"))"#,
            r#"dt(date.parse("0001-01-01"))"#,
            r#"dt(date.parse("9999-12-31"))"#,
            r#"dt(date.parse("2024-1-01"))"#,
            r#"dt(date.parse(" 2024-01-01"))"#,
            r#"dt(date.parse("2024-01-01T00:00:00Z"))"#,
            r#"dt(date.parse("15/03/2024"))"#,
            r#"dt(date.new(2024, 2, 30))"#,
            r#"dt(date.new(1900, 2, 29))"#,
            r#"dt(date.new(2000, 2, 29))"#,
            r#"dt(date.new(-5, 1, 1))"#,
        ]),
        &want,
    );
    expect(
        r#"    let epoch = date.parse("1970-01-01")?;
    for t in ["1970-01-01", "2000-02-29", "2024-03-15", "0001-01-01", "9999-12-31", "1900-03-01", "2100-02-28"] {
        let d = date.parse(t)?;
        stdout.println(str.join([int.to_str(date.year(d)), int.to_str(date.month(d)), int.to_str(date.day(d)), int.to_str(date.weekday(d)), int.to_str(date.days_between(epoch, d))], " "));
    }
"#,
        "1970 1 1 4 0\n2000 2 29 2 11016\n2024 3 15 5 19797\n1 1 1 1 -719162\n9999 12 31 5 2932896\n1900 3 1 4 -25508\n2100 2 28 7 47540\n",
    );
}

#[test]
fn dates_move_by_days_and_months() {
    expect(
        &lines(&[
            r#"date.to_str(date.add_days(date.parse("2024-02-28")?, 1))"#,
            r#"date.to_str(date.add_days(date.parse("2024-02-28")?, 2))"#,
            r#"date.to_str(date.add_days(date.parse("1970-01-01")?, -1))"#,
            r#"date.to_str(date.add_months(date.parse("2024-01-31")?, 1))"#,
            r#"date.to_str(date.add_months(date.parse("2023-01-31")?, 1))"#,
            r#"date.to_str(date.add_months(date.parse("2024-03-31")?, -1))"#,
            r#"date.to_str(date.add_months(date.parse("2024-02-29")?, 12))"#,
            r#"date.to_str(date.add_months(date.parse("2024-05-15")?, -17))"#,
            r#"int.to_str(date.days_between(date.parse("2024-01-01")?, date.parse("2024-12-31")?))"#,
            r#"int.to_str(date.days_between(date.parse("2025-01-01")?, date.parse("2024-01-01")?))"#,
            r#"date.to_str(date.from_ms(-1))"#,
            r#"date.to_str(date.from_ms(86399999))"#,
            r#"date.to_str(date.from_ms(86400000))"#,
            r#"int.to_str(date.to_ms(date.parse("2024-03-15")?))"#,
        ]),
        "2024-02-29\n2024-03-01\n1969-12-31\n2024-02-29\n2023-02-28\n2024-02-29\n2025-02-28\n2022-12-15\n365\n-366\n1969-12-31\n1970-01-01\n1970-01-02\n1710460800000\n",
    );
}

#[test]
fn dates_compare_sort_and_key_maps() {
    expect(
        r#"    let a = date.parse("2024-03-15")?;
    let b = date.parse("2023-12-31")?;
    stdout.println(if b < a { "earlier" } else { "later" });
    stdout.println(if a == date.add_days(b, 75) { "same" } else { "differs" });
    stdout.println(if a != b { "differ" } else { "same" });
    var xs: List<Str> = [];
    for d in list.sort([a, b, date.parse("2024-01-01")?]) {
        xs = list.push(xs, date.to_str(d));
    }
    stdout.println(str.join(xs, " "));
    var counts: Map<Date, Int> = map.empty();
    counts = map.set(counts, a, 2);
    counts = map.set(counts, b, 1);
    counts = map.set(counts, date.add_days(b, 75), 5);
    for k in map.keys(counts) {
        let n = match map.get(counts, k) {
            Some(x) => x,
            None => 0,
        };
        stdout.println(date.to_str(k) ++ " " ++ int.to_str(n));
    }
"#,
        "earlier\nsame\ndiffer\n2023-12-31 2024-01-01 2024-03-15\n2023-12-31 1\n2024-03-15 5\n",
    );
}

#[test]
fn datetimes_read_and_write_utc_milliseconds() {
    let bad = |t: &str| {
        format!(
            "invalid date and time: {t} (expected YYYY-MM-DDTHH:MM:SS with Z or an offset such as +05:30)\n"
        )
    };
    let rejected = [
        "2024-03-15T10:30:00",
        "2024-03-15T24:00:00Z",
        "2024-03-15T10:60:00Z",
        "2024-03-15T10:30:60Z",
        "2024-03-15T10:30:00.1234567890Z",
        "2024-03-15T10:30:00.Z",
        "2024-03-15T10:30:00+5:30",
        "2024-03-15T10:30:00+24:00",
        "2024-03-15T10:30:00+05:60",
        "2024-03-15T10:30:00+0530",
        "2024-03-15T10:30:00Zx",
        "2024-02-30T10:30:00Z",
        "2024-03-15T10:30Z",
        "2024-03-15_10:30:00Z",
    ];
    let mut exprs: Vec<String> = [
        "2024-03-15T10:30:00Z",
        "2024-03-15T10:30:00.1239+05:30",
        "2024-03-15 10:30:00-08:00",
        "1969-12-31t23:59:59.999z",
        "0001-01-01T00:00:00Z",
        "9999-12-31T23:59:59.999999999Z",
        "2024-03-15T10:30:00.5-00:00",
    ]
    .iter()
    .chain(rejected.iter())
    .map(|t| format!("iv(date.parse_datetime(\"{t}\"))"))
    .collect();
    for ms in [
        "0",
        "-1",
        "1710498600123",
        "253402300799999",
        "-62135596800000",
    ] {
        exprs.push(format!("date.format_datetime({ms})"));
    }
    let refs: Vec<&str> = exprs.iter().map(String::as_str).collect();
    let mut want = String::from(
        "1710498600000\n1710478800123\n1710527400000\n-1\n-62135596800000\n253402300799999\n1710498600500\n",
    );
    for t in rejected {
        want.push_str(&bad(t));
    }
    want.push_str("1970-01-01T00:00:00.000Z\n1969-12-31T23:59:59.999Z\n2024-03-15T10:30:00.123Z\n9999-12-31T23:59:59.999Z\n0001-01-01T00:00:00.000Z\n");
    expect(&lines(&refs), &want);
}

#[test]
fn dates_outside_years_1_to_9999_trap() {
    let trapped = "trap: date out of range: years run from 1 to 9999";
    for e in [
        r#"date.to_str(date.add_days(date.parse("9999-12-31")?, 1))"#,
        r#"date.to_str(date.add_days(date.parse("0001-01-01")?, -1))"#,
        r#"date.to_str(date.add_days(date.parse("2024-01-01")?, 9223372036854775807))"#,
        r#"date.to_str(date.add_months(date.parse("0001-01-31")?, -1))"#,
        r#"date.to_str(date.add_months(date.parse("9999-12-15")?, 1))"#,
        r#"date.to_str(date.add_months(date.parse("2024-01-01")?, 9223372036854775807))"#,
        r#"date.to_str(date.add_months(date.parse("2024-01-01")?, -9223372036854775807))"#,
        r#"date.to_str(date.from_ms(9223372036854775807))"#,
        r#"date.to_str(date.from_ms(-62135596800001))"#,
        r#"date.format_datetime(253402300800000)"#,
    ] {
        expect(&lines(&[e]), trapped);
    }
}

#[test]
fn random_dates_agree() {
    let mut r = Seq(0x6A09_E667_F3BC_C908);
    for _ in 0..10 {
        let mut body = String::new();
        for _ in 0..30 {
            let y = match r.below(4) {
                0 => r.below(10_004) as i64 - 2,
                _ => 1500 + r.below(1000) as i64,
            };
            let (m, d) = (r.below(16) as i64 - 1, r.below(35) as i64 - 1);
            let days = r.below(400_000) as i64 - 200_000;
            let months = r.below(6000) as i64 - 3000;
            let ms = r.below(6 * 86_400_000) as i64 - 3 * 86_400_000;
            let safe = (1500..2500).contains(&y);
            let moves = if safe {
                format!(
                    "            stdout.println(date.to_str(date.add_days(d, {days})));
            stdout.println(date.to_str(date.add_months(d, {months})));
            stdout.println(int.to_str(date.days_between(date.add_days(d, {days}), d)));
            stdout.println(date.format_datetime(date.to_ms(d) + {ms}));
            stdout.println(iv(date.parse_datetime(date.format_datetime(date.to_ms(d) + {ms}))));
            stdout.println(date.to_str(date.from_ms(date.to_ms(d) + {ms})));
"
                )
            } else {
                String::new()
            };
            body.push_str(&format!(
                "    match date.new({y}, {m}, {d}) {{
        Ok(d) => {{
            stdout.println(date_info(d));
            stdout.println(dt(date.parse(date.to_str(d))));
{moves}        }}
        Err(BadInput(e)) => stdout.println(e),
        Err(_) => stdout.println(\"other error\"),
    }}
"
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
fn random_datetime_text_reads_the_same_both_ways() {
    let mut r = Seq(0xBB67_AE85_84CA_A73B);
    let pick = |r: &mut Seq, xs: &[&'static str]| xs[r.below(xs.len() as u64) as usize];
    let (mut good, mut bad) = (0, 0);
    for _ in 0..8 {
        let mut body = String::new();
        for _ in 0..40 {
            let mut text = format!(
                "{:04}-{:02}-{:02}{}{:02}:{:02}:{:02}{}{}",
                r.below(10_001),
                r.below(14),
                r.below(33),
                pick(&mut r, &["T", "T", "t", " ", "_"]),
                r.below(25),
                r.below(61),
                r.below(61),
                pick(
                    &mut r,
                    &[
                        "",
                        "",
                        ".5",
                        ".123",
                        ".123456789",
                        ".1234567890",
                        ".",
                        ".0001"
                    ]
                ),
                pick(
                    &mut r,
                    &[
                        "Z", "Z", "z", "+05:30", "-08:00", "+24:00", "+5:30", "", "+00:60",
                        "-00:00", "+01:00x"
                    ]
                ),
            );
            if r.below(4) == 0 {
                let mut chars: Vec<char> = text.chars().collect();
                let at = r.below(chars.len() as u64) as usize;
                match r.below(3) {
                    0 => {
                        chars.remove(at);
                    }
                    1 => chars.insert(
                        at,
                        pick(&mut r, &["0", "9", ":", "-", "é", " "])
                            .chars()
                            .next()
                            .unwrap(),
                    ),
                    _ => {
                        chars[at] = pick(&mut r, &["1", "Z", "+", ".", "T"])
                            .chars()
                            .next()
                            .unwrap()
                    }
                }
                text = chars.into_iter().collect();
            }
            body.push_str(&format!(
                "    stdout.println(iv(date.parse_datetime({})));\n",
                kv_lit(&text)
            ));
        }
        let source = program(&body);
        let (interp, compiled) = run_both(&source);
        assert_eq!(interp, compiled, "for:\n{source}");
        bad += interp.matches("invalid date and time").count();
        good += interp.lines().filter(|l| l.parse::<i64>().is_ok()).count();
    }
    assert!(good > 30 && bad > 30, "{good} read, {bad} rejected");
}
