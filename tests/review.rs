mod common;

use common::function;
use kavach::{review, solver};

#[test]
fn audit_finds_tautologies_and_impossible_inputs() {
    let f = function("fn f(x: Int) -> Int\n  requires true\n  requires x >= 0\n  ensures result == result\n{ return x }");
    let audit = solver::audit(&f);
    assert!(!audit.impossible);
    assert_eq!(audit.always_true, ["requires true", "ensures result == result"]);
    let f = function("fn f(x: Int) -> Int\n  requires x > 1\n  requires x <= 1\n{ return x }");
    assert!(solver::audit(&f).impossible);
}

#[test]
fn only_real_changes_in_behavior_flag_a_weak_contract() {
    let f = function("fn f(x: Int) -> Int\n  requires x >= 0\n  ensures result >= 0\n{ return x }");
    let witness = review::mutations(&f.project, &f).witness.unwrap();
    assert_eq!(witness.input, [common::int(1)]);
    assert_eq!(witness.original, common::int(1));
    assert_eq!(witness.changed, common::int(0));
    let f = function("fn f(x: Int) -> Int\n  requires x >= 0\n  ensures result == x\n{ return x }");
    let mutations = review::mutations(&f.project, &f);
    assert_eq!((mutations.tried, mutations.caught), (1, 1));
    assert!(mutations.witness.is_none());
}
