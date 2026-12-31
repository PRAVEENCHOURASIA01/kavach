//! Functions that call functions: each is checked against the contracts of the
//! others, and is only as good as they are.

mod common;
use common::*;
use kavach::check::{Outcome, check_all};
use kavach::saved::Saved;

/// The result of every function, by name, as `check` would show it.
fn all(source: &str) -> Vec<(String, &'static str, String)> {
    let project = project(source);
    let results = check_all(&project, |_| None, &mut Saved::nothing());
    let mut out: Vec<_> = project.functions.iter().zip(results).map(|(f, r)| {
        let worst = r.rules.iter().min_by_key(|r| r.outcome.rank()).unwrap();
        let why = match &worst.outcome {
            Outcome::NotChecked { why } => why.clone(),
            Outcome::Tested { why_not_proved, .. } => why_not_proved.clone(),
            Outcome::Failed(x) => format!("{} in {}", x.actual, x.function),
            Outcome::Proved => String::new(),
        };
        (f.name.clone(), word(&worst.outcome), why)
    }).collect();
    out.sort();
    out
}

const DOUBLE: &str = "fn double(a: Int) -> Int
  requires -1000 <= a <= 1000
  ensures result == a * 2
{ return a + a }
";

#[test]
fn a_caller_is_proved_from_the_contract() {
    let out = all(&format!("fn four_times(a: Int) -> Int
      requires -500 <= a <= 500
      ensures result == a * 4
    {{ return double(double(a)) }}\n{DOUBLE}"));
    assert_eq!((out[0].1, out[1].1), ("proved", "proved"), "{out:?}");
}

#[test]
fn breaking_the_requires_of_a_called_function_fails() {
    let source = format!("{DOUBLE}fn twice(a: Int) -> Int
      requires 0 <= a <= 2000
    {{ return double(a) }}");
    let f = function(&source);
    match &f.check().rules[0].outcome {
        Outcome::Failed(x) => {
            assert_eq!(x.input[0].1, int(1001));
            assert!(x.actual.contains("`double(a)` is not allowed, because `double` requires -1000 <= a <= 1000 and gets a = 1001"), "{}", x.actual);
        }
        other => panic!("{other:?}"),
    }
}

/// The code is right, but the contract it relies on does not say enough.
#[test]
fn a_contract_that_says_too_little_gives_tested() {
    let out = all("fn pick(a: Int) -> Int
      ensures result >= a
    { return a }
    fn same(a: Int) -> Int
      ensures result == a
    { return pick(a) }");
    assert_eq!((out[0].1, out[1].1), ("proved", "tested"), "{out:?}");
    assert!(out[1].2.contains("contract of `pick` may say too little"), "{out:?}");
}

const HARD: &str = "fn hard(a: Int, b: Int, c: Int) -> Bool
  requires 1 < a < 1000 and 1 < b < 1000 and 1 < c < 1000
  ensures result == false
{ return a * a * a + b * b * b == c * c * c }
";

/// A proof that leans on something only tested is not a proof.
#[test]
fn tested_spreads_to_callers() {
    let out = all(&format!("{HARD}fn middle(a: Int) -> Bool
      requires 1 < a < 1000
      ensures result == false
    {{ return hard(a, a, a) }}
    fn top(a: Int) -> Bool
      requires 1 < a < 1000
      ensures not result
    {{ return middle(a) }}"));
    assert_eq!([out[0].1, out[1].1, out[2].1], ["tested"; 3], "{out:?}");
    assert!(out[1].2.contains("relies on `hard`") && out[2].2.contains("relies on `middle`"), "{out:?}");
}

#[test]
fn failure_and_missing_code_spread_to_callers() {
    let out = all("fn wrong(a: Int) -> Int
      ensures result > a
    { return a }
    fn uses_wrong(a: Int) -> Int
      ensures result > a
    { return wrong(a) }
    fn planned(a: Int) -> Int
      ensures result == a
    fn uses_planned(a: Int) -> Int
      ensures result == a
    { return planned(a) }");
    let short: Vec<_> = out.iter().map(|(n, w, _)| (n.as_str(), *w)).collect();
    assert_eq!(short, [("planned", "not checked"), ("uses_planned", "not checked"), ("uses_wrong", "not checked"), ("wrong", "failed")]);
    assert!(out[1].2.contains("`planned`, which has no code yet") && out[2].2.contains("deal with `wrong` first"), "{out:?}");
}

/// The place is in the function that stopped, not in the one that called it.
#[test]
fn stopping_inside_a_called_function_is_traced() {
    let f = function("fn inner(a: Int) -> Int {\n  return 10 / a }\nfn outer(a: Int) -> Int {\n  return inner(a) }");
    let stop = f.run(&[int(0)]).unwrap_err();
    assert_eq!((stop.function.as_str(), stop.pos.line), ("inner", 2));
    assert_eq!(f.compiled().run(&f, &[int(0)]).to_string(), "stops at line 2 in `inner`: something is divided by zero");
}

/// Many functions that share what they call must not take exponential time.
#[test]
fn a_deep_web_of_calls_is_quick() {
    let mut source = "fn f0(a: Int) -> Int\n  requires 0 <= a <= 1\n  ensures result == a\n{ return a }\n".to_string();
    for i in 1..40 {
        let p = i - 1;
        source += &format!("fn f{i}(a: Int) -> Int\n  requires 0 <= a <= 1\n  ensures result == a\n{{ return f{p}(a) }}\n");
    }
    source += "fn wide(a: Int) -> Int\n  requires 0 <= a <= 1\n  ensures result == 2 * a\n{ return f39(a) + f38(a) }";
    assert!(all(&source).iter().all(|(_, w, _)| *w != "failed"));
}
