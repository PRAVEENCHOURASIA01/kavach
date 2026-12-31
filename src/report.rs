//! Shows results to a person, or as JSON to an assistant.

use crate::approval::{Approved, Status};
use crate::ast::{Function, Problem, Project};
use crate::interp::Value;
use crate::saved::MAX_ATTEMPTS;
use crate::check::{Compiled, Outcome, Results, RuleResult};
use serde_json::{Map, Value as Json, json};
use std::time::Duration;
use std::fmt::Write;

pub struct Checked {
    pub function: Function,
    pub status: Status,
    pub results: Results,
    /// How many versions have failed since it last passed.
    pub attempts: usize,
}

pub struct Report {
    pub functions: Vec<Checked>,
    /// Approved functions that have disappeared from the code.
    pub missing: Vec<(String, Approved)>,
    /// Why the lock file cannot be believed, if it cannot.
    pub lock_problem: Option<String>,
    /// The short code of the key that approved these contracts.
    pub key: Option<String>,
    pub time: Duration,
}

impl Checked {
    fn rank(&self) -> u8 {
        self.results.rank()
    }

    /// Too many attempts failed, so a person has to look.
    fn stopped(&self) -> bool {
        self.attempts >= MAX_ATTEMPTS
    }

    fn passes(&self) -> bool {
        self.rank() >= 2 && matches!(self.status, Status::Approved { .. }) && !self.stopped()
    }
}

impl Report {
    pub fn ok(&self) -> bool {
        self.lock_problem.is_none() && self.missing.is_empty() && self.functions.iter().all(Checked::passes)
    }

    pub fn text(&self, color: bool) -> String {
        let paint = |rank: u8, text: String| {
            let code = ["1;31", "33", "36", "32"][rank as usize];
            if color { format!("\x1b[{code}m{text}\x1b[0m") } else { text }
        };
        let mut out = String::new();
        let mut line = |text: String| {
            out.push_str(text.trim_end_matches(' '));
            out.push('\n');
        };
        if let Some(why) = &self.lock_problem {
            line(format!("APPROVALS NOT TRUSTED: {why}."));
            line("Nothing below counts as approved.\n".into());
        }
        for c in &self.functions {
            let f = &c.function;
            line(format!("{:<58} {}", format!("{}  {}:{}", f.name, f.file, f.pos.line), paint(c.rank(), word(c.rank()).to_uppercase())));
            match &c.status {
                Status::Approved { on } => line(format!("  contract approved on {on}")),
                Status::New => line("  contract NOT APPROVED yet; a person must run `kavach approve`".into()),
                Status::Changed { approved, now } => {
                    line("  CONTRACT CHANGED WITHOUT APPROVAL. - is approved, + is the change:".into());
                    for l in diff(approved, now) {
                        line(format!("    {l}"));
                    }
                    line("  Put the approved lines back, or ask a person to run `kavach approve`.\n".into());
                    continue;
                }
            }
            if c.stopped() {
                line(format!("  STOPPED: {MAX_ATTEMPTS} attempts failed. A person must look at it, then run `kavach approve`"));
                line("  to allow more.".into());
            } else if c.attempts > 0 {
                line(format!("  attempt {} of {MAX_ATTEMPTS} failed", c.attempts));
            }
            // One line is enough when nothing was checked for one shared reason.
            if let Some(why) = shared_reason(&c.results.rules) {
                line(format!("  {why}\n"));
                continue;
            }
            line(String::new());
            for r in &c.results.rules {
                line(format!("  {} {}", paint(r.outcome.rank(), format!("{:<12}", word(r.outcome.rank()))), r.name));
                let mut detail = |text: String| line(format!("               {text}"));
                if let Some(formula) = r.formula.as_ref().filter(|f| **f != r.name) {
                    detail(formula.clone());
                }
                match &r.outcome {
                    Outcome::Proved => {}
                    Outcome::Tested { inputs, why_not_proved } => {
                        detail(format!("{} inputs passed", thousands(*inputs)));
                        detail(format!("not proved: {why_not_proved}"));
                    }
                    Outcome::NotChecked { why } => detail(why.clone()),
                    Outcome::Failed(x) => {
                        let input: Vec<String> = x.input.iter().map(|(n, v)| format!("{n} = {v}")).collect();
                        if !input.is_empty() {
                            detail(format!("input     {}", input.join(", ")));
                        }
                        if x.returned.is_some() {
                            detail(format!("expected  {}", x.expected));
                        }
                        let place = if x.function == f.name { String::new() } else { format!(" in `{}`", x.function) };
                        detail(format!("actual    {}, at line {}{place}", x.actual, x.line));
                        if x.kavach_bug {
                            detail(KAVACH_BUG.into());
                        }
                    }
                }
            }
            let compiled = &c.results.compiled;
            // The compiled program was only run, so a match is "tested".
            let rank = compiled.rank().min(2);
            line(format!("  {} compiled program does the same as the source", paint(rank, format!("{:<12}", word(rank)))));
            let mut detail = |text: String| line(format!("               {text}"));
            match compiled {
                Compiled::Same { inputs } => detail(format!("{} input{} gave the same answer", thousands(*inputs), if *inputs == 1 { "" } else { "s" })),
                Compiled::NotCompared { why } => detail(why.clone()),
                Compiled::Different { input, interpreter, compiled } => {
                    let input: Vec<String> = input.iter().map(|(n, v)| format!("{n} = {v}")).collect();
                    if !input.is_empty() {
                        detail(format!("input     {}", input.join(", ")));
                    }
                    detail(format!("source    {interpreter}"));
                    detail(format!("compiled  {compiled}"));
                    detail(COMPILER_BUG.into());
                }
            }
            line(String::new());
        }
        for (name, approved) in &self.missing {
            line(format!("{name}: APPROVED, BUT MISSING FROM THE CODE"));
            for l in approved.contract.lines() {
                line(format!("    {l}"));
            }
            line("  Put it back, or ask a person to run `kavach approve` to remove it.\n".into());
        }
        let count = |rank: u8| self.functions.iter().filter(|c| c.rank() == rank).count();
        let total = self.functions.len();
        line(format!(
            "{total} function{}: {} proved, {} tested, {} failed, {} not checked. {:.2} s",
            if total == 1 { "" } else { "s" },
            count(3), count(2), count(0), count(1),
            self.time.as_secs_f64(),
        ));
        let unapproved = self.functions.iter().filter(|c| !matches!(c.status, Status::Approved { .. })).count();
        line(if self.ok() {
            let key = self.key.as_deref().unwrap_or("unknown");
            format!("PASS: the code satisfies the approved contracts, at the levels shown. Approval key {key}.")
        } else if unapproved > 0 {
            format!("NOT PASSED: {unapproved} contract{} without approval.", if unapproved == 1 { "" } else { "s" })
        } else {
            "NOT PASSED: see the results above.".into()
        });
        out
    }

    pub fn json(&self) -> Json {
        json!({
            "ok": self.ok(),
            "lock_problem": self.lock_problem,
            "functions": self.functions.iter().map(function_json).collect::<Vec<_>>(),
            "missing": self.missing.iter().map(|(name, a)| json!({
                "function": name,
                "approved_contract": a.contract,
                "next": "Put this function back. Only a person can remove an approved contract.",
            })).collect::<Vec<_>>(),
        })
    }

    pub fn review(&self, project: &Project) -> String {
        let mut out = String::new();
        let status = if self.ok() { "PASS" } else { "NOT PASSED" };
        let key = self.key.as_deref().unwrap_or("none");
        let _ = writeln!(out, "Kavach review · {status} · approval key {key}");
        if let Some(why) = &self.lock_problem {
            let _ = writeln!(out, "Approvals need attention: {why}");
        }
        for checked in &self.functions {
            let f = &checked.function;
            let _ = writeln!(out, "\n{} · {}:{}", f.name, f.file, f.pos.line);
            let (heading, contract) = match &checked.status {
                Status::Approved { on } => (format!("Approved {on}"), f.contract()),
                Status::New => ("Decision needed: approve this contract".into(), f.contract()),
                Status::Changed { approved, now } => {
                    let _ = writeln!(out, "Decision needed: restore or approve the contract change\n  {}", diff(approved, now).join("\n  "));
                    ("Previously approved".into(), approved.clone())
                }
            };
            let _ = writeln!(out, "  {heading}\n    {}", contract.replace('\n', "\n    "));
            let rules: Vec<_> = checked.results.rules.iter().map(|r| match &r.outcome {
                Outcome::Tested { inputs, .. } => format!("{}: tested ({inputs})", r.name),
                other => format!("{}: {}", r.name, word(other.rank())),
            }).collect();
            let compiled = match &checked.results.compiled {
                Compiled::Same { inputs } => format!("tested ({inputs})"),
                Compiled::NotCompared { why } => format!("not checked ({why})"),
                Compiled::Different { .. } => "failed (see `kavach check`)".into(),
            };
            let _ = writeln!(out, "  {}\n  Compiled program: {compiled}", rules.join(" · "));
            if checked.stopped() {
                let _ = writeln!(out, "  Decision needed: repair limit reached. A person can allow more attempts.");
            }
            if checked.rank() < 2 {
                let _ = writeln!(out, "  See `kavach check --json` for failure inputs or unchecked reasons.");
            }
            if matches!(checked.status, Status::Changed { .. }) { continue; }
            let audit = crate::solver::audit(f);
            if f.ensures.is_empty() {
                let _ = writeln!(out, "  Weak contract: no `ensures` describes the result.");
            }
            if audit.impossible {
                let _ = writeln!(out, "  Decision needed: `requires` rules admit no inputs.");
            }
            for rule in audit.always_true {
                let _ = writeln!(out, "  Weak rule: `{rule}` is always true in its contract context.");
            }
            if let Some(why) = audit.unavailable {
                let _ = writeln!(out, "  Contract audit incomplete: {why}.");
            }
            if checked.rank() >= 2 && !checked.stopped() {
                let mutations = crate::review::mutations(project, f);
                let _ = writeln!(out, "  Mutation tests caught {} of {} changes tried.", mutations.caught, mutations.tried);
                if let Some(witness) = mutations.witness {
                    let args = f.params.iter().zip(witness.input).map(|(p, v)| format!("{} = {v}", p.name)).collect::<Vec<_>>().join(", ");
                    let input = if args.is_empty() { "no arguments" } else { &args };
                    let _ = writeln!(out, "  Weak contract: line {} {}. Input {input} accepts both {} and {}.",
                        witness.line, witness.change, witness.original, witness.changed);
                }
            }
        }
        for (name, approval) in &self.missing {
            let _ = writeln!(out, "\nDecision needed: restore or remove missing `{name}`\n  {}", approval.contract.replace('\n', "\n  "));
        }
        out
    }
}

const KAVACH_BUG: &str = "Z3 called this proved, but running it failed. That is a bug in Kavach; please report it.";

const COMPILER_BUG: &str = "That is a bug in Kavach's compiler, not in this code; please report it.";

fn function_json(c: &Checked) -> Json {
    let f = &c.function;
    let (approval, next) = match &c.status {
        Status::Approved { .. } => (json!({"status": "approved"}), match c.rank() {
            _ if matches!(c.results.compiled, Compiled::Different { .. }) => format!("Tell the person. {COMPILER_BUG}"),
            0 => format!("Change only the body of `{}`. Its contract is locked.", f.name),
            1 if f.body.is_none() => format!("Write the body of `{}`. Its contract is locked.", f.name),
            1 => "Read `why` for each rule. If the contract itself is at fault, ask a person.".into(),
            _ => "Nothing to do.".into(),
        }),
        Status::New => (json!({"status": "not approved"}), "Ask a person to run `kavach approve`. You cannot approve it.".into()),
        Status::Changed { approved, now } => (
            json!({"status": "changed without approval", "approved_contract": approved, "current_contract": now}),
            "Put the approved contract back exactly, then change only the body. You cannot approve a change.".into(),
        ),
    };
    let next = if c.stopped() {
        format!("Stop. {MAX_ATTEMPTS} attempts failed. Ask a person to look, then to run `kavach approve` to allow more.")
    } else {
        next
    };
    json!({
        "function": f.name,
        "file": f.file,
        "line": f.pos.line,
        "result": word(c.rank()),
        "reused_result": c.results.cache_hit,
        "approval": approval,
        "next": next,
        "failed_attempts": c.attempts,
        "attempts_allowed": MAX_ATTEMPTS,
        "rules": c.results.rules.iter().map(rule_json).collect::<Vec<_>>(),
        "compiled_program": match &c.results.compiled {
            Compiled::Same { inputs } => json!({"result": "tested", "inputs_with_the_same_answer": inputs}),
            Compiled::NotCompared { why } => json!({"result": "not checked", "why": why}),
            Compiled::Different { input, interpreter, compiled } => {
                json!({"result": "failed", "input": input_json(input), "source": interpreter, "compiled": compiled})
            }
        },
    })
}

/// Values are text, because JSON numbers lose digits in some readers.
fn input_json(input: &[(String, Value)]) -> Json {
    Json::Object(input.iter().map(|(n, v)| (n.clone(), json!(v.to_string()))).collect())
}

fn rule_json(r: &RuleResult) -> Json {
    let mut o = Map::new();
    let mut put = |k: &str, v: Json| o.insert(k.to_string(), v);
    put("rule", json!(r.name));
    if let Some(formula) = &r.formula {
        put("formula", json!(formula));
    }
    put("result", json!(word(r.outcome.rank())));
    match &r.outcome {
        Outcome::Proved => {}
        Outcome::Tested { inputs, why_not_proved } => {
            put("inputs_passed", json!(inputs));
            put("why_not_proved", json!(why_not_proved));
        }
        Outcome::NotChecked { why } => {
            put("why", json!(why));
        }
        Outcome::Failed(x) => {
            put("input", input_json(&x.input));
            put("expected", json!(x.expected));
            put("actual", json!(x.actual));
            put("line", json!(x.line));
            put("in_function", json!(x.function));
            if x.kavach_bug {
                put("warning", json!(KAVACH_BUG));
            }
        }
    }
    Json::Object(o)
}

pub fn problems_json(problems: &[Problem]) -> Json {
    json!({ "ok": false, "problems": problems })
}

/// The name of each level, by rank.
fn word(rank: u8) -> &'static str {
    ["failed", "not checked", "tested", "proved"][rank as usize]
}

fn shared_reason(rules: &[RuleResult]) -> Option<&str> {
    let reasons: Vec<Option<&str>> = rules.iter().map(|r| if let Outcome::NotChecked { why } = &r.outcome { Some(why.as_str()) } else { None }).collect();
    reasons.iter().all(|r| *r == reasons[0]).then(|| reasons[0]).flatten()
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// Line by line: ` ` is unchanged, `-` was removed and `+` was added.
pub fn diff(old: &str, new: &str) -> Vec<String> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // common[i][j] is the most lines that a[i..] and b[j..] can share, in order.
    let mut common = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            i += 1;
            j += 1;
        } else if j == b.len() || i < a.len() && common[i + 1][j] >= common[i][j + 1] {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out
}
