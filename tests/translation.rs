//! The proof is about Kavach's translation of the code, so the translation must
//! mean the same as the code. This writes random programs, runs each one, and
//! asks Z3 what the translated program does with the same input.

mod common;
use common::random::Writer;
use common::*;
use kavach::interp::Value;
use kavach::solver::{self, Answer, Answers};

fn ask(source: &str) -> Answers {
    let f = function(source);
    solver::ask(&f.project, &f)
}

#[test]
fn translated_programs_do_the_same_as_the_real_ones() {
    let mut w = Writer::new(0x5eed_1234_5678);
    let (mut returned, mut stopped) = (0, 0);
    for _ in 0..400 {
        let body = w.body();
        let (a, b, flag) = (w.below(13) as i64 - 6, [0, 1, -1, 7, i64::MAX, i64::MIN][w.below(6) as usize], w.below(2) == 0);
        let with = |rules: &str| {
            format!("fn f(a: Int, b: Int, flag: Bool) -> Int\n  requires a == {a} and b == {b} and flag == {flag}\n{rules}{body}")
        };
        match function(&with("")).run(&[int(a), int(b), Value::Bool(flag)]) {
            Ok(r) => {
                returned += 1;
                let Value::Int(n) = r.value else { unreachable!() };
                let source = with(&format!("  ensures result == {n}\n  ensures result != {n}\n"));
                let answers = ask(&source);
                assert_eq!(answers.safe, Answer::Holds, "{source}");
                assert_eq!(answers.ensures[0], Answer::Holds, "{source}");
                assert!(matches!(answers.ensures[1], Answer::Suspect(_)), "{:?}\n{source}", answers.ensures[1]);
            }
            Err(stop) => {
                stopped += 1;
                let source = with("");
                assert!(matches!(ask(&source).safe, Answer::Suspect(_)), "{stop:?}\n{source}");
            }
        }
    }
    println!("{returned} programs returned and {stopped} stopped with an error");
    assert!(returned > 50 && stopped > 50, "both kinds must be covered: {returned}, {stopped}");
}
