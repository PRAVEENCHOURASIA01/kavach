//! The compiled program must do exactly what the interpreter does, and `check`
//! must notice when it does not.

mod common;
use common::random::Writer;
use common::*;
use kavach::check::Compiled;
use kavach::inputs::Inputs;
use kavach::interp::Value;
use kavach::wasm::{Binary, Ending, Program, compile};

/// Run both, and insist on the same value, or the same stop at the same place.
fn compare(f: &One, program: &mut Program, input: &[Value]) -> bool {
    let expected = match f.run(input) {
        Ok(r) => Ending::Returned(r.value),
        Err(stop) => Ending::Stopped(stop.kind, stop.function, stop.pos),
    };
    assert_eq!(program.run(f, input), expected, "{input:?}\n{:#?}", f.body);
    matches!(expected, Ending::Returned(_))
}

const EDGES: [i64; 17] = [
    0, 1, -1, 2, -2, 3, -7, 3037000499, 3037000500, -3037000500, 4611686018427387904,
    -4611686018427387904, 4611686018427387905, i64::MAX, i64::MAX - 1, i64::MIN, i64::MIN + 1,
];

#[test]
fn arithmetic_and_comparisons_match_at_every_edge() {
    for op in ["+", "-", "*", "/", "%"] {
        let f = function(&format!("fn f(a: Int, b: Int) -> Int {{ return a {op} b }}"));
        let mut program = f.compiled();
        for a in EDGES {
            for b in EDGES {
                compare(&f, &mut program, &[int(a), int(b)]);
            }
        }
    }
    for rule in ["a == b", "a != b", "a < b", "a <= b", "a > b", "a >= b", "a < b <= 2 < a + 5", "3 > a > b >= -9", "(a < b) == (b < a)", "(a < b) != true"] {
        let f = function(&format!("fn f(a: Int, b: Int) -> Bool {{ return {rule} }}"));
        let mut program = f.compiled();
        for a in EDGES {
            for b in EDGES {
                compare(&f, &mut program, &[int(a), int(b)]);
            }
        }
    }
    let f = function("fn f(a: Int) -> Int { return -a }");
    let mut program = f.compiled();
    for a in EDGES {
        compare(&f, &mut program, &[int(a)]);
    }
}

#[test]
fn random_programs_match() {
    let mut w = Writer::new(0xc0_1234_5678);
    let (mut returned, mut stopped) = (0, 0);
    for _ in 0..5_000 {
        let (head, body) = w.function();
        let f = function(&format!("{head}{body}"));
        let mut program = f.compiled();
        assert_eq!(program.problem(), None);
        let step = 1 + w.below(200);
        for input in Inputs::new(&f, Vec::new()).step_by(step).take(20) {
            if compare(&f, &mut program, &input) { returned += 1 } else { stopped += 1 }
        }
    }
    println!("{returned} runs returned and {stopped} stopped, all the same as the interpreter");
    assert!(returned > 10_000 && stopped > 10_000);
}

/// Rounding at every tie, sign and limit.
#[test]
fn rounding_matches_at_every_edge() {
    for mode in ["down", "half_up", "half_even"] {
        let f = function(&format!("fn f(a: Decimal(2), b: Decimal(1)) -> Decimal(2) {{ return round(a / b, 2, {mode}) }}"));
        let g = function(&format!("fn f(a: Decimal(4), b: Int) -> Decimal(1) {{ return round(a + b, 1, {mode}) }}"));
        let (mut f_compiled, mut g_compiled) = (f.compiled(), g.compiled());
        for a in EDGES.into_iter().chain(-30..30).chain([5000, 15000, 25000, -5000, -15000, 4999, 5001]) {
            for b in EDGES.into_iter().chain(-12..12) {
                compare(&f, &mut f_compiled, &[Value::Decimal(a.into(), 2), Value::Decimal(b.into(), 1)]);
                compare(&g, &mut g_compiled, &[Value::Decimal(a.into(), 4), int(b)]);
            }
        }
    }
}

#[test]
fn a_file_with_many_functions_runs_the_right_one() {
    let project = project("fn one() -> Int { return 1 }\nfn later(a: Int) -> Int\nfn yes(b: Bool) -> Bool { return not b }\nfn two() -> Int { return 2 }");
    let mut compiled = Program::new(&project);
    assert_eq!(compiled.run(project.get("one"), &[]), Ending::Returned(int(1)));
    assert_eq!(compiled.run(project.get("yes"), &[Value::Bool(true)]), Ending::Returned(Value::Bool(false)));
    assert_eq!(compiled.run(project.get("two"), &[]), Ending::Returned(int(2)));
    assert!(matches!(compiled.run(project.get("later"), &[int(1)]), Ending::Broken(_)));
}

const SOURCE: &str = "fn f(a: Int, b: Int) -> Int
  requires 0 <= a <= 1000 and 0 <= b <= 1000
  ensures result >= 0
{ if a > b { return a - b }
  return b * 2 }";

/// What `check` says when the compiler turned the source into something else.
fn miscompiled(from: &str, to: &str) -> Compiled {
    assert!(SOURCE.contains(from));
    let wrong = function(&SOURCE.replace(from, to));
    function(SOURCE).check_compiled(&mut wrong.compiled()).compiled
}

#[test]
fn a_wrong_compiler_is_caught() {
    assert_eq!(miscompiled("a > b", "a > b"), Compiled::Same { inputs: 1_000 });
    for (from, to, input, source, compiled) in [
        ("a > b", "a >= b", "a = 1, b = 1", "returns 2", "returns 0"),
        ("a - b", "a + b", "a = 2, b = 1", "returns 1", "returns 3"),
        ("b * 2", "b * 3", "a = 0, b = 1", "returns 2", "returns 3"),
        ("b * 2", "b * 2 / b", "a = 0, b = 0", "returns 0", "stops at line 5 in `f`: something is divided by zero"),
    ] {
        match miscompiled(from, to) {
            Compiled::Different { input: found, interpreter, compiled: got } => {
                let found: Vec<String> = found.iter().map(|(n, v)| format!("{n} = {v}")).collect();
                assert_eq!((found.join(", ").as_str(), interpreter.as_str(), got.as_str()), (input, source, compiled));
            }
            other => panic!("{from} -> {to}: {other:?}"),
        }
    }
}

/// Stopping for the right reason but in the wrong place is still a difference.
#[test]
fn stopping_somewhere_else_is_caught() {
    let source = "fn f(a: Int) -> Int { return a + 1 }";
    let moved = "fn f(a: Int) -> Int {\n return a + 1 }";
    let result = function(source).check_compiled(&mut function(moved).compiled()).compiled;
    assert!(matches!(result, Compiled::Different { .. }), "{result:?}");
}

/// Damage each byte of a compiled program in turn. Kavach must never crash,
/// and must never report a match for a program that behaves differently.
#[test]
fn damaged_programs_never_pass_by_accident() {
    let f = function(SOURCE);
    let Binary { bytes: good, places } = compile(&f.project);
    let (mut refused, mut caught, mut harmless) = (0, 0, 0);
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        let mut program = Program::load(&Binary { bytes: bad, places: places.clone() });
        if program.problem().is_some() {
            refused += 1;
            continue;
        }
        let mut differs = false;
        for a in 0..12 {
            for b in 0..12 {
                let expected = Ending::Returned(f.run(&[int(a), int(b)]).unwrap().value);
                differs |= program.run(&f, &[int(a), int(b)]) != expected;
            }
        }
        match f.check_compiled(&mut program).compiled {
            Compiled::Same { .. } if !differs => harmless += 1,
            Compiled::Same { .. } => panic!("byte {i} changed the program, and check did not notice"),
            _ => caught += 1,
        }
    }
    println!("{refused} damaged programs were refused, {caught} were caught, {harmless} did the same as before");
    assert!(refused > 20 && caught > 20);
}

#[test]
fn few_allowed_inputs_are_still_compared() {
    let source = "fn f(a: Int, b: Int) -> Int
      requires a * 3 == 370370367036 and b == a + 5
      ensures result == 5
    { return b - a }";
    let f = function(source);
    match f.check().compiled {
        Compiled::Same { inputs } => assert!(inputs >= 1),
        other => panic!("{other:?}"),
    }
}
