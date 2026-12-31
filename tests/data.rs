mod common;

use common::{function, int, mistake, words};
use kavach::interp;
use kavach::interp::Value;
use kavach::wasm::Ending;

const SOURCE: &str = "struct Account {
  plan: Plan
  overdue: Bool
}

enum Plan { Free, Pro, Team(seats: Int) }

fn monthly_price(account: Account) -> Int
  ensures account.plan == Plan.Free implies result == 0
  ensures result >= 0
{
  var price = 0
  match account.plan {
    Plan.Free => { price = 0 }
    Plan.Pro => { price = 12 }
    Plan.Team(seats) => {
      if seats <= 1 { price = 9 }
      else { price = 18 }
    }
  }
  return price
}";

#[test]
fn match_and_record_projection_are_proved_and_compiled() {
    assert_eq!(words(SOURCE), ["proved"; 3]);
    let f = function(SOURCE);
    let mut compiled = f.compiled();
    for (variant, expected) in [("Free", 0), ("Pro", 12), ("Team(7)", 18), ("Team(-2)", 9)] {
        let mut value = kavach::parser::parse_value(&format!("Account {{ plan: Plan.{variant}, overdue: false }}")).unwrap();
        kavach::types::check_value(&mut value, &f.params[0].ty).unwrap();
        let args = [interp::value(&value).unwrap()];
        assert_eq!(f.run(&args).unwrap().value, int(expected));
        assert_eq!(compiled.run(&f, &args), Ending::Returned(int(expected)));
    }
}

#[test]
fn missing_arms_and_recursive_types_are_rejected() {
    assert!(mistake(&SOURCE.replace("    Plan.Pro => { price = 12 }", "")).contains("missing `Plan.Pro`"));
    assert!(mistake("struct Node { kids: List(Node) }\nfn f() -> Int { return 0 }").contains("recursive"));
}

#[test]
fn reachable_type_declarations_are_locked_even_in_a_contract_expression() {
    let source = "enum Flag { Off, On }\nfn f() -> Bool\n  ensures result == (Flag.Off == Flag.On)\n{ return false }";
    let before = function(source).contract();
    let after = function(&source.replace("Off, On", "On, Off")).contract();
    assert!(before.contains("uses enum Flag { Off, On }"));
    assert_ne!(before, after);
}

#[test]
fn text_uses_unicode_scalar_indices_and_prints_escaped_values() {
    let source = "fn first(text: Text) -> Text
  requires len(text) > 0
  ensures len(result) == 1
{ return text[0] }";
    let f = function(source);
    let inputs = [Value::Text("é🪴".into())];
    assert_eq!(f.run(&inputs).unwrap().value, Value::Text("é".into()));
    assert_eq!(f.compiled().run(&f, &inputs), Ending::Returned(Value::Text("é".into())));
    assert_eq!(words(source), ["tested"; 2]);
    assert_eq!(Value::Text("\n\"".into()).to_string(), r#""\n\"""#);
    assert!(mistake(r#"fn f() -> Text { return "\u202e" }"#).contains("invisible"));
}
