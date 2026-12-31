mod common;

use common::{function, int, words};
use kavach::interp::{StopKind, Value};
use kavach::wasm::Ending;

#[test]
fn list_copy_and_value_equality_agree() {
    let f = function("fn f() -> Bool {
  var items: List(List(Bool)) = []
  let before = items
  push(items, [true, false])
  return len(before) == 0 and items == [[true, false]] and not items[0][1]
}");
    assert_eq!(f.run(&[]).unwrap().value, Value::Bool(true));
    assert_eq!(f.compiled().run(&f, &[]), Ending::Returned(Value::Bool(true)));
}

#[test]
fn read_is_proved_under_bounds_and_traps_outside() {
    let source = "fn f(items: List(Int), i: Int) -> Int
  requires 0 <= i < len(items)
  ensures result == items[i]
{ return items[i] }";
    assert_eq!(words(source), ["proved", "proved"]);
    let f = function(source);
    let one = Value::List(vec![int(7)]);
    assert_eq!(f.compiled().run(&f, &[one.clone(), int(0)]), Ending::Returned(int(7)));
    for index in [-1, 1, i64::MAX] {
        let args = [one.clone(), int(index)];
        let stop = f.run(&args).unwrap_err();
        assert_eq!(stop.kind, StopKind::OutOfRange);
        assert_eq!(f.compiled().run(&f, &args), Ending::Stopped(stop.kind, stop.function, stop.pos));
    }
}

#[test]
fn collection_rules_are_tested() {
    let source = "fn f(items: List(Int)) -> List(Int)
  ensures all(x in result: any(y in items: x == y))
  ensures sum(x in result: x) == sum(y in items: y)
{ return items }";
    assert_eq!(words(source), ["tested", "tested", "tested"]);
    let f = function(source);
    assert_eq!(f.compiled().run(&f, &[Value::List(vec![int(2), int(3)])]), Ending::Returned(Value::List(vec![int(2), int(3)])));
}
