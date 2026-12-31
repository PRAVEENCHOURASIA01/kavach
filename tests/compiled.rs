//! The compiled program must do exactly what the interpreter does, and `check`
//! must notice when it does not.

mod common;
use common::random::Writer;
use common::*;
use kavach::ast::Function;
use kavach::check::{Compiled, check};
use kavach::interp::{Value, run};
use kavach::wasm::{Ending, Program, compile};

/// Run both, and insist on the same value, or the same stop at the same place.
fn compare(f: &Function, program: &mut Program, input: &[Value]) -> bool {
    let expected = match run(f, input) {
        Ok(r) => Ending::Returned(r.value),
        Err(stop) => Ending::Stopped(stop.kind, stop.pos),
    };
    assert_eq!(program.run(f, input), expected, "{input:?}\n{f:#?}");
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
        let mut program = Program::new(std::slice::from_ref(&f));
        for a in EDGES {
            for b in EDGES {
                compare(&f, &mut program, &[int(a), int(b)]);
            }
        }
    }
    for rule in ["a == b", "a != b", "a < b", "a <= b", "a > b", "a >= b", "a < b <= 2 < a + 5", "3 > a > b >= -9", "(a < b) == (b < a)", "(a < b) != true"] {
        let f = function(&format!("fn f(a: Int, b: Int) -> Bool {{ return {rule} }}"));
        let mut program = Program::new(std::slice::from_ref(&f));
        for a in EDGES {
            for b in EDGES {
                compare(&f, &mut program, &[int(a), int(b)]);
            }
        }
    }
    let f = function("fn f(a: Int) -> Int { return -a }");
    let mut program = Program::new(std::slice::from_ref(&f));
    for a in EDGES {
        compare(&f, &mut program, &[int(a)]);
    }
}

#[test]
fn random_programs_match() {
    let mut w = Writer::new(0xc0_1234_5678);
    let (mut returned, mut stopped) = (0, 0);
    for _ in 0..5_000 {
        let f = function(&format!("fn f(a: Int, b: Int, flag: Bool) -> Int {}", w.body()));
        let mut program = Program::new(std::slice::from_ref(&f));
        assert_eq!(program.problem(), None);
        for _ in 0..20 {
            let mut pick = || if w.below(3) == 0 { EDGES[w.below(17) as usize] } else { w.below(21) as i64 - 10 };
            let input = [int(pick()), int(pick()), Value::Bool(w.below(2) == 0)];
            if compare(&f, &mut program, &input) { returned += 1 } else { stopped += 1 }
        }
    }
    println!("{returned} runs returned and {stopped} stopped, all the same as the interpreter");
    assert!(returned > 10_000 && stopped > 10_000);
}

#[test]
fn a_file_with_many_functions_runs_the_right_one() {
    let functions = program("fn one() -> Int { return 1 }\nfn later(a: Int) -> Int\nfn yes(b: Bool) -> Bool { return not b }\nfn two() -> Int { return 2 }");
    let mut compiled = Program::new(&functions);
    assert_eq!(compiled.run(&functions[0], &[]), Ending::Returned(int(1)));
    assert_eq!(compiled.run(&functions[2], &[Value::Bool(true)]), Ending::Returned(Value::Bool(false)));
    assert_eq!(compiled.run(&functions[3], &[]), Ending::Returned(int(2)));
    assert!(matches!(compiled.run(&functions[1], &[int(1)]), Ending::Broken(_)));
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
    check(&function(SOURCE), &mut Program::new(&[wrong])).compiled
}

#[test]
fn a_wrong_compiler_is_caught() {
    assert_eq!(miscompiled("a > b", "a > b"), Compiled::Same { inputs: 1_000 });
    for (from, to, input, source, compiled) in [
        ("a > b", "a >= b", "a = 1, b = 1", "returns 2", "returns 0"),
        ("a - b", "a + b", "a = 2, b = 1", "returns 1", "returns 3"),
        ("b * 2", "b * 3", "a = 0, b = 1", "returns 2", "returns 3"),
        ("b * 2", "b * 2 / b", "a = 0, b = 0", "returns 0", "stops at line 5: something is divided by zero"),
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
    let result = check(&function(source), &mut Program::new(&[function(moved)])).compiled;
    assert!(matches!(result, Compiled::Different { .. }), "{result:?}");
}

/// Damage each byte of a compiled program in turn. Kavach must never crash,
/// and must never report a match for a program that behaves differently.
#[test]
fn damaged_programs_never_pass_by_accident() {
    let f = function(SOURCE);
    let good = compile(std::slice::from_ref(&f));
    let (mut refused, mut caught, mut harmless) = (0, 0, 0);
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        let mut program = Program::load(&bad);
        if program.problem().is_some() {
            refused += 1;
            continue;
        }
        let mut differs = false;
        for a in 0..12 {
            for b in 0..12 {
                let expected = Ending::Returned(run(&f, &[int(a), int(b)]).unwrap().value);
                differs |= program.run(&f, &[int(a), int(b)]) != expected;
            }
        }
        match check(&f, &mut program).compiled {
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
    match check(&f, &mut Program::new(std::slice::from_ref(&f))).compiled {
        Compiled::Same { inputs } => assert!(inputs >= 1),
        other => panic!("{other:?}"),
    }
}
