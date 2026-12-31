//! `kavach run`, as a person uses it.

use std::process::Command;

const CODE: &str = "fn gap(a: Int, b: Int) -> Int\n  requires \"in order\": a <= b\n{ return b - a }
fn either(a: Bool, b: Bool) -> Bool { return a or b }
fn later(a: Int) -> Int
fn tax(price: Decimal(2), rate: Decimal(4)) -> Decimal(2) { return round(price * rate, 2, half_up) }
fn nothing() -> Int { return 7 }
";

fn kavach(name: &str, args: &[&str]) -> (i32, String) {
    let folder = std::env::temp_dir().join(format!("kavach-run-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("code.kav"), CODE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kavach")).args(["run", folder.to_str().unwrap()]).args(args).output().unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap())
}

#[test]
fn answers() {
    for (args, expected) in [
        (vec!["gap", "3", "10"], "7\n"),
        (vec!["gap", "-10", "-3"], "7\n"),
        (vec!["either", "false", "true"], "true\n"),
        (vec!["either", "false", "false"], "false\n"),
        (vec!["nothing"], "7\n"),
        (vec!["tax", "19.99", "0.0825"], "1.65\n"),
        (vec!["tax", "-20", "0.05"], "-1.00\n"),
    ] {
        assert_eq!(kavach("answers", &args), (0, expected.to_string()), "{args:?}");
    }
}

#[test]
fn refusals_say_why() {
    for (args, code, expected) in [
        (vec!["gap", "5", "3"], 1, "requires \"in order\": a <= b"),
        (vec!["gap", "-9223372036854775808", "1"], 1, "stopped at code.kav:3: a number is too big or too small to store"),
        (vec!["gap", "5"], 2, "takes a: Int, b: Int, but you gave 1 input."),
        (vec!["nothing", "5"], 2, "takes no inputs, but you gave 1 input."),
        (vec!["gap", "x", "3"], 2, "`x` cannot be used for `a: Int`"),
        (vec!["gap", "9223372036854775808", "3"], 2, "too big or too small to store"),
        (vec!["tax", "1.005", "0.1"], 2, "would lose digits"),
        (vec!["either", "1", "true"], 2, "This must be Bool, but `1` is Int"),
        (vec!["later", "1"], 2, "no code yet"),
        (vec!["missing"], 2, "It has: gap, either, later, tax, nothing."),
        (vec![], 2, "Give the folder, the function and its inputs"),
    ] {
        let (got, out) = kavach("refusals", &args);
        assert!(got == code && out.contains(expected), "{args:?} exited with {got}: {out}");
    }
}
