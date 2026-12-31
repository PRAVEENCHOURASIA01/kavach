//! Every rule gets the right level, and never a better one than it earned.

mod common;
use common::*;
use kavach::check::Outcome;

fn failure(source: &str, rule: usize) -> (String, String, String) {
    match &results(source)[rule].outcome {
        Outcome::Failed(x) => {
            assert!(!x.kavach_bug, "{x:?}");
            let input: Vec<String> = x.input.iter().map(|(n, v)| format!("{n} = {v}")).collect();
            (input.join(", "), x.expected.clone(), x.actual.clone())
        }
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn correct_code_is_proved() {
    let source = "fn larger(a: Int, b: Int) -> Int
      ensures result >= a and result >= b
      ensures result == a or result == b
    { if a > b { return a }
      return b }";
    assert_eq!(words(source), ["proved"; 3]);
}

#[test]
fn a_wrong_answer_is_failed_with_the_smallest_input() {
    let source = "fn larger(a: Int, b: Int) -> Int
      ensures result >= a and result >= b
    { if a < b { return a }
      return b }";
    let (input, expected, actual) = failure(source, 1);
    assert_eq!(input, "a = 1, b = 0");
    assert_eq!(expected, "result >= 1 and result >= 0");
    assert_eq!(actual, "result = 0");
}

/// A bug that only shows on one value far from anything small.
#[test]
fn a_needle_in_a_haystack_is_found() {
    let source = "fn f(a: Int) -> Int
      requires a >= 0
      ensures result == a
    { if a * 7 == 86419753084 { return 0 }
      return a }";
    // The multiplication can also overflow, which is a second, separate bug.
    assert_eq!(words(source), ["failed", "failed"]);
    assert_eq!(failure(source, 1).0, "a = 12345679012");
}

#[test]
fn overflow_is_failed_at_its_edge() {
    let source = "fn add_one(a: Int) -> Int
      ensures result == a + 1
    { return a + 1 }";
    assert_eq!(words(source), ["failed", "not checked"]);
    let (input, _, actual) = failure(source, 0);
    assert_eq!(input, "a = 9223372036854775807");
    assert!(actual.contains("too big for Int"), "{actual}");

    let fixed = source.replace("ensures", "requires a < 1000000\n ensures");
    assert_eq!(words(&fixed), ["proved", "proved"]);
}

#[test]
fn division_by_zero_is_failed() {
    let source = "fn share(total: Int, people: Int) -> Int
      requires total >= 0
      ensures result <= total
    { return total / people }";
    assert_eq!(failure(source, 0).0, "total = 0, people = 0");
}

/// Z3 cannot settle this one. It must be called tested, with a count.
#[test]
fn no_proof_means_tested_not_proved() {
    let source = "fn f(a: Int, b: Int, c: Int) -> Bool
      requires 1 < a < 100000 and 1 < b < 100000 and 1 < c < 100000
      ensures result == false
    { return a * a * a + b * b * b == c * c * c }";
    let r = results(source);
    assert_eq!(r[0].outcome, Outcome::Proved);
    match &r[1].outcome {
        Outcome::Tested { inputs, why_not_proved } => {
            assert_eq!(*inputs, 10_000);
            assert!(why_not_proved.contains("work limit"), "{why_not_proved}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_code_is_not_checked() {
    assert_eq!(words("fn f(a: Int) -> Int\n  ensures result > a"), ["not checked"; 2]);
}

/// With no allowed input, every rule is true about nothing.
#[test]
fn impossible_requires_is_not_checked() {
    let source = "fn f(a: Int) -> Int
      requires a > 5 and a < 3
      ensures result == 1
    { return 2 }";
    assert_eq!(words(source), ["not checked"; 2]);
}

/// A rule that breaks down for some input cannot be called proved.
#[test]
fn a_rule_that_divides_by_zero_is_not_checked() {
    let source = "fn f(a: Int) -> Int
      ensures 10 / a >= -10
    { return 1 }";
    assert_eq!(words(source), ["proved", "not checked"]);
    let source = "fn f(a: Int) -> Int
      requires 10 / a > 0
      ensures result == 1
    { return 1 }";
    assert_eq!(words(source), ["not checked"; 2]);
    // Guarded, it is fine.
    let source = "fn f(a: Int) -> Int
      requires a != 0
      requires 10 / a > 0
      ensures a == 0 or 10 / a > 0
    { return 1 }";
    assert_eq!(words(source), ["proved"; 2]);
}

/// Rules use numbers without a size limit, so they mean what they say.
#[test]
fn rules_do_not_overflow() {
    let source = "fn capped_sum(a: Int, b: Int) -> Int
      requires a >= 0 and b >= 0
      ensures a + b <= 9223372036854775807 implies result == a + b
      ensures a + b > 9223372036854775807 implies result == 9223372036854775807
    { if a > 9223372036854775807 - b { return 9223372036854775807 }
      return a + b }";
    assert_eq!(words(source), ["proved"; 3]);
}

/// Running twice gives exactly the same answers.
#[test]
fn results_repeat() {
    let source = "fn f(a: Int, b: Int) -> Int
      requires b > 3
      ensures result < 500
    { return a / b }";
    assert_eq!(format!("{:?}", results(source)), format!("{:?}", results(source)));
}

const TAX: &str = "fn tax(price: Decimal(2), percent: Int) -> Decimal(2)
  requires 0 <= price <= 1000000
  requires 0 <= percent <= 100
  ensures \"never negative\": result >= 0
  ensures \"never more than the price\": result <= price
  ensures \"off by half a cent at most\": -0.005 <= result - price * percent * 0.01 <= 0.005
{ return round(price * percent / 100, 2, half_up) }";

#[test]
fn money_rules_are_proved() {
    assert_eq!(words(TAX), ["proved"; 4]);
}

#[test]
fn rounding_the_wrong_way_is_failed() {
    let (input, expected, actual) = failure(&TAX.replace("half_up", "down"), 3);
    assert_eq!(input, "price = 0.09, percent = 6");
    assert_eq!(expected, "-0.0050 <= result - 0.0054 <= 0.0050");
    assert_eq!(actual, "result = 0.00");
}

#[test]
fn a_contract_shows_numbers_as_they_were_written() {
    assert!(function(TAX).contract().contains("requires 0 <= price <= 1000000\n"));
}
