//! The proof is about Kavach's translation of the code, so the translation must
//! mean the same as the code. This writes random programs, runs each one, and
//! asks Z3 what the translated program does with the same input.

mod common;
use common::random::Writer;
use common::*;
use kavach::inputs::Inputs;
use kavach::solver::{self, Answer, Answers};

fn ask(source: &str) -> Answers {
    let f = function(source);
    solver::ask(&f.project, &f)
}

/// Check programs from one seed. Returns how many returned and how many stopped.
fn compare_programs(seed: u64, count: usize) -> (usize, usize) {
    let mut w = Writer::new(seed);
    let (mut returned, mut stopped, mut undecided) = (0, 0, 0);
    for _ in 0..count {
        let (head, body) = w.function();
        let f = function(&format!("{head}{body}"));
        let skip = w.below(3000);
        let input = Inputs::new(&f, Vec::new()).nth(skip).or_else(|| Inputs::new(&f, Vec::new()).next()).unwrap();
        let is: Vec<String> = f.params.iter().zip(&input).map(|(p, v)| format!("  requires {} == {v}\n", p.name)).collect();
        let head = format!("{head}{}", is.concat());
        match f.run(&input) {
            Ok(r) => {
                returned += 1;
                let source = format!("{head}  ensures result == {0}\n  ensures result != {0}\n{body}", r.value);
                let answers = ask(&source);
                if answers.all().any(|a| matches!(a, Answer::Unknown(_))) {
                    undecided += 1;
                    continue;
                }
                assert_eq!(answers.safe, Answer::Holds, "{source}");
                assert_eq!(answers.ensures[0], Answer::Holds, "{source}");
                assert_eq!(answers.ensures[1], Answer::Suspect(input), "{source}");
            }
            Err(stop) => {
                stopped += 1;
                let source = format!("{head}{body}");
                assert_eq!(ask(&source).safe, Answer::Suspect(input), "{stop:?}\n{source}");
            }
        }
    }
    println!("{returned} programs returned, {stopped} stopped with an error, {undecided} were undecided");
    assert!(undecided * 50 <= returned, "Z3 should settle nearly all of these");
    (returned, stopped)
}

#[test]
fn translated_programs_do_the_same_as_the_real_ones() {
    let totals = std::thread::scope(|s| {
        let runs: Vec<_> = (1..=4).map(|n| s.spawn(move || compare_programs(0x5eed_1234 * n, 150))).collect();
        runs.into_iter().map(|r| r.join().unwrap()).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    });
    assert!(totals.0 > 100 && totals.1 > 100, "both kinds must be covered: {totals:?}");
}
