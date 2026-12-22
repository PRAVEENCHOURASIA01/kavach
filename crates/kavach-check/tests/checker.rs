use kavach_check::check_source;
use kavach_syntax::Code;

fn codes(src: &str) -> Vec<Code> {
    check_source(src).iter().map(|d| d.code).collect()
}

fn ok(src: &str) {
    let d = check_source(src);
    assert!(d.is_empty(), "unexpected diagnostics: {d:#?}");
}

fn with_main(items: &str) -> String {
    format!("{items}\n\nfn main() -> Unit {{}}\n")
}

#[test]
fn return_in_both_branches_diverges() {
    ok(&with_main(
        "fn pick(x: Int) -> Int {\n    if x > 0 {\n        return 1;\n    } else {\n        return 2;\n    }\n}",
    ));
}

#[test]
fn question_mark_on_option_in_option_function() {
    ok(&with_main(
        "fn second(xs: List<Int>) -> Option<Int> {\n    let x = list.get(xs, 1)?;\n    Some(x + 1)\n}",
    ));
    assert_eq!(
        codes(&with_main(
            "fn second(xs: List<Int>) -> Result<Int, Error> {\n    let x = list.get(xs, 1)?;\n    Ok(x)\n}"
        )),
        vec![Code::E0202]
    );
}

#[test]
fn function_values_must_match_alias_signature() {
    let base = "type Op = fn(Int) -> Int;\n\nfn twice(f: Op, x: Int) -> Int {\n    f(f(x))\n}\n\nfn inc(x: Int) -> Int {\n    x + 1\n}\n\nfn name(x: Int) -> Str {\n    int.to_str(x)\n}";
    ok(&format!(
        "{base}\n\nfn main() -> Unit {{\n    let _ = twice(inc, 1);\n}}\n"
    ));
    assert_eq!(
        codes(&format!(
            "{base}\n\nfn main() -> Unit {{\n    let _ = twice(name, 1);\n}}\n"
        )),
        vec![Code::E0202]
    );
}

#[test]
fn constants_are_values() {
    ok("const limit: Int = 10;\n\nfn main() -> Unit {\n    let x = limit + 1;\n}\n");
    assert_eq!(
        codes("const limit: Int = \"ten\";\n\nfn main() -> Unit {}\n"),
        vec![Code::E0202]
    );
    assert_eq!(
        codes("const limit: Int = 10;\n\nfn main() -> Unit {\n    limit = 3;\n}\n"),
        vec![Code::E0205]
    );
}

#[test]
fn scopes_end_at_block_end() {
    assert_eq!(
        codes(
            "fn main() -> Unit {\n    if true {\n        let inner = 1;\n    }\n    let x = inner;\n}\n"
        ),
        vec![Code::E0201]
    );
    ok(
        "fn main() -> Unit {\n    let x = 1;\n    let x = int.to_str(x);\n    let y = x ++ \"!\";\n}\n",
    );
}

#[test]
fn loops_and_break() {
    ok(
        "fn main() -> Unit {\n    var i = 0;\n    while true {\n        i = i + 1;\n        if i > 3 {\n            break;\n        }\n    }\n}\n",
    );
    assert_eq!(
        codes("fn main() -> Unit {\n    break;\n}\n"),
        vec![Code::E0202]
    );
    ok(
        "fn main() -> Unit {\n    var total = 0;\n    for i in list.range(0, 10) {\n        total = total + i;\n    }\n}\n",
    );
}

#[test]
fn builtin_constraints() {
    assert_eq!(
        codes("fn main() -> Unit {\n    let xs = list.sort([true, false]);\n}\n"),
        vec![Code::E0202]
    );
    assert_eq!(
        codes("fn main() -> Unit {\n    let m: Map<Bool, Int> = map.empty();\n}\n"),
        vec![Code::E0202]
    );
    ok(
        "fn main() -> Unit {\n    let m: Map<Str, List<Int>> = map.empty();\n    let m2 = map.set(m, \"a\", [1, 2]);\n    let keys = list.sort(map.keys(m2));\n}\n",
    );
}

#[test]
fn structs_fields_and_recursion() {
    let decl = "struct Node {\n    value: Int,\n    next: Option<Node>,\n}";
    ok(&with_main(&format!(
        "{decl}\n\nfn total(n: Node) -> Int {{\n    match n.next {{\n        Some(rest) => n.value + total(rest),\n        None => n.value,\n    }}\n}}"
    )));
    assert_eq!(
        codes(&with_main(&format!(
            "{decl}\n\nfn bad(n: Node) -> Int {{\n    n.valu\n}}"
        ))),
        vec![Code::E0201]
    );
}

#[test]
fn http_response_fields() {
    ok(
        "fn main() -> Result<Unit, Error> needs net.connect(\"localhost:8080\"), stdout {\n    let r = net.http_get(\"http://localhost:8080/\")?;\n    stdout.println(int.to_str(r.status) ++ r.body);\n    Ok(())\n}\n",
    );
}

#[test]
fn match_arms_must_agree() {
    assert_eq!(
        codes(&with_main(
            "fn f(x: Bool) -> Int {\n    match x {\n        true => 1,\n        false => \"no\",\n    }\n}"
        )),
        vec![Code::E0202]
    );
}

#[test]
fn unreachable_wildcard_after_complete_match_is_fine() {
    ok(&with_main(
        "fn f(x: Bool) -> Int {\n    match x {\n        true => 1,\n        false => 0,\n    }\n}",
    ));
    ok(&with_main(
        "fn f(x: Option<Option<Int>>) -> Int {\n    match x {\n        Some(Some(n)) => n,\n        Some(None) => 0,\n        None => -1,\n    }\n}",
    ));
}

#[test]
fn variant_arity_and_ownership() {
    let decl = "enum Shape {\n    Circle(Int),\n    Dot,\n}";
    assert_eq!(
        codes(&with_main(&format!(
            "{decl}\n\nfn f() -> Shape {{\n    Circle(1, 2)\n}}"
        ))),
        vec![Code::E0202]
    );
    assert_eq!(
        codes(&with_main(&format!(
            "{decl}\n\nfn f() -> Shape {{\n    Dot()\n}}"
        ))),
        vec![Code::E0202]
    );
    assert_eq!(
        codes(&with_main(&format!(
            "{decl}\n\nfn f(s: Option<Int>) -> Int {{\n    match s {{\n        Dot => 0,\n        _ => 1,\n    }}\n}}"
        ))),
        vec![Code::E0202]
    );
}

#[test]
fn equality_requires_same_type() {
    assert_eq!(
        codes("fn main() -> Unit {\n    let b = 1 == \"1\";\n}\n"),
        vec![Code::E0202]
    );
}

#[test]
fn json_output_shape() {
    let src = "fn main() -> Unit {\n    let x = [];\n}\n";
    let d = check_source(src);
    let json = d[0].to_json("main.kv", src);
    assert!(
        json.starts_with("{\"code\":\"E0208\",\"kind\":\"type.annotation_needed\""),
        "{json}"
    );
    assert!(json.contains("\"span\":{\"file\":\"main.kv\",\"line\":2,\"column\":13,\"end_line\":2,\"end_column\":15}"), "{json}");
    assert!(json.contains("\"missing_permissions\":[]"), "{json}");
}

#[test]
fn every_effectful_builtin_carries_its_permission() {
    use kavach_check::builtins::{MODULES, lookup, module_functions};
    use kavach_check::types::Subst;
    use kavach_perm::Kind;
    let mut subst = Subst::default();
    let mut effects = 0;
    for module in MODULES {
        for name in module_functions(module) {
            let sig = lookup(module, name, &mut subst)
                .unwrap_or_else(|| panic!("{module}.{name} is listed but has no signature"));
            let want = match *module {
                "fs" if ["read_text", "exists", "is_dir", "list_dir"].contains(name) => {
                    Some(Kind::FsRead)
                }
                "fs" => Some(Kind::FsWrite),
                "net" => Some(Kind::NetConnect),
                "env" => Some(Kind::EnvRead),
                "clock" => Some(Kind::Clock),
                "random" => Some(Kind::Random),
                "stdout" => Some(Kind::Stdout),
                "stdin" => Some(Kind::Stdin),
                _ => None,
            };
            assert_eq!(sig.permission, want, "{module}.{name}");
            if let Some(k) = want {
                effects += 1;
                assert_eq!(sig.checked_arg.is_some(), k.takes_arg(), "{module}.{name}");
            }
        }
    }
    assert_eq!(effects, 19);
}

fn first_diag(src: &str) -> (Code, String, String) {
    let d = check_source(src);
    let first = d
        .first()
        .unwrap_or_else(|| panic!("expected a diagnostic for:\n{src}"));
    (
        first.code,
        first.message.clone(),
        first.suggestion.clone().unwrap_or_default(),
    )
}

#[test]
fn decimals_have_operators_comparisons_and_sorting() {
    ok(&with_main(
        "fn total(xs: List<Dec>, rate: Dec) -> Dec {\n    var sum = 0.0;\n    for x in xs {\n        sum = sum + (x * rate);\n    }\n    if sum > 100.00 {\n        return -sum;\n    }\n    sum\n}\n\nfn ordered(xs: List<Dec>) -> List<Dec> {\n    list.sort(xs)\n}\n\nconst tax: Dec = 0.08;",
    ));
}

#[test]
fn decimal_mistakes_get_specific_hints() {
    let (code, msg, hint) = first_diag(&with_main("fn half(a: Dec) -> Dec {\n    a / 2.0\n}"));
    assert_eq!(code, Code::E0202);
    assert!(
        msg.contains("`/` does not work on Dec") && hint.contains("dec.div(a, b, places)"),
        "{msg} / {hint}"
    );
    let (_, msg, hint) = first_diag(&with_main("fn more(a: Dec) -> Dec {\n    a + 1\n}"));
    assert!(
        msg.contains("expected Dec, found Int") && hint.contains("dec.from_int"),
        "{msg} / {hint}"
    );
    let (_, msg, hint) = first_diag(&with_main(
        "fn sum(xs: List<Dec>) -> Int {\n    var total = 0;\n    for x in xs {\n        total = total + x;\n    }\n    total\n}",
    ));
    assert!(
        msg.contains("expected Int, found Dec") && hint.contains("start from a Dec such as `0.0`"),
        "{msg} / {hint}"
    );
    let (_, msg, hint) = first_diag(&with_main(
        "fn label(a: Dec) -> Str {\n    \"total: \" ++ a\n}",
    ));
    assert!(
        msg.contains("found Dec") && hint.contains("dec.to_str"),
        "{msg} / {hint}"
    );
    let (_, _, hint) = first_diag(&with_main(
        "fn keep(d: Dec) -> Dec {\n    d\n}\n\nfn read(s: Str) -> Dec {\n    keep(s)\n}",
    ));
    assert!(hint.contains("dec.parse"), "{hint}");
}

#[test]
fn decimal_literals_are_checked_when_lexed() {
    let (code, msg, _) = first_diag(&with_main("const x: Dec = 1.1234567890123456789;"));
    assert!(
        code == Code::E0104 && msg.contains("more than 18 decimal places"),
        "{msg}"
    );
    let (code, msg, _) = first_diag(&with_main("const x: Dec = 01.5;"));
    assert!(code == Code::E0104 && msg.contains("leading zero"), "{msg}");
    let (code, msg, _) = first_diag(&with_main(
        "const x: Dec = 1234567890123456789012345678901234567890.5;",
    ));
    assert!(
        code == Code::E0104 && msg.contains("more than 38 digits"),
        "{msg}"
    );
}

#[test]
fn json_values_are_read_and_built_through_the_json_module() {
    ok(&with_main(
        "fn names(text: Str) -> Result<List<Str>, Error> {\n    let data = json.parse(text)?;\n    var out: List<Str> = [];\n    for user in json.as_list(json.get(data, \"users\")?)? {\n        out = list.push(out, json.as_str(json.get(user, \"name\")?)?);\n    }\n    Ok(out)\n}\n\nfn body(name: Str, total: Dec) -> Str {\n    var o: Map<Str, Json> = map.empty();\n    o = map.set(o, \"name\", json.string(name));\n    o = map.set(o, \"total\", json.dec(total));\n    o = map.set(o, \"tags\", json.array([json.null(), json.bool(true), json.int(1)]));\n    json.to_str(json.object(o))\n}",
    ));
}

#[test]
fn json_mistakes_get_specific_hints() {
    let (_, msg, hint) = first_diag(&with_main(
        "fn take(s: Str) -> Str {\n    s\n}\n\nfn a(j: Json) -> Str {\n    take(j)\n}",
    ));
    assert!(
        msg.contains("expected Str, found Json") && hint.contains("json.as_str"),
        "{msg} / {hint}"
    );
    let (_, _, hint) = first_diag(&with_main("fn b() -> Json {\n    json.array([1, 2])\n}"));
    assert!(
        hint.contains("wrap each one with `json.int(...)`"),
        "{hint}"
    );
    let (_, _, hint) = first_diag(&with_main(
        "fn c(o: Map<Str, Json>) -> Map<Str, Json> {\n    map.set(o, \"n\", 1.5)\n}",
    ));
    assert!(hint.contains("json.dec(...)"), "{hint}");
    let (code, _, hint) = first_diag(&with_main("fn d(j: Json) -> Str {\n    j.name\n}"));
    assert!(
        code == Code::E0201 && hint.contains("json.get(value, \"name\")?"),
        "{hint}"
    );
    let (_, _, hint) = first_diag(&with_main(
        "fn f(j: Json) -> Result<Int, Error> {\n    let n: Int = json.get(j, \"n\")?;\n    Ok(n)\n}",
    ));
    assert!(hint.contains("json.as_int(...)?"), "{hint}");
    let (_, msg, _) = first_diag(&with_main(
        "fn g(a: Json, b: Json) -> Bool {\n    a == b\n}",
    ));
    assert!(msg.contains("found Json"), "{msg}");
}

#[test]
fn dates_compare_sort_and_key_maps() {
    ok(&with_main(
        "fn latest(xs: List<Date>) -> Option<Date> {\n    list.get(list.reverse(list.sort(xs)), 0)\n}\n\nfn per_day(xs: List<Date>) -> Map<Date, Int> {\n    var m: Map<Date, Int> = map.empty();\n    for d in xs {\n        let n = match map.get(m, d) {\n            Some(c) => c,\n            None => 0,\n        };\n        m = map.set(m, d, n + 1);\n    }\n    m\n}\n\nfn overdue(due: Date, today: Date) -> Bool {\n    (due < today) and (due != today)\n}",
    ));
}

#[test]
fn date_mistakes_get_specific_hints() {
    let (code, msg, hint) = first_diag(&with_main("fn next(d: Date) -> Date {\n    d + 1\n}"));
    assert!(
        code == Code::E0202 && msg.contains("`+` does not work on Date values"),
        "{msg}"
    );
    assert!(
        hint.contains("date.add_days(d, n)") && hint.contains("date.days_between(a, b)"),
        "{hint}"
    );
    let (_, _, hint) = first_diag(&with_main("fn f() -> Str {\n    date.to_str(5)\n}"));
    assert!(hint.contains("date.new(year, month, day)?"), "{hint}");
    let (_, _, hint) = first_diag(&with_main(
        "fn take(s: Str) -> Str {\n    s\n}\n\nfn g(d: Date) -> Str {\n    take(d)\n}",
    ));
    assert!(hint.contains("date.to_str(...)"), "{hint}");
    let (_, _, hint) = first_diag(&with_main(
        "fn n(x: Int) -> Int {\n    x\n}\n\nfn h(d: Date) -> Int {\n    n(d)\n}",
    ));
    assert!(hint.contains("a Date is not a number"), "{hint}");
    let (_, msg, _) = first_diag(&with_main("fn k(m: Map<Dec, Int>) -> Int {\n    0\n}"));
    assert!(
        msg.contains("map keys must be Int, Str or Date, found Dec"),
        "{msg}"
    );
}

#[test]
fn https_requests_name_port_443_and_carry_headers() {
    ok(&with_main(
        "fn etag(token: Str) -> Result<Str, Error> needs net.connect(\"api.example.com:443\") {\n    let h = map.set(map.empty(), \"Authorization\", \"Bearer \" ++ token);\n    let r = net.request(\"GET\", \"https://api.example.com/v1/items\", h, \"\")?;\n    match map.get(r.headers, \"etag\") {\n        Some(v) => Ok(v),\n        None => Ok(\"\"),\n    }\n}",
    ));
    let (code, msg, hint) = first_diag(&with_main(
        "fn f() -> Result<HttpResponse, Error> {\n    net.request(\"DELETE\", \"https://api.example.com/v1/items/3\", map.empty(), \"\")\n}",
    ));
    assert!(
        code == Code::E0301 && msg.contains("net.request needs net.connect"),
        "{msg}"
    );
    assert!(
        hint.contains("net.connect(\"api.example.com:443\")"),
        "{hint}"
    );
    let (code, msg, hint) = first_diag(&with_main(
        "fn fake() -> HttpResponse {\n    HttpResponse(status: 200, body: \"ok\")\n}",
    ));
    assert!(
        code == Code::E0202 && msg.contains("all of its fields"),
        "{msg}"
    );
    assert!(
        hint.contains("HttpResponse(status: ..., body: ..., headers: ...)"),
        "{hint}"
    );
}

#[test]
fn examples_are_checked_bool_promises_without_permissions() {
    ok(&with_main(
        "fn double(x: Int) -> Int {\n    x * 2\n}\n\nexample \"doubles\" {\n    let y = double(4);\n    y == 8\n}",
    ));
    assert_eq!(
        codes(&with_main("example \"not a promise\" {\n    3\n}")),
        vec![Code::E0202]
    );
    assert_eq!(
        codes(&with_main(
            "example \"one\" {\n    true\n}\n\nexample \"one\" {\n    false\n}"
        )),
        vec![Code::E0207]
    );
    let d = check_source(&with_main(
        "fn hello() -> Unit needs stdout {\n    stdout.println(\"hi\");\n}\n\nexample \"prints\" {\n    hello();\n    true\n}",
    ));
    assert!(
        d.len() == 1
            && d[0].code == Code::E0302
            && d[0]
                .suggestion
                .as_deref()
                .is_some_and(|s| s.starts_with("examples cannot use permissions")),
        "{d:#?}"
    );
}

#[test]
fn example_is_only_a_keyword_at_the_top_level() {
    ok(&with_main(
        "fn f(example: Int) -> Int {\n    let x = example + 1;\n    x\n}",
    ));
}
