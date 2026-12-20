use kavach_syntax::Code;
use kavach_syntax::format::{FormatError, format_source};
use kavach_syntax::parse;

fn codes(src: &str) -> Vec<Code> {
    parse(src).diagnostics.iter().map(|d| d.code).collect()
}

fn fmt(src: &str) -> String {
    match format_source(src) {
        Ok(s) => s,
        Err(FormatError::Syntax(d)) => panic!("syntax errors: {d:?}"),
    }
}

fn wrap(body: &str) -> String {
    format!("fn main() -> Unit {{\n{body}\n}}\n")
}

#[test]
fn same_associative_operator_chains() {
    assert!(codes(&wrap("    let x = 1 + 2 + 3;")).is_empty());
    assert!(codes(&wrap("    let s = \"a\" ++ \"b\" ++ \"c\";")).is_empty());
    assert!(codes(&wrap("    let b = true and false and true;")).is_empty());
}

#[test]
fn mixed_operators_need_parentheses() {
    assert_eq!(codes(&wrap("    let x = 1 + 2 * 3;")), vec![Code::E0102]);
    assert_eq!(
        codes(&wrap("    let b = 1 < 2 and 2 < 3;")),
        vec![Code::E0102]
    );
    assert!(codes(&wrap("    let b = (1 < 2) and (2 < 3);")).is_empty());
    assert!(codes(&wrap("    let x = 1 + (2 * 3);")).is_empty());
}

#[test]
fn non_associative_operators_do_not_chain() {
    assert_eq!(codes(&wrap("    let x = 10 - 2 - 3;")), vec![Code::E0102]);
    assert_eq!(codes(&wrap("    let x = 10 / 2 / 3;")), vec![Code::E0102]);
    assert_eq!(
        codes(&wrap("    let b = 1 == 1 == true;")),
        vec![Code::E0102]
    );
}

#[test]
fn identifier_case_is_enforced() {
    assert_eq!(codes(&wrap("    let myValue = 1;")), vec![Code::E0103]);
    assert_eq!(
        codes("struct my_point {\n    x: Int,\n}\n"),
        vec![Code::E0103]
    );
    assert_eq!(
        codes("enum Shape {\n    Big_Circle,\n}\n"),
        vec![Code::E0103]
    );
    assert_eq!(codes("fn Main() -> Unit {}\n"), vec![Code::E0103]);
}

#[test]
fn literal_errors() {
    assert_eq!(codes(&wrap("    let x = 007;")), vec![Code::E0104]);
    assert_eq!(
        codes(&wrap("    let x = 99999999999999999999;")),
        vec![Code::E0104]
    );
    assert_eq!(codes(&wrap("    let x = 0x10;")), vec![Code::E0104]);
    assert_eq!(codes(&wrap("    let s = \"a\\qb\";")), vec![Code::E0104]);
    assert_eq!(
        codes(&wrap("    let s = \"\\u{110000}\";")),
        vec![Code::E0104]
    );
    assert!(codes(&wrap("    let s = \"\\u{1F600} \\t \\\\ \\\"\";")).is_empty());
    assert!(codes(&wrap("    let s = \"open;")).contains(&Code::E0104));
}

#[test]
fn helpful_syntax_errors() {
    let d = parse("fn f(x: str) -> Unit {}\n").diagnostics;
    assert_eq!(d[0].code, Code::E0101);
    assert_eq!(d[0].suggestion.as_deref(), Some("use `Str`"));

    let d = parse("fn f() {}\n").diagnostics;
    assert!(d[0].suggestion.as_deref().unwrap().contains("-> Unit"));

    let d = parse("fn f(g: fn(Int) -> Int) -> Unit {}\n").diagnostics;
    assert!(d[0].message.contains("`type` declaration"));

    let d = parse(&wrap("    return;")).diagnostics;
    assert!(d[0].suggestion.as_deref().unwrap().contains("return ();"));

    let d = parse(&wrap("    if x = 1 {\n    }")).diagnostics;
    assert_eq!(d[0].suggestion.as_deref(), Some("use `==` to compare"));

    let d = parse(&wrap("    let b = a && c;")).diagnostics;
    assert!(
        d.iter()
            .any(|d| d.suggestion.as_deref() == Some("use `and`"))
    );
}

#[test]
fn permission_arguments_must_be_literals() {
    assert_eq!(
        codes("fn f(dir: Str) -> Unit needs fs.read(dir) {}\n"),
        vec![Code::E0311]
    );
    assert!(codes("fn f() -> Unit needs fs.read(\"./data\"), stdout, clock {}\n").is_empty());
}

#[test]
fn recovery_reports_errors_in_separate_statements() {
    let src = wrap("    let a = ;\n    let b = 1;\n    let c = ;");
    let d = parse(&src).diagnostics;
    assert_eq!(d.len(), 2, "{d:?}");
}

#[test]
fn recovery_continues_with_next_item() {
    let src = "fn broken( -> Unit {}\n\nfn ok() -> Unit {}\n";
    let p = parse(src);
    assert_eq!(p.diagnostics.len(), 1);
    assert_eq!(p.program.items.len(), 1);
}

#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    let deep = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
    let d = parse(&wrap(&format!("    let x = {deep};"))).diagnostics;
    assert!(d.iter().any(|d| d.message.contains("nesting")));
    let blocks = format!("{}{}", "{".repeat(5000), "}".repeat(5000));
    assert!(!parse(&wrap(&blocks)).diagnostics.is_empty());
}

#[test]
fn nested_generic_closing_before_equals() {
    assert!(codes(&wrap("    var m: Map<Str, List<Int>>= map.empty();")).is_empty());
}

#[test]
fn match_arms_with_block_bodies_may_omit_commas() {
    let src = wrap(
        "    match x {\n        Some(v) => {\n            f(v);\n        }\n        None => {}\n    }",
    );
    assert!(codes(&src).is_empty());
    let out = fmt(&src);
    assert!(out.contains("        },\n        None => {},\n"), "{out}");
}

#[test]
fn formatter_normalises_whitespace() {
    let messy = "fn   add(a:Int,b:Int)->Int{a+b}\nfn main()->Unit needs stdout{stdout.println(int.to_str(add(1,2)));}";
    let expected = "fn add(a: Int, b: Int) -> Int {\n    a + b\n}\n\nfn main() -> Unit needs stdout {\n    stdout.println(int.to_str(add(1, 2)));\n}\n";
    assert_eq!(fmt(messy), expected);
    assert_eq!(fmt(expected), expected);
}

#[test]
fn formatter_keeps_comments_and_one_blank_line() {
    let src = "// top\nfn main() -> Unit { // after brace\n    let a = 1; // trailing\n\n\n\n    // before b\n    let b = 2;\n    // end of block\n}\n// end of file\n";
    let out = fmt(src);
    let expected = "// top\nfn main() -> Unit {\n    // after brace\n    let a = 1; // trailing\n\n    // before b\n    let b = 2;\n    // end of block\n}\n// end of file\n";
    assert_eq!(out, expected);
    assert_eq!(fmt(&out), out);
}

#[test]
fn formatter_breaks_long_needs_clause() {
    let src = "fn main() -> Result<Unit, Error> needs fs.read(\"./data/very/long/input/path\"), fs.write(\"./out/very/long/output/path\"), stdout {}\n";
    let expected = "fn main() -> Result<Unit, Error> needs\n    fs.read(\"./data/very/long/input/path\"),\n    fs.write(\"./out/very/long/output/path\"),\n    stdout,\n{}\n";
    assert_eq!(fmt(src), expected);
    assert_eq!(fmt(expected), expected);
}

#[test]
fn formatter_breaks_long_calls_and_lists() {
    let src = wrap(
        "    let items = [\"alpha alpha alpha\", \"beta beta beta beta\", \"gamma gamma gamma\", \"delta delta delta\"];\n    stdout.println(str.join(items, \", \") ++ \" and a long trailing string to push the width\");",
    );
    let out = fmt(&src);
    for line in out.lines() {
        assert!(line.chars().count() <= 100, "line too long: {line}");
    }
    assert!(
        out.contains("    let items = [\n        \"alpha alpha alpha\",\n"),
        "{out}"
    );
    assert_eq!(fmt(&out), out);
}

#[test]
fn formatter_re_escapes_strings() {
    let out = fmt(&wrap("    let s = \"tab\\there \\u{41} \\u{7}\";"));
    assert!(out.contains("\"tab\\there A \\u{7}\""), "{out}");
}

#[test]
fn comment_only_files_are_stable() {
    for src in [
        "///-",
        "\n\n///-",
        "\n\n// a\n\n\n// b\n\n",
        "// a\n",
        "// Th, e{g\0\r \n",
        "// x \t\r\n// y\r\r \n",
    ] {
        let once = fmt(src);
        assert!(!once.starts_with('\n'), "{once:?}");
        assert_eq!(fmt(&once), once, "input {src:?}");
    }
    assert_eq!(fmt("\n\n// a\n\n\n// b\n"), "// a\n\n// b\n");
}

#[test]
fn comment_only_bodies_are_stable() {
    let long = format!(
        "fn describe(r: Result<Str, Error>) -> Str{} {{  // note\n}}\n",
        "Z".repeat(70)
    );
    for src in [
        long.as_str(),
        "fn f() -> Unit {\n\n    // only\n}\n",
        "fn f(x: Int) -> Int {\n    match x {\n\n        // nothing yet\n    }\n}\n",
    ] {
        let once = fmt(src);
        assert!(
            !once.contains("{\n\n"),
            "blank line after brace in {once:?}"
        );
        assert_eq!(fmt(&once), once, "input {src:?}");
    }
}
