mod common;

use common::{function, int, mistake};
use kavach::check::{Compiled, Outcome};
use kavach::interp::StopKind;
use kavach::wasm::Ending;

const COUNT: &str = "fn count(n: Int) -> Int
  requires 0 <= n <= 200
  ensures result == n
{
  var total = 0
  for i in 0..n
    invariant \"each completed iteration adds one\": total == i
  {
    total = total + 1
  }
  return total
}";

#[test]
fn for_checks_entry_and_exit_and_matches_wasm() {
    let f = function(COUNT);
    for n in [0, 1, 200] {
        assert_eq!(f.run(&[int(n)]).unwrap().value, int(n));
        assert!(matches!(f.compiled().run(&f, &[int(n)]), Ending::Returned(value) if value == int(n)));
    }
    let results = f.check();
    assert!(results.rules.iter().all(|rule| matches!(rule.outcome, Outcome::Tested { .. })));
    assert!(matches!(results.compiled, Compiled::Same { inputs } if inputs >= 100));

    let f = function(&COUNT.replace("total + 1", "total + 2"));
    let results = f.check();
    let Outcome::Failed(failure) = &results.rules[2].outcome else { panic!("{:?}", results.rules) };
    assert_eq!(failure.input, vec![("n".into(), int(1))]);
    assert_eq!(failure.line, 7);
}

#[test]
fn nested_while_shares_a_budget_with_calls() {
    let f = function("fn spin(n: Int) -> Int {
  var left = n
  while left > 0 { left = left - 1 }
  return left
}
fn twice() -> Int {
  let first = spin(6000)
  return first + spin(6000)
}");
    assert!(matches!(f.run(&[]), Err(stop) if stop.kind == StopKind::LoopLimit && stop.function == "spin"));
    assert!(matches!(f.compiled().run(&f, &[]), Ending::Stopped(StopKind::LoopLimit, name, _) if name == "spin"));
    assert!(matches!(f.check().rules[0].outcome, Outcome::NotChecked { .. }));
}

#[test]
fn loop_bounds_are_captured_and_counters_are_immutable() {
    let f = function("fn f() -> Int {
  var n = 3
  for i in 0..n { n = n - 1 }
  for i in 4..2 { n = n + 1 }
  return n
}");
    assert_eq!(f.run(&[]).unwrap().value, int(0));
    assert!(matches!(f.compiled().run(&f, &[]), Ending::Returned(value) if value == int(0)));
    assert!(mistake("fn f() -> Int {\n for i in 0..1 { i = 2 }\n return 0\n}").contains("never changes"));
}
