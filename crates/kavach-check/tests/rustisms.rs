const MANIFEST: &str = "[package]\nname = \"r\"\n\n[permissions]\nstdout = true\nstdin = true\n";

fn only_error(body: &str) -> (String, String, String) {
    let source =
        format!("enum S {{ A, B }}\n\nfn main() -> Unit needs stdin, stdout {{\n{body}\n}}\n");
    let reports = kavach_check::check_file("main.kv", &source, "kavach.toml", Some(MANIFEST));
    assert_eq!(
        reports.len(),
        1,
        "{body}\n{}",
        reports
            .iter()
            .map(|r| r.render())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let d = &reports[0].diagnostic;
    (
        d.code.as_str().to_string(),
        d.message.clone(),
        d.suggestion.clone().unwrap_or_default(),
    )
}

#[test]
fn rust_habits_get_one_targeted_error_each() {
    let cases = [
        (
            "let mut x = 1; x = x + 1; stdout.println(int.to_str(x));",
            "E0101",
            "no `let mut`",
            "var name = value;",
        ),
        (
            "while let Some(l) = stdin.read_line() { stdout.println(l); }",
            "E0101",
            "no `while let`",
            "while not done",
        ),
        (
            "let o: Option<Int> = None; if let Some(x) = o { stdout.println(\"a\"); }",
            "E0101",
            "no `if let`",
            "match value",
        ),
        (
            "var x = 1; x += 1; stdout.println(int.to_str(x));",
            "E0101",
            "no `+=`",
            "x = x + value;",
        ),
        (
            "var s = \"a\"; s ++= \"b\"; stdout.println(s);",
            "E0101",
            "no `++=`",
            "s = s ++ value;",
        ),
        (
            "println!(\"hi {}\", 1);",
            "E0101",
            "no macros: `println!`",
            "stdout.println(text)",
        ),
        (
            "let v = vec![1, 2]; stdout.println(\"a\");",
            "E0101",
            "no macros: `vec!`",
            "[1, 2, 3]",
        ),
        (
            "let s = S::A; stdout.println(\"a\");",
            "E0101",
            "no `::` paths",
            "variants bare",
        ),
        (
            "let xs: List<Int> = [1, 2]; let y = xs[0]; stdout.println(\"a\");",
            "E0101",
            "no indexing",
            "list.get(xs, i)",
        ),
        (
            "for i in 0..3 { stdout.println(int.to_str(i)); }",
            "E0101",
            "no `..` ranges",
            "list.range(from, to)",
        ),
        (
            "let t = \"a\"; if t.is_empty() { stdout.println(\"e\"); }",
            "E0201",
            "no method `is_empty`",
            "str.len(t) == 0",
        ),
        (
            "let t = \"a\"; let u = t.to_string(); stdout.println(u);",
            "E0201",
            "no method `to_string`",
            "already a Str",
        ),
        (
            "let t = \"a\"; let u = t.foo(); stdout.println(\"e\");",
            "E0201",
            "no method `foo`",
            "the str functions are: len,",
        ),
        (
            "let t = \"a\"; let n = t.len(); stdout.println(int.to_str(n));",
            "E0201",
            "no method `len`",
            "`str.len(t)`",
        ),
    ];
    for (body, code, message, hint) in cases {
        let (c, m, h) = only_error(body);
        assert_eq!(c, code, "{body}");
        assert!(m.contains(message), "{body}: {m}");
        assert!(h.contains(hint), "{body}: {h}");
    }
}

#[test]
fn unit_type_written_as_parens() {
    let source = "fn main() -> () needs stdout {\n    stdout.println(\"a\");\n}\n";
    let reports = kavach_check::check_file("main.kv", source, "kavach.toml", Some(MANIFEST));
    assert_eq!(reports.len(), 1);
    assert!(reports[0].diagnostic.message.contains("written `Unit`"));
}

#[test]
fn not_equal_and_not_still_work() {
    let source = "fn main() -> Unit needs stdout {\n    let x = 3;\n    if (x != 2) and not (x == 4) {\n        stdout.println(\"ok\");\n    }\n}\n";
    assert!(kavach_check::check_file("main.kv", source, "kavach.toml", Some(MANIFEST)).is_empty());
}
