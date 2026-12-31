//! Decides the result of every rule.

use crate::ast::*;
#[cfg(not(target_arch = "wasm32"))]
use crate::saved::{Keys, Saved};
use crate::inputs::{Inputs, shrink, size};
use crate::interp::{Returned, Stop, StopKind, Value, fill_in, holds, observe, run};
use crate::solver::{Answer, Answers};
#[cfg(not(target_arch = "wasm32"))]
use crate::solver;
use crate::wasm::{Ending, Program};
#[cfg(not(target_arch = "wasm32"))]
use crate::wasm::{Binary, compile};
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Mutex, OnceLock};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicUsize, Ordering};

/// The built-in rule that every function has.
pub const NEVER_STOPS: &str = "never stops with an error";

/// How many inputs to try when there is no proof.
const TESTS: usize = 10_000;
/// How many to try even when there is a proof, to catch mistakes in Kavach.
const DOUBLE_CHECKS: usize = 1_000;
/// Fewer passing inputs than this is not worth calling tested.
const ENOUGH: usize = 100;
/// Give up on finding more inputs after this many in a row that `requires` rules out.
const MAX_MISSES: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    /// Z3 showed that it holds for every allowed input.
    Proved,
    /// No proof was found, but this many inputs passed.
    Tested { inputs: usize, why_not_proved: String },
    Failed(Failure),
    NotChecked { why: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub input: Vec<(String, Value)>,
    pub returned: Option<Value>,
    /// The line that returned the wrong answer, or that stopped.
    pub line: u32,
    /// The function that line is in, which may be one that was called.
    pub function: String,
    pub expected: String,
    pub actual: String,
    /// Set when Z3 said "proved" but running the code showed otherwise.
    pub kavach_bug: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleResult {
    pub name: String,
    pub formula: Option<String>,
    pub outcome: Outcome,
}

/// Whether the compiled program does the same as the interpreter. Running it is
/// a test and never a proof, so there is no "proved" here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Compiled {
    Same { inputs: usize },
    Different { input: Vec<(String, Value)>, interpreter: String, compiled: String },
    NotCompared { why: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Results {
    pub rules: Vec<RuleResult>,
    pub compiled: Compiled,
    /// How many inputs each rule passed, even when it was proved.
    pub passed: Vec<usize>,
    /// The current run reused the complete check of this function.
    #[serde(skip)]
    pub cache_hit: bool,
}

impl Results {
    /// The worst result among the rules and the compiled program.
    pub fn rank(&self) -> u8 {
        let rules = self.rules.iter().map(|r| r.outcome.rank());
        rules.chain([self.compiled.rank()]).min().expect("every function has the built-in rule")
    }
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
    let rules: Vec<_> = rules.collect();
    let passed = vec![0; rules.len()];
    Results { rules, compiled: Compiled::NotCompared { why: why.to_string() }, passed, cache_hit: false }
}

fn rules(f: &Function) -> impl Iterator<Item = (String, Option<String>)> + '_ {
    let built_in = std::iter::once((NEVER_STOPS.to_string(), None));
    built_in.chain(f.ensures.iter().map(|r| (r.name(), Some(r.expr.to_string()))))
        .chain(f.invariants().into_iter().map(|r| (format!("invariant at line {}: {}", r.expr.pos.line, r.name()), Some(r.expr.to_string()))))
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

/// Check every function, several at a time. `skip` can give a reason not to
/// check one. The results are in the same order as the functions.
#[cfg(not(target_arch = "wasm32"))]
pub fn check_all(project: &Project, skip: impl Fn(&Function) -> Option<String> + Sync, saved: &mut Saved) -> Vec<Results> {
    let binary = OnceLock::new();
    let keys = Keys::new(project, saved.tools());
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Option<Results>>> = Mutex::new(vec![None; project.functions.len()]);
    let news = Mutex::new(saved.empty_copy());
    let work = || {
        let mut program = None;
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(f) = project.functions.get(i) else { return };
            let results = match skip(f) {
                Some(why) => not_checked(f, &why),
                None => check_one(project, f, &mut program, &binary, saved, &keys, &news),
            };
            done.lock().expect("no thread panicked")[i] = Some(results);
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(project.functions.len());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work).expect("starting a thread");
        }
    });
    let mut results: Vec<Results> = done.into_inner().expect("no thread panicked").into_iter().map(|r| r.expect("every function was visited")).collect();
    *saved = news.into_inner().expect("no thread panicked");
    rely_on_called_functions(project, &mut results);
    results
}

/// Use whatever saved work still applies, and do the rest.
#[cfg(not(target_arch = "wasm32"))]
fn check_one(project: &Project, f: &Function, program: &mut Option<Program>, binary: &OnceLock<Binary>, saved: &Saved, keys: &Keys, news: &Mutex<Saved>) -> Results {
    if let Some(mut results) = saved.results(keys, f) {
        results.cache_hit = true;
        for (rule, (name, _)) in results.rules.iter_mut().zip(rules(f)) {
            rule.name = name;
        }
        news.lock().expect("no thread panicked").keep(keys, f, saved.answers(keys, f), Some(results.clone()));
        return results;
    }
    let program = program.get_or_insert_with(|| Program::load(binary.get_or_init(|| compile(project))));
    let old = saved.answers(keys, f);
    let answers = old.clone().or_else(|| f.missing_code.is_none().then(|| solver::ask(project, f)));
    let results = check_with(project, f, program, answers.as_ref());
    // Only a clean pass is worth keeping. Everything else is looked at again.
    let passed = (results.rank() >= 2).then(|| results.clone());
    news.lock().expect("no thread panicked").keep(keys, f, answers, passed);
    results
}

/// A caller is checked against the contracts of the functions it calls, so its
/// result is only as good as theirs.
pub(crate) fn rely_on_called_functions(project: &Project, results: &mut [Results]) {
    for (i, f) in project.functions.iter().enumerate() {
        if results[i].rank() == 1 && f.missing_code.is_some() {
            continue;
        }
        for name in &f.calls {
            let rank = results[project.index[name]].rank();
            if rank < 2 {
                let what = if rank == 0 { "failed" } else { "is not checked" };
                results[i] = not_checked(f, &format!("it calls `{name}`, which {what}; deal with `{name}` first"));
                break;
            }
            let Results { rules, passed, .. } = &mut results[i];
            for (r, passed) in rules.iter_mut().zip(passed) {
                if rank == 2 && r.outcome == Outcome::Proved {
                    r.outcome = Outcome::Tested { inputs: *passed, why_not_proved: format!("it relies on `{name}`, which is only tested") };
                }
            }
        }
    }
}

/// Run one input, or return `None` if `requires` rules it out.
fn try_input(project: &Project, f: &Function, input: &[Value], invariants: &[&Rule]) -> Result<Option<Tried>, Stop> {
    for r in &f.requires {
        if !holds(f, &r.expr, input, None)? {
            return Ok(None);
        }
    }
    let (ran, mut observations) = if invariants.is_empty() {
        (run(project, f, input), Default::default())
    } else {
        observe(project, f, input)
    };
    let mut seen: Vec<_> = match &ran {
        Err(stop) if stop.kind == StopKind::LoopLimit => std::iter::once(Some(Seen::Unclear(stop.clone())))
            .chain(f.ensures.iter().map(|_| None)).collect(),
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
    seen.extend(invariants.iter().map(|rule| match observations.remove(&rule.expr.pos) {
        Some(Ok(true)) => Some(Seen::Passed),
        Some(Ok(false)) => Some(Seen::Broken),
        Some(Err(stop)) => Some(Seen::Unclear(stop)),
        None => None,
    }));
    Ok(Some(Tried { ran, seen }))
}

/// Both must return the same value, or stop at the same place for the same reason.
fn same(ran: &Result<Returned, Stop>, mut compiled: impl FnMut() -> Ending) -> bool {
    // The compiled program does not look at `requires`, so it carries on past
    // a call that is not allowed. The interpreter has already reported that.
    if matches!(ran, Err(stop) if stop.kind == StopKind::NotAllowed) {
        return true;
    }
    match (ran, &compiled()) {
        (Ok(a), Ending::Returned(b)) => a.value == *b,
        (Err(a), Ending::Stopped(kind, function, pos)) => a.kind == *kind && a.function == *function && a.pos == *pos,
        _ => false,
    }
}

/// Describe the simplest input on which the two disagree.
fn difference(project: &Project, f: &Function, program: &mut Program, input: Vec<Value>) -> Compiled {
    let input = shrink(input, |candidate| {
        matches!(try_input(project, f, candidate, &[]), Ok(Some(tried)) if !same(&tried.ran, || program.run(f, candidate)))
    });
    let interpreter = match run(project, f, &input) {
        Ok(r) => Ending::Returned(r.value),
        Err(stop) => Ending::Stopped(stop.kind, stop.function, stop.pos),
    };
    Compiled::Different { interpreter: interpreter.to_string(), compiled: program.run(f, &input).to_string(), input: named(f, &input) }
}

/// Check one function on its own. `program` is the compiled form of the project.
#[cfg(not(target_arch = "wasm32"))]
pub fn check(project: &Project, f: &Function, program: &mut Program) -> Results {
    check_with(project, f, program, f.missing_code.is_none().then(|| solver::ask(project, f)).as_ref())
}

pub(crate) fn check_with(project: &Project, f: &Function, program: &mut Program, answers: Option<&Answers>) -> Results {
    if f.body.is_none() {
        return not_checked(f, "no code has been written yet");
    }
    if let Some(name) = &f.missing_code {
        return not_checked(f, &format!("it needs `{name}`, which has no code yet"));
    }
    let answers = answers.expect("asked for every function with code").clone();
    let solver_problem = answers.all().find_map(|answer| match answer {
        Answer::Trouble(why) => Some(why.clone()),
        _ => None,
    });
    if answers.impossible == Answer::Holds {
        return not_checked(f, "no input can ever satisfy `requires`, so the rules say nothing");
    }

    let invariants = f.invariants();
    let proofs: Vec<Answer> = std::iter::once(answers.safe).chain(answers.ensures)
        .chain(invariants.iter().map(|_| Answer::Unknown("loop invariants are checked on generated executions".into())))
        .collect();
    // Z3's answer about `requires` is also an allowed input, which helps when few are.
    let hints = proofs.iter().chain([&answers.requires_clear, &answers.impossible]);
    let hints = hints.filter_map(|a| if let Answer::Suspect(input) = a { Some(input.clone()) } else { None }).collect();
    let all_proved = proofs.iter().all(|a| *a == Answer::Holds);
    let wanted = if all_proved { DOUBLE_CHECKS } else { TESTS };

    let mut passed = vec![0usize; proofs.len()];
    let mut broken: Vec<Option<Vec<Value>>> = vec![None; proofs.len()];
    let mut unclear: Vec<Option<String>> = vec![None; proofs.len()];
    let mut different: Option<Vec<Value>> = None;
    let (mut allowed, mut misses, mut compared, mut examined) = (0, 0, 0, 0);
    for input in Inputs::new(f, hints) {
        misses += 1;
        if misses > MAX_MISSES {
            break;
        }
        examined += 1;
        let tried = match try_input(project, f, &input, &invariants) {
            Ok(None) => continue,
            Ok(Some(tried)) => tried,
            Err(stop) => return not_checked(f, &unclear_rule("requires", f, &input, &stop)),
        };
        allowed += 1;
        misses = 0;
        let checks_code = !matches!(&tried.ran, Err(stop) if stop.kind == StopKind::NotAllowed || stop.kind == StopKind::LoopLimit);
        if different.is_none() && program.problem().is_none() && checks_code {
            if same(&tried.ran, || program.run(f, &input)) {
                compared += 1;
            } else {
                different = Some(input.clone());
            }
        }
        let timed_out = matches!(&tried.ran, Err(stop) if stop.kind == StopKind::LoopLimit);
        for (k, seen) in tried.seen.into_iter().enumerate() {
            match seen {
                Some(Seen::Passed) => passed[k] += 1,
                Some(Seen::Broken) => {
                    if broken[k].as_ref().is_none_or(|previous| size(&input) < size(previous)) {
                        broken[k] = Some(input.clone());
                    }
                }
                Some(Seen::Unclear(stop)) if unclear[k].is_none() => {
                    let why = if timed_out && k == 0 {
                        format!("{} for {}", stop.reason, describe(f, &input))
                    } else {
                        let word = if k > f.ensures.len() { "invariant" } else { "ensures" };
                        unclear_rule(word, f, &input, &stop)
                    };
                    unclear[k] = Some(why);
                }
                _ => {}
            }
        }
        if timed_out || allowed >= wanted {
            break;
        }
    }

    let enough = Inputs::total(f).map_or(ENOUGH, |total| if total == examined { allowed.max(1) } else { total }).min(ENOUGH);
    let mut outcomes: Vec<Outcome> = Vec::new();
    for (k, proof) in proofs.iter().enumerate() {
        outcomes.push(if let Some(input) = &broken[k] {
            Outcome::Failed(failure(project, f, k, input.clone(), *proof == Answer::Holds, &invariants))
        } else if let Some(why) = &unclear[k] {
            Outcome::NotChecked { why: why.clone() }
        } else if let Some(why) = &solver_problem {
            Outcome::NotChecked { why: why.clone() }
        } else if *proof == Answer::Holds {
            Outcome::Proved
        } else if passed[k] < enough {
            Outcome::NotChecked { why: format!("{}, and only {} test inputs reached this rule", why_not(f, proof), passed[k]) }
        } else {
            Outcome::Tested { inputs: passed[k], why_not_proved: why_not(f, proof) }
        });
    }
    // `requires` must make sense for every input before anything counts as proved.
    if answers.requires_clear != Answer::Holds {
        let why = format!("it is not proved that `requires` can always be worked out: {}", why_not(f, &answers.requires_clear));
        for (k, o) in outcomes.iter_mut().enumerate() {
            if *o == Outcome::Proved {
                *o = Outcome::Tested { inputs: passed[k], why_not_proved: why.clone() };
            }
        }
    }
    depend_on_never_stopping(&mut outcomes[..=f.ensures.len()], &passed);
    let compiled = if let Some(why) = program.problem() {
        Compiled::NotCompared { why: why.to_string() }
    } else if let Some(input) = different {
        difference(project, f, program, input)
    } else if compared == 0 {
        Compiled::NotCompared { why: "no input completed a comparison within the execution limit and call preconditions".into() }
    } else {
        Compiled::Same { inputs: compared }
    };
    let rules = rules(f).zip(outcomes).map(|((name, formula), outcome)| RuleResult { name, formula, outcome }).collect();
    Results { rules, compiled, passed, cache_hit: false }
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

fn why_not(f: &Function, answer: &Answer) -> String {
    match answer {
        Answer::Holds => unreachable!("this was proved"),
        Answer::Suspect(_) => {
            let mut why = "Z3 suggested a failing input, but it did not fail when run".to_string();
            if !f.calls.is_empty() {
                let names: Vec<String> = f.calls.iter().map(|n| format!("`{n}`")).collect();
                why += &format!("; the contract of {} may say too little to prove this", names.join(" or "));
            }
            why
        }
        Answer::Unknown(why) | Answer::Trouble(why) => why.clone(),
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
fn failure(project: &Project, f: &Function, rule: usize, input: Vec<Value>, kavach_bug: bool, invariants: &[&Rule]) -> Failure {
    let still_fails = |candidate: &[Value]| {
        matches!(try_input(project, f, candidate, invariants), Ok(Some(tried)) if matches!(tried.seen[rule], Some(Seen::Broken)))
    };
    let input = shrink(input, still_fails);
    let named = named(f, &input);
    if let Some(invariant) = rule.checked_sub(f.ensures.len() + 1).and_then(|i| invariants.get(i)) {
        return Failure {
            input: named, returned: run(project, f, &input).ok().map(|returned| returned.value),
            line: invariant.expr.pos.line, function: f.name.clone(),
            expected: invariant.expr.to_string(), actual: "invariant is false at the loop header".into(), kavach_bug,
        };
    }
    match run(project, f, &input) {
        Err(Stop { pos, reason, function, .. }) => Failure {
            input: named,
            returned: None,
            line: pos.line,
            function,
            expected: "the function returns a value".into(),
            actual: format!("it stops: {reason}"),
            kavach_bug,
        },
        Ok(returned) => Failure {
            input: named,
            expected: fill_in(f, &f.ensures[rule - 1].expr, &input).to_string(),
            actual: format!("result = {}", returned.value),
            line: returned.pos.line,
            function: f.name.clone(),
            returned: Some(returned.value),
            kavach_bug,
        },
    }
}
