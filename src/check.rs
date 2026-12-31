//! Decides the result of every rule.

use crate::ast::*;
use crate::inputs::{Inputs, shrink};
use crate::interp::{Returned, Stop, Value, fill_in, holds, run};
use crate::solver::{self, Answer};
use crate::wasm::{Ending, Program};

/// The built-in rule that every function has.
pub const NEVER_STOPS: &str = "never stops with an error";

/// How many inputs to try when there is no proof.
const TESTS: usize = 10_000;
/// How many to try even when there is a proof, to catch mistakes in Kavach.
const DOUBLE_CHECKS: usize = 1_000;
/// Fewer passing inputs than this is not worth calling tested.
const ENOUGH: usize = 100;
/// How many inputs to look through for ones that satisfy `requires`.
const MAX_TRIES: usize = 200_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Z3 showed that it holds for every allowed input.
    Proved,
    /// No proof was found, but this many inputs passed.
    Tested { inputs: usize, why_not_proved: String },
    Failed(Failure),
    NotChecked { why: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub input: Vec<(String, Value)>,
    pub returned: Option<Value>,
    /// The line that returned the wrong answer, or that stopped.
    pub line: u32,
    pub expected: String,
    pub actual: String,
    /// Set when Z3 said "proved" but running the code showed otherwise.
    pub kavach_bug: bool,
}

#[derive(Clone, Debug)]
pub struct RuleResult {
    pub name: String,
    pub formula: Option<String>,
    pub outcome: Outcome,
}

/// Whether the compiled program does the same as the interpreter. Running it is
/// a test and never a proof, so there is no "proved" here.
#[derive(Clone, Debug, PartialEq)]
pub enum Compiled {
    Same { inputs: usize },
    Different { input: Vec<(String, Value)>, interpreter: String, compiled: String },
    NotCompared { why: String },
}

pub struct Results {
    pub rules: Vec<RuleResult>,
    pub compiled: Compiled,
}

impl Compiled {
    /// On the same scale as `Outcome::rank`. A match does not lower a result.
    pub fn rank(&self) -> u8 {
        match self {
            Compiled::Different { .. } => 0,
            Compiled::NotCompared { .. } => 1,
            Compiled::Same { .. } => 3,
        }
    }
}

impl Outcome {
    /// Worst first. A function is only as good as its worst rule.
    pub fn rank(&self) -> u8 {
        match self {
            Outcome::Failed(_) => 0,
            Outcome::NotChecked { .. } => 1,
            Outcome::Tested { .. } => 2,
            Outcome::Proved => 3,
        }
    }
}

/// Give every rule the same "not checked" result.
pub fn not_checked(f: &Function, why: &str) -> Results {
    let rules = rules(f).map(|(name, formula)| RuleResult { name, formula, outcome: Outcome::NotChecked { why: why.to_string() } });
    Results { rules: rules.collect(), compiled: Compiled::NotCompared { why: why.to_string() } }
}

fn rules(f: &Function) -> impl Iterator<Item = (String, Option<String>)> + '_ {
    let built_in = std::iter::once((NEVER_STOPS.to_string(), None));
    built_in.chain(f.ensures.iter().map(|r| (r.name(), Some(r.expr.to_string()))))
}

/// What one input showed about one rule.
enum Seen {
    Passed,
    Broken,
    /// The rule itself could not be worked out.
    Unclear(Stop),
}

struct Tried {
    ran: Result<Returned, Stop>,
    /// The first entry is the built-in rule, and the rest follow the order of
    /// `ensures`; they are `None` when the function stopped before returning.
    seen: Vec<Option<Seen>>,
}

/// Run one input, or return `None` if `requires` rules it out.
fn try_input(f: &Function, input: &[Value]) -> Result<Option<Tried>, Stop> {
    for r in &f.requires {
        if !holds(f, &r.expr, input, None)? {
            return Ok(None);
        }
    }
    let ran = run(f, input);
    let seen = match &ran {
        Err(_) => std::iter::once(Some(Seen::Broken)).chain(f.ensures.iter().map(|_| None)).collect(),
        Ok(returned) => {
            let seen = f.ensures.iter().map(|r| {
                Some(match holds(f, &r.expr, input, Some(&returned.value)) {
                    Ok(true) => Seen::Passed,
                    Ok(false) => Seen::Broken,
                    Err(stop) => Seen::Unclear(stop),
                })
            });
            std::iter::once(Some(Seen::Passed)).chain(seen).collect()
        }
    };
    Ok(Some(Tried { ran, seen }))
}

/// Both must return the same value, or stop at the same place for the same reason.
fn same(ran: &Result<Returned, Stop>, compiled: &Ending) -> bool {
    match (ran, compiled) {
        (Ok(a), Ending::Returned(b)) => a.value == *b,
        (Err(a), Ending::Stopped(kind, pos)) => a.kind == *kind && a.pos == *pos,
        _ => false,
    }
}

/// Describe the simplest input on which the two disagree.
fn difference(f: &Function, program: &mut Program, input: Vec<Value>) -> Compiled {
    let input = shrink(input, |candidate| {
        matches!(try_input(f, candidate), Ok(Some(tried)) if !same(&tried.ran, &program.run(f, candidate)))
    });
    let interpreter = match run(f, &input) {
        Ok(r) => Ending::Returned(r.value),
        Err(stop) => Ending::Stopped(stop.kind, stop.pos),
    };
    Compiled::Different { interpreter: interpreter.to_string(), compiled: program.run(f, &input).to_string(), input: named(f, &input) }
}

/// Check one function. `program` is the compiled form of the code it is in.
pub fn check(f: &Function, program: &mut Program) -> Results {
    if f.body.is_none() {
        return not_checked(f, "no code has been written yet");
    }
    let answers = solver::ask(f);
    if answers.impossible == Answer::Holds {
        return not_checked(f, "no input can ever satisfy `requires`, so the rules say nothing");
    }

    let proofs: Vec<Answer> = std::iter::once(answers.safe).chain(answers.ensures).collect();
    // Z3's answer about `requires` is also an allowed input, which helps when few are.
    let hints = proofs.iter().chain([&answers.requires_clear, &answers.impossible]);
    let hints = hints.filter_map(|a| if let Answer::Suspect(input) = a { Some(input.clone()) } else { None }).collect();
    let all_proved = proofs.iter().all(|a| *a == Answer::Holds);
    let wanted = if all_proved { DOUBLE_CHECKS } else { TESTS };

    let mut passed = vec![0usize; proofs.len()];
    let mut broken: Vec<Option<Vec<Value>>> = vec![None; proofs.len()];
    let mut unclear: Vec<Option<String>> = vec![None; proofs.len()];
    let mut different: Option<Vec<Value>> = None;
    let mut allowed = 0;
    for input in Inputs::new(f, hints).take(MAX_TRIES) {
        let tried = match try_input(f, &input) {
            Ok(None) => continue,
            Ok(Some(tried)) => tried,
            Err(stop) => return not_checked(f, &unclear_rule("requires", f, &input, &stop)),
        };
        allowed += 1;
        if different.is_none() && program.problem().is_none() && !same(&tried.ran, &program.run(f, &input)) {
            different = Some(input.clone());
        }
        for (k, seen) in tried.seen.into_iter().enumerate() {
            match seen {
                Some(Seen::Passed) => passed[k] += 1,
                Some(Seen::Broken) if broken[k].is_none() => broken[k] = Some(input.clone()),
                Some(Seen::Unclear(stop)) if unclear[k].is_none() => {
                    unclear[k] = Some(unclear_rule("ensures", f, &input, &stop));
                }
                _ => {}
            }
        }
        if allowed >= wanted {
            break;
        }
    }

    let enough = Inputs::total(f).unwrap_or(ENOUGH).min(ENOUGH);
    let mut outcomes: Vec<Outcome> = Vec::new();
    for (k, proof) in proofs.iter().enumerate() {
        outcomes.push(if let Some(input) = &broken[k] {
            Outcome::Failed(failure(f, k, input.clone(), *proof == Answer::Holds))
        } else if let Some(why) = &unclear[k] {
            Outcome::NotChecked { why: why.clone() }
        } else if *proof == Answer::Holds {
            Outcome::Proved
        } else if passed[k] < enough {
            Outcome::NotChecked { why: format!("{}, and only {} test inputs reached this rule", why_not(proof), passed[k]) }
        } else {
            Outcome::Tested { inputs: passed[k], why_not_proved: why_not(proof) }
        });
    }
    // `requires` must make sense for every input before anything counts as proved.
    if answers.requires_clear != Answer::Holds {
        let why = format!("it is not proved that `requires` can always be worked out: {}", why_not(&answers.requires_clear));
        for (k, o) in outcomes.iter_mut().enumerate() {
            if *o == Outcome::Proved {
                *o = Outcome::Tested { inputs: passed[k], why_not_proved: why.clone() };
            }
        }
    }
    depend_on_never_stopping(&mut outcomes, &passed);
    let compiled = if let Some(why) = program.problem() {
        Compiled::NotCompared { why: why.to_string() }
    } else if let Some(input) = different {
        difference(f, program, input)
    } else if allowed == 0 {
        Compiled::NotCompared { why: "no input was found that satisfies `requires`".into() }
    } else {
        Compiled::Same { inputs: allowed }
    };
    let rules = rules(f).zip(outcomes).map(|((name, formula), outcome)| RuleResult { name, formula, outcome }).collect();
    Results { rules, compiled }
}

/// A rule about `result` means little if the function might not return one.
fn depend_on_never_stopping(outcomes: &mut [Outcome], passed: &[usize]) {
    let (first, rest) = outcomes.split_first_mut().expect("the built-in rule is always there");
    for (o, passed) in rest.iter_mut().zip(&passed[1..]) {
        match (&*first, &*o) {
            (_, Outcome::Failed(_) | Outcome::NotChecked { .. }) | (Outcome::Proved, _) => {}
            (Outcome::Failed(_), _) => {
                *o = Outcome::NotChecked { why: "the function can stop before it returns a result; fix that first".into() };
            }
            (Outcome::NotChecked { why }, _) => *o = Outcome::NotChecked { why: why.clone() },
            (Outcome::Tested { .. }, Outcome::Proved) => {
                *o = Outcome::Tested { inputs: *passed, why_not_proved: format!("it relies on \"{NEVER_STOPS}\", which is only tested") };
            }
            (Outcome::Tested { .. }, Outcome::Tested { .. }) => {}
        }
    }
}

fn why_not(answer: &Answer) -> String {
    match answer {
        Answer::Holds => unreachable!("this was proved"),
        Answer::Suspect(_) => "Z3 suggested a failing input, but it did not fail when run".into(),
        Answer::Unknown(why) => why.clone(),
    }
}

fn named(f: &Function, input: &[Value]) -> Vec<(String, Value)> {
    f.params.iter().map(|p| p.name.clone()).zip(input.iter().cloned()).collect()
}

fn describe(f: &Function, input: &[Value]) -> String {
    let parts: Vec<String> = f.params.iter().zip(input).map(|(p, v)| format!("{} = {v}", p.name)).collect();
    parts.join(", ")
}

fn unclear_rule(word: &str, f: &Function, input: &[Value], stop: &Stop) -> String {
    format!("the rule itself cannot be worked out for {}: in `{word}`, {}", describe(f, input), stop.reason)
}

/// Shrink a failing input, then describe what went wrong.
fn failure(f: &Function, rule: usize, input: Vec<Value>, kavach_bug: bool) -> Failure {
    let still_fails = |candidate: &[Value]| {
        matches!(try_input(f, candidate), Ok(Some(tried)) if matches!(tried.seen[rule], Some(Seen::Broken)))
    };
    let input = shrink(input, still_fails);
    let named = named(f, &input);
    match run(f, &input) {
        Err(Stop { pos, reason, .. }) => Failure {
            input: named,
            returned: None,
            line: pos.line,
            expected: "the function returns a value".into(),
            actual: format!("it stops: {reason}"),
            kavach_bug,
        },
        Ok(returned) => Failure {
            input: named,
            expected: fill_in(f, &f.ensures[rule - 1].expr, &input).to_string(),
            actual: format!("result = {}", returned.value),
            line: returned.pos.line,
            returned: Some(returned.value),
            kavach_bug,
        },
    }
}
