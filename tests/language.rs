//! What programs mean, and what Kavach says about mistakes in them.

mod common;
use common::*;
use kavach::interp::Value;

fn value(expr: &str) -> String {
    let f = function(&format!("fn f(min: Int) -> Int {{ return {expr} }}"));
    match f.run(&[int(i64::MIN)]) {
        Ok(r) => r.value.to_string(),
        Err(stop) => format!("stops: {}", stop.reason),
    }
}

#[test]
fn arithmetic() {
    for (expr, expected) in [
        ("2 + 3 * 4", "14"),
        ("(2 + 3) * 4", "20"),
        ("10 - 3 - 2", "5"),
        ("7 / 2", "3"),
        ("-7 / 2", "-3"),
        ("7 / -2", "-3"),
        ("-7 % 2", "-1"),
        ("7 % -2", "1"),
        ("-(2 + 3)", "-5"),
        ("9223372036854775807", "9223372036854775807"),
        ("-9223372036854775808", "-9223372036854775808"),
        ("min % -1", "0"),
    ] {
        assert_eq!(value(expr), expected, "{expr}");
    }
}

#[test]
fn errors_stop_the_program() {
    for (expr, expected) in [
        ("9223372036854775807 + 1", "too big for Int"),
        ("min - 1", "too small for Int"),
        ("-min", "too big for Int"),
        ("min / -1", "too big for Int"),
        ("4611686018427387904 * 2", "too big for Int"),
        ("1 / 0", "divides by zero"),
        ("1 % 0", "divides by zero"),
        // The final answer would fit, but a step on the way does not.
        ("9223372036854775807 + 1 - 1", "too big for Int"),
    ] {
        assert!(value(expr).contains(expected), "{expr}: {}", value(expr));
    }
}

#[test]
fn and_or_skip_the_right_side() {
    let f = function("fn f(a: Int) -> Bool { return a != 0 and 10 / a > 1 }");
    assert_eq!(f.run(&[int(0)]).unwrap().value, Value::Bool(false));
    let f = function("fn f(a: Int) -> Bool { return a == 0 or 10 / a > 1 }");
    assert_eq!(f.run(&[int(0)]).unwrap().value, Value::Bool(true));
}

#[test]
fn variables_and_branches() {
    let f = function(
        "fn f(a: Int) -> Int {
           var total: Int = a
           if a > 10 {
             let extra = 5
             total = total + extra
           } else if a < 0 {
             return 0
           } else {
             total = 1
           }
           return total
         }",
    );
    for (a, expected) in [(20, 25), (-3, 0), (4, 1)] {
        assert_eq!(f.run(&[int(a)]).unwrap().value, int(expected));
    }
}

/// Printing and reading a contract back must not change it, or locks would break.
#[test]
fn contracts_print_the_same_after_reading_them_back() {
    for rule in [
        "a - (b - c) == a - b + c",
        "a * (b + c) >= -a * -5",
        "(a == b) == (b == c)",
        "not (a == b and b == c) or c > 0",
        "(a > 0 implies b > 0) implies c > 0",
        "a > 0 implies b > 0 implies c > 0",
        "a > 0 and (b > 0 or c > 0)",
        "0 <= a < b <= 10",
        "--a == a and -(-5) == 5",
        "a / (b * c) == a / b / c or a % (b % c) > 0",
        "not not (a > 0)",
    ] {
        let source = |rule: &str| format!("fn f(a: Int, b: Int, c: Int) -> Int\n  requires {rule}\n  ensures \"x\": {rule}");
        let once = function(&source(rule)).contract();
        let twice = function(&once).contract();
        assert_eq!(once, twice);
        // The meaning is the same too, on a spread of inputs.
        let (first, second) = (function(&source(rule)), function(&once));
        for n in 0..125 {
            let input = [int(n % 5 - 2), int(n / 5 % 5 - 2), int(n / 25 - 2)];
            let of = |f: &One| kavach::interp::holds(f, &f.requires[0].expr, &input, None).ok();
            assert_eq!(of(&first), of(&second), "{rule}");
        }
    }
}

#[test]
fn layout_and_comments_do_not_change_a_contract() {
    let a = function("fn f(a: Int) -> Int\n  requires a > 0 and a < 9\n  ensures result == a\n{ return a }");
    let b = function("// note\nfn f( a:Int )->Int requires (a > 0)\n   and a < 9 // why\n\n  ensures ((result) == a)\n{\n return a+0\n}");
    assert_eq!(a.contract(), b.contract());
}

#[test]
fn mistakes_are_explained() {
    let body = |code: &str| format!("fn f(a: Int, ok: Bool) -> Int {{\n{code}\n}}");
    for (source, message, fix) in [
        (body("return a;"), "does not use semicolons", "remove `;`"),
        (body("if a > 0 && ok { return 1 }\nreturn 0"), "`&&` is not used", "write `and`"),
        (body("if !ok { return 1 }\nreturn 0"), "`!` is not used", "write `not`"),
        (body("if a = 1 { return 1 }\nreturn 0"), "it does not compare", "write `==`"),
        (body("let mut x = 1\nreturn x"), "`let mut`", "write `var`"),
        (body("let x = 1\nx = 2\nreturn x"), "made with `let`", "var x = ..."),
        (body("a = 2\nreturn a"), "inputs never change", "var new_a = a"),
        (body("total = 2\nreturn a"), "nothing named `total`", "var total = ..."),
        (body("return b"), "nothing named `b`", "names available here: `a`, `ok`"),
        (body("return ok"), "returns Int, but `ok` is Bool", "use a number"),
        (body("if a { return 1 }\nreturn 0"), "must be true or false", "x > 0"),
        (body("if ok { return 1 }"), "reach its end without returning", "add a `return`"),
        (body("return 1\nreturn 2"), "can never run", "remove it"),
        (body("let a = 1\nreturn a"), "already used", "no name can hide another"),
        (body("let f = 1\nreturn f"), "name of a function", "no name can hide another"),
        (body("return 1.5"), "only has whole numbers", "Int"),
        (body("return 9223372036854775808"), "does not fit in Int", "Int goes from"),
        (body("return a + ok"), "`+` needs numbers", "use a number"),
        (body("return result"), "only known after", "only in `ensures`"),
        (body("return g(1)"), "no function named `g`", "write this function"),
        (body("return f(1, ok)"), "cannot call itself", "use a loop"),
        ("fn g(a: Int) -> Int { return h(a) }\nfn h(a: Int) -> Int { return g(a) }".into(), "`g` calls `h` calls `g`", "use a loop"),
        ("fn g(a: Int) -> Int { return 1 }\nfn h(a: Int) -> Int { return g(a, 1) }".into(), "gives 2 inputs, but `g` takes 1", "(a: Int)"),
        ("fn g(a: Int) -> Int { return 1 }\nfn h(a: Int) -> Int { return g(a > 1) }".into(), "`g` needs Int for `a`", "use a number"),
        ("fn g(a: Int) -> Int { return 1 }\nfn h(a: Int) -> Int\n  ensures g(a) == 1\n{ return 1 }".into(), "A rule cannot call `g`", "quietly change"),
        ("fn g(a: Int) -> Int { return 1 }\nfn h(a: Int) -> Int {\n g(a)\n return 1 }".into(), "result of `g(...)` is not used", "give it a name"),
        (body("for i in 0..3 { }\nreturn 1"), "not in this version", "choose another"),
        (body("return a > 0 implies ok"), "only for rules", "use `if`"),
        (body("a + 1\nreturn a"), "Expected `=`", "a statement starts with"),
        ("fn f(a: i64) -> Int { return a }".into(), "`i64` is not a type", "`Int` or `Bool`"),
        ("fn f(a: Int) { return a }".into(), "Expected `->`", "what the function returns"),
        ("fn f() -> Int { return 1 }\nfn f() -> Int { return 2 }".into(), "two functions named `f`", "rename"),
        ("fn f(a: Int) -> Int\n  requires result > 0\n{ return a }".into(), "only known after", "`ensures`"),
        ("fn f(a: Int) -> Int\n  requires a + 1\n{ return a }".into(), "must be true or false", "compare"),
        ("fn f(a: Int) -> Int\n  ensures 0 < result > a\n{ return a }".into(), "cannot be chained", "join two comparisons"),
        ("fn f(a: Int) -> Int\n  ensures a => 1\n{ return a }".into(), "`=>`", "implies"),
        ("fn f(a: Int) -> Int\n  ensures \"\": a > 1\n{ return a }".into(), "empty name", "describe the rule"),
        ("let x = 1".into(), "Expected a function", "starts with `fn`"),
    ] {
        let said = mistake(&source);
        assert!(said.contains(message) && said.contains(fix), "for:\n{source}\nKavach said:\n{said}");
    }
}

/// A rule is approved by reading it, so nothing may make it look different.
#[test]
fn deceptive_characters_are_refused() {
    for c in ['\u{202E}', '\u{200B}', '\u{1b}', '\u{8}', '\u{2066}', '\u{FEFF}', '\u{E0041}'] {
        let said = mistake(&format!("fn f(a: Int) -> Int\n  ensures \"fine{c}\": result > 0\n{{ return 1 }}"));
        assert!(said.contains("invisible or control character"), "{said}");
        assert!(said.starts_with("test.kav:2:"), "{said}");
    }
    // Letters that only look like ours cannot be names.
    assert!(mistake("fn f(а: Int) -> Int { return 1 }").contains("no meaning"));
}

#[test]
fn hostile_nesting_gets_a_message() {
    let deep = format!("fn f() -> Int {{ return {}1{} }}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(mistake(&deep).contains("nested too deeply"));
    let long = format!("fn f() -> Int {{ return 1{} }}", " + 1".repeat(100_000));
    assert!(mistake(&long).contains("nested too deeply"));
}
