//! Translates a function and its rules into questions for Z3.
//!
//! Every question has the form "is there an allowed input that breaks this?".
//! "No" means proved. Anything else, including silence, never means proved.

use crate::ast::*;
use crate::interp::{Value, scales};
use num_bigint::BigInt;
use num_traits::Signed;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    /// No allowed input breaks it.
    Holds,
    /// Z3 believes this input breaks it. It must be run to be sure.
    Suspect(Vec<Value>),
    /// No answer, and why.
    Unknown(String),
    /// Z3 itself failed. This says nothing about the question, so it is never saved.
    Trouble(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answers {
    /// `Holds` here means that no input at all satisfies `requires`.
    pub impossible: Answer,
    /// The rules in `requires` can always be worked out.
    pub requires_clear: Answer,
    /// The function never stops with an error.
    pub safe: Answer,
    /// One answer for each `ensures`, assuming the function did not stop.
    pub ensures: Vec<Answer>,
}

/// Z3 counts its own work, so the same question gets the same answer on a
/// fast or a slow computer. The clock is only a backstop.
const WORK_LIMIT: u32 = 20_000_000;
const TIME_LIMIT: Duration = Duration::from_secs(30);

impl Answers {
    pub fn all(&self) -> impl Iterator<Item = &Answer> {
        [&self.impossible, &self.requires_clear, &self.safe].into_iter().chain(&self.ensures)
    }
}

pub fn ask(project: &Project, f: &Function) -> Answers {
    if f.uses_text || f.calls.iter().any(|name| project.index.get(name).is_some_and(|&i| project.functions[i].uses_text)) {
        let unsupported = || Answer::Unknown("text is checked with generated inputs".into());
        return Answers { impossible: unsupported(), requires_clear: unsupported(), safe: unsupported(),
            ensures: f.ensures.iter().map(|_| unsupported()).collect() };
    }
    if f.collection_rules || f.calls.iter().any(|name| project.index.get(name).is_some_and(|&i| project.functions[i].collection_rules)) {
        let unsupported = || Answer::Unknown("this contract uses a collection rule without an SMT translation".into());
        return Answers { impossible: unsupported(), requires_clear: unsupported(), safe: unsupported(),
            ensures: f.ensures.iter().map(|_| unsupported()).collect() };
    }
    let loops = f.has_loops();
    let question = Translation::new(project, f, !loops);
    let mut z3 = Z3::start(&question.setup);
    let requires = and(&question.requires);
    let safe = and(&question.safe);
    let unsupported = || Answer::Unknown("loop proofs are unavailable; generated executions check this rule".into());
    let answers = Answers {
        requires_clear: z3.ask(f, &[], &and(&question.requires_clear)),
        impossible: z3.ask(f, &[&requires], "false"),
        safe: if loops { unsupported() } else { z3.ask(f, &[&requires], &safe) },
        ensures: if loops {
            f.ensures.iter().map(|_| unsupported()).collect()
        } else {
            question.ensures.iter().map(|rule| z3.ask(f, &[&requires, &safe], rule)).collect()
        },
    };
    if let Ok(z3) = &mut z3.0 {
        z3.stop();
    }
    answers
}

/// Is there any input that satisfies this contract's `requires`?
pub fn requires_impossible(f: &Function) -> bool {
    audit(f).impossible
}

#[derive(Default)]
pub struct Audit {
    pub impossible: bool,
    pub always_true: Vec<String>,
    pub unavailable: Option<String>,
}

/// Ask whether a rule adds any information, independent of the implementation.
pub fn audit(f: &Function) -> Audit {
    if f.uses_text || f.collection_rules {
        let always_true = f.requires.iter().chain(&f.ensures).filter(|r| matches!(r.expr.kind, ExprKind::Bool(true)))
            .map(|r| r.name()).collect();
        let impossible = f.requires.first().is_some_and(|r| matches!(r.expr.kind, ExprKind::Bool(false)));
        return Audit { impossible, always_true, unavailable: Some("solver audit unavailable for this text or collection rule".into()) };
    }
    let project = Project::default();
    let mut question = Translation::new(&project, f, false);
    let vars: Vec<_> = f.params.iter().map(|p| (p.name.clone(), p.ty.clone(), format!("in_{}", p.name))).collect();
    question.declare("candidate_result", &f.returns);
    let ensures: Vec<_> = f.ensures.iter().map(|rule| {
        let mut needs = Vec::new();
        let result = Some("candidate_result");
        let term = question.expr(&rule.expr, &Context { vars: &vars, result, code: false }, "true", &mut needs);
        needs.push(term);
        and(&needs)
    }).collect();
    let mut z3 = Z3::start(&question.setup);
    let mut audit = Audit::default();
    match z3.ask(f, &[], &and(&question.requires_clear)) {
        Answer::Holds => {}
        Answer::Suspect(_) => {
            audit.unavailable = Some("a precondition is undefined for an input".into());
            return audit;
        }
        Answer::Unknown(why) | Answer::Trouble(why) => {
            audit.unavailable = Some(why);
            return audit;
        }
    }
    let requires = and(&question.requires);
    audit.impossible = z3.ask(f, &[&requires], "false") == Answer::Holds;
    if audit.impossible { return audit; }
    for (i, rule) in f.requires.iter().enumerate() {
        let earlier = and(&question.requires[..i]);
        if z3.ask(f, &[&earlier], &question.requires[i]) == Answer::Holds {
            audit.always_true.push(format!("requires {}", rule.name()));
        }
    }
    for (rule, term) in f.ensures.iter().zip(ensures) {
        match z3.ask(f, &[&requires], &term) {
            Answer::Holds => audit.always_true.push(format!("ensures {}", rule.name())),
            Answer::Trouble(why) => { audit.unavailable = Some(why); break; }
            _ => {}
        }
    }
    audit
}

fn and(terms: &[String]) -> String {
    match terms {
        [] => "true".into(),
        [one] => one.clone(),
        many => format!("(and {})", many.join(" ")),
    }
}

// ---------------------------------------------------------------- translation

struct Translation<'a> {
    project: &'a Project,
    setup: String,
    requires: Vec<String>,
    requires_clear: Vec<String>,
    safe: Vec<String>,
    ensures: Vec<String>,
    returns: Vec<(String, String)>,
    count: usize,
}

#[derive(Clone)]
struct State {
    vars: Vec<(String, Type, String)>,
    /// When this point in the code is reached.
    reached: String,
}

/// Where an expression sits, which decides what can go wrong in it.
struct Context<'a> {
    vars: &'a [(String, Type, String)],
    result: Option<&'a str>,
    /// In code, results must fit in Int. In rules, numbers have no limit.
    code: bool,
}

impl<'a> Translation<'a> {
    fn new(project: &'a Project, f: &Function, include_body: bool) -> Self {
        let mut t = Translation {
            project,
            setup: String::new(),
            requires: Vec::new(),
            requires_clear: Vec::new(),
            safe: Vec::new(),
            ensures: Vec::new(),
            returns: Vec::new(),
            count: 0,
        };
        t.setup.push_str(
            "(define-fun quot ((a Int) (b Int)) Int (ite (>= a 0) (div a b) (- (div (- a) b))))\n\
             (define-fun left_over ((a Int) (b Int)) Int (- a (* b (quot a b))))\n\
             (define-fun away ((a Int) (b Int)) Int (+ (quot a b) (ite (= (< a 0) (< b 0)) 1 (- 1))))\n\
             (define-fun half ((a Int) (b Int)) Int (- (* 2 (abs (left_over a b))) (abs b)))\n\
             (define-fun round_down ((a Int) (b Int)) Int (quot a b))\n\
             (define-fun round_half_up ((a Int) (b Int)) Int (ite (>= (half a b) 0) (away a b) (quot a b)))\n\
             (define-fun round_half_even ((a Int) (b Int)) Int\n\
               (ite (or (> (half a b) 0) (and (= (half a b) 0) (= (mod (quot a b) 2) 1))) (away a b) (quot a b)))\n",
        );
        let mut declared = HashSet::new();
        for data in &f.used_types {
            t.declare_data(data, &mut declared);
        }
        if include_body && f.body.is_some() {
            for name in &f.calls {
                for data in &project.get(name).contract_types {
                    t.declare_data(data, &mut declared);
                }
            }
        }
        let mut vars = Vec::new();
        for p in &f.params {
            let name = format!("in_{}", p.name);
            t.declare(&name, &p.ty);
            vars.push((p.name.clone(), p.ty.clone(), name));
        }
        for rule in &f.requires {
            // A rule is only worked out when the ones before it hold.
            let earlier = and(&t.requires);
            let mut clear = Vec::new();
            let term = t.expr(&rule.expr, &Context { vars: &vars, result: None, code: false }, &earlier, &mut clear);
            t.requires.push(term);
            t.requires_clear.extend(clear);
        }
        let Some(body) = f.body.as_ref().filter(|_| include_body) else { return t };
        let after = t.block(body, State { vars: vars.clone(), reached: "true".into() });
        debug_assert!(after.is_none(), "the type checker makes every path return");
        let (_, mut result) = t.returns.pop().expect("at least one return");
        for (when, value) in std::mem::take(&mut t.returns).into_iter().rev() {
            result = format!("(ite {when} {value} {result})");
        }
        let result = t.define(&f.returns, result);
        for rule in &f.ensures {
            let mut needs = Vec::new();
            let term = t.expr(&rule.expr, &Context { vars: &vars, result: Some(&result), code: false }, "true", &mut needs);
            needs.push(term);
            t.ensures.push(and(&needs));
        }
        t
    }

    /// Give a term a name, so that using it twice does not write it out twice.
    fn define(&mut self, ty: &Type, term: String) -> String {
        self.count += 1;
        let name = format!("t{}", self.count);
        self.setup.push_str(&format!("(define-fun {name} () {} {term})\n", sort(ty)));
        name
    }

    /// Returns the state after the block, or `None` if every path returned.
    fn block(&mut self, stmts: &[Stmt], mut state: State) -> Option<State> {
        let outer = state.vars.len();
        for stmt in stmts {
            match stmt {
                Stmt::Declare { name, value, .. } => {
                    let term = self.code(value, &state);
                    let term = self.define(&value.ty, term);
                    state.vars.push((name.clone(), value.ty.clone(), term));
                }
                Stmt::Assign { name, value, .. } => {
                    let term = self.code(value, &state);
                    let slot = state.vars.iter().position(|(n, ..)| n == name).expect("checked name");
                    state.vars[slot].2 = self.define(&value.ty, term);
                }
                Stmt::Return { value, .. } => {
                    let term = self.code(value, &state);
                    self.returns.push((state.reached, term));
                    return None;
                }
                Stmt::Loop { .. } => unreachable!("functions containing loops are tested"),
                Stmt::Match { value, arms, .. } => {
                    let Type::Data(data) = &value.ty else { unreachable!("checked enum") };
                    let term = self.code(value, &state);
                    let term = self.define(&value.ty, term);
                    let mut combined = None;
                    for arm in arms {
                        let cond = self.define(&Type::Bool, format!("((_ is {}) {term})", constructor(data, arm.tag)));
                        let reached = self.define(&Type::Bool, format!("(and {} {cond})", state.reached));
                        let mut branch = State { reached, ..state.clone() };
                        let outer = branch.vars.len();
                        for (i, (name, ty)) in arm.bindings.iter().zip(&arm.types).enumerate() {
                            let field = self.define(ty, format!("({} {term})", selector(data, arm.tag, i)));
                            branch.vars.push((name.clone(), ty.clone(), field));
                        }
                        let branch = self.block(&arm.body, branch).map(|mut out| {
                            out.vars.truncate(outer);
                            out
                        });
                        combined = self.merge(&cond, branch, combined);
                    }
                    state = combined?;
                }
                Stmt::If { cond, then, otherwise, .. } => {
                    let cond = self.code(cond, &state);
                    let cond = self.define(&Type::Bool, cond);
                    let yes = self.define(&Type::Bool, format!("(and {} {cond})", state.reached));
                    let no = self.define(&Type::Bool, format!("(and {} (not {cond}))", state.reached));
                    let a = self.block(then, State { reached: yes, ..state.clone() });
                    let b = State { reached: no, ..state.clone() };
                    let b = match otherwise {
                        Some(block) => self.block(block, b),
                        None => Some(b),
                    };
                    state = self.merge(&cond, a, b)?;
                }
            }
        }
        state.vars.truncate(outer);
        Some(state)
    }

    fn merge(&mut self, cond: &str, yes: Option<State>, no: Option<State>) -> Option<State> {
        match (yes, no) {
            (None, None) => None,
            (Some(one), None) | (None, Some(one)) => Some(one),
            (Some(a), Some(b)) => {
                let mut vars = Vec::new();
                for ((name, ty, x), (_, _, y)) in a.vars.into_iter().zip(b.vars) {
                    let term = if x == y { x } else { self.define(&ty, format!("(ite {cond} {x} {y})")) };
                    vars.push((name, ty, term));
                }
                Some(State { vars, reached: self.define(&Type::Bool, format!("(or {} {})", a.reached, b.reached)) })
            }
        }
    }

    fn code(&mut self, e: &Expr, state: &State) -> String {
        let mut needs = Vec::new();
        let term = self.expr(e, &Context { vars: &state.vars, result: None, code: true }, &state.reached, &mut needs);
        self.safe.extend(needs);
        term
    }

    /// Translate an expression. Anything that must be true for it to be worked
    /// out safely is added to `needs`, on the condition that it is reached.
    fn expr(&mut self, e: &Expr, cx: &Context, reached: &str, needs: &mut Vec<String>) -> String {
        let need = |needs: &mut Vec<String>, what: String| needs.push(format!("(=> {reached} {what})"));
        match &e.kind {
            ExprKind::Int(n) => number(n),
            ExprKind::Decimal(units, _) => number(units),
            ExprKind::Widen(a) => {
                let more = e.ty.places().expect("a number") - a.ty.places().expect("a number");
                let a = self.expr(a, cx, reached, needs);
                let term = self.define(&e.ty, format!("(* {a} {})", power_of_ten(more)));
                if cx.code {
                    need(needs, fits(&term));
                }
                term
            }
            ExprKind::Round(value, places, mode) => {
                let (top, bottom, up, down) = if let ExprKind::Arith(Arith::Div, a, b) = &value.kind {
                    let (up, down) = scales(a.ty.places().expect("a number"), b.ty.places().expect("a number"), *places);
                    let a = self.expr(a, cx, reached, needs);
                    let b = self.expr(b, cx, reached, needs);
                    need(needs, format!("(not (= {b} 0))"));
                    (a, b, up, down)
                } else {
                    let (up, down) = scales(value.ty.places().expect("a number"), 0, *places);
                    (self.expr(value, cx, reached, needs), "1".into(), up, down)
                };
                let mut scale = |term: String, times: u32| if times == 0 { term } else { self.define(&Type::Int, format!("(* {term} {})", power_of_ten(times))) };
                let (top, bottom) = (scale(top, up), scale(bottom, down));
                let term = self.define(&e.ty, format!("(round_{mode} {top} {bottom})"));
                if cx.code {
                    need(needs, format!("(and {} {} {})", fits(&top), fits(&bottom), fits(&term)));
                }
                term
            }
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::List(items) => {
                let mut list = format!("(as seq.empty {})", sort(&e.ty));
                for item in items {
                    let item = self.expr(item, cx, reached, needs);
                    list = self.define(&e.ty, format!("(seq.++ {list} (seq.unit {item}))"));
                }
                list
            }
            ExprKind::Len(list) => {
                let list = self.expr(list, cx, reached, needs);
                let len = self.define(&Type::Int, format!("(seq.len {list})"));
                if cx.code { need(needs, fits(&len)); }
                len
            }
            ExprKind::Index(list, index) => {
                let list = self.expr(list, cx, reached, needs);
                let index = self.expr(index, cx, reached, needs);
                need(needs, format!("(and (<= 0 {index}) (< {index} (seq.len {list})))"));
                format!("(seq.nth {list} {index})")
            }
            ExprKind::Append(list, item) => {
                let list = self.expr(list, cx, reached, needs);
                let item = self.expr(item, cx, reached, needs);
                format!("(seq.++ {list} (seq.unit {item}))")
            }
            ExprKind::Across { .. } => unreachable!("collection rules use generated testing"),
            ExprKind::Text(_) => unreachable!("text is tested"),
            ExprKind::MakeRecord(_, fields) => {
                let Type::Data(data) = &e.ty else { unreachable!("checked record") };
                let args = fields.iter().map(|(_, value)| self.expr(value, cx, reached, needs)).collect::<Vec<_>>();
                application(&constructor(data, 0), &args)
            }
            ExprKind::MakeVariant(_, _, fields, tag) => {
                let Type::Data(data) = &e.ty else { unreachable!("checked enum") };
                let args = fields.iter().map(|value| self.expr(value, cx, reached, needs)).collect::<Vec<_>>();
                application(&constructor(data, *tag), &args)
            }
            ExprKind::Field(record, _, index) => {
                let Type::Data(data) = &record.ty else { unreachable!("checked record") };
                let record = self.expr(record, cx, reached, needs);
                format!("({} {record})", selector(data, 0, *index))
            }
            ExprKind::Name(name) => cx.vars.iter().find(|(n, ..)| n == name).expect("checked name").2.clone(),
            ExprKind::Result => cx.result.expect("`result` is only used in `ensures`").to_string(),
            ExprKind::Not(a) => format!("(not {})", self.expr(a, cx, reached, needs)),
            ExprKind::Neg(a) => {
                let a = self.expr(a, cx, reached, needs);
                let term = self.define(&e.ty, format!("(- {a})"));
                if cx.code {
                    need(needs, fits(&term));
                }
                term
            }
            ExprKind::Arith(op, a, b) => {
                let a = self.expr(a, cx, reached, needs);
                let b = self.expr(b, cx, reached, needs);
                if matches!(op, Arith::Div | Arith::Rem) {
                    need(needs, format!("(not (= {b} 0))"));
                }
                let name = match op {
                    Arith::Add => "+",
                    Arith::Sub => "-",
                    Arith::Mul => "*",
                    Arith::Div => "quot",
                    Arith::Rem => "left_over",
                };
                let term = self.define(&Type::Int, format!("({name} {a} {b})"));
                if cx.code {
                    need(needs, fits(&term));
                }
                term
            }
            ExprKind::Compare(first, rest) => {
                let mut left = self.expr(first, cx, reached, needs);
                let mut links = Vec::new();
                for (op, right) in rest {
                    let right = self.expr(right, cx, reached, needs);
                    links.push(match op {
                        Cmp::Eq => format!("(= {left} {right})"),
                        Cmp::Ne => format!("(not (= {left} {right}))"),
                        other => format!("({other} {left} {right})"),
                    });
                    left = right;
                }
                and(&links)
            }
            // The right side is only worked out when the left does not decide.
            ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b) => {
                let a = self.expr(a, cx, reached, needs);
                let a = self.define(&Type::Bool, a);
                let (name, goes_on) = match e.kind {
                    ExprKind::And(..) => ("and", a.clone()),
                    ExprKind::Or(..) => ("or", format!("(not {a})")),
                    _ => ("=>", a.clone()),
                };
                let b = self.expr(b, cx, &format!("(and {reached} {goes_on})"), needs);
                format!("({name} {a} {b})")
            }
            ExprKind::Call(name, args) => {
                let args = args.iter().map(|a| self.expr(a, cx, reached, needs)).collect();
                self.call(name, args, reached, needs)
            }
        }
    }

    /// A call is known only by the called function's contract: its `requires`
    /// must hold here, and in return its `ensures` can be relied on.
    fn call(&mut self, name: &str, args: Vec<String>, reached: &str, needs: &mut Vec<String>) -> String {
        let f = self.project.get(name);
        let vars: Vec<_> = f.params.iter().zip(args).map(|(p, a)| (p.name.clone(), p.ty.clone(), self.define(&p.ty, a))).collect();
        let mut allowed = reached.to_string();
        for rule in &f.requires {
            let term = self.expr(&rule.expr, &Context { vars: &vars, result: None, code: false }, &allowed, needs);
            let term = self.define(&Type::Bool, term);
            needs.push(format!("(=> {allowed} {term})"));
            allowed = format!("(and {allowed} {term})");
        }
        let result = self.unknown(&f.returns);
        for rule in &f.ensures {
            let cx = Context { vars: &vars, result: Some(&result), code: false };
            // The called function is checked on its own, so its rules are known to make sense.
            let term = self.expr(&rule.expr, &cx, &allowed, &mut Vec::new());
            self.setup.push_str(&format!("(assert (=> {allowed} {term}))\n"));
        }
        result
    }

    /// Some value of this type that nothing else is known about.
    fn unknown(&mut self, ty: &Type) -> String {
        self.count += 1;
        let name = format!("u{}", self.count);
        self.declare(&name, ty);
        name
    }

    fn declare(&mut self, name: &str, ty: &Type) {
        self.setup.push_str(&format!("(declare-const {name} {})\n", sort(ty)));
        if ty.places().is_some() {
            self.setup.push_str(&format!("(assert {})\n", fits(name)));
        }
    }

    fn declare_data(&mut self, data: &DataType, declared: &mut HashSet<String>) {
        fn dependency(ty: &Type) -> Option<&DataType> {
            match ty {
                Type::List(element) => dependency(element),
                Type::Data(data) => Some(data),
                _ => None,
            }
        }
        if !declared.insert(data.name.clone()) { return; }
        for field in data.dependencies().filter_map(dependency) {
            self.declare_data(field, declared);
        }
        let ctor = |tag, fields: &[Param]| {
            let mut out = constructor(data, tag);
            for (i, field) in fields.iter().enumerate() {
                out.push_str(&format!(" ({} {})", selector(data, tag, i), sort(&field.ty)));
            }
            format!("({out})")
        };
        let constructors = match &data.kind {
            DataKind::Struct(fields) => ctor(0, fields),
            DataKind::Enum(variants) => variants.iter().enumerate().map(|(tag, v)| ctor(tag, &v.fields)).collect::<Vec<_>>().join(" "),
        };
        self.setup.push_str(&format!("(declare-datatype d_{} ({constructors}))\n", data.name));
    }
}

fn constructor(data: &DataType, tag: usize) -> String { format!("ctor_{}_{tag}", data.name) }
fn selector(data: &DataType, tag: usize, index: usize) -> String { format!("field_{}_{tag}_{index}", data.name) }

fn application(name: &str, args: &[String]) -> String {
    if args.is_empty() { name.into() } else { format!("({name} {})", args.join(" ")) }
}

/// The name of a type in Z3. A decimal is the whole number of its units.
fn sort(ty: &Type) -> String {
    match ty {
        Type::Int | Type::Decimal(_) => "Int".into(),
        Type::Bool => "Bool".into(),
        Type::List(element) => format!("(Seq {})", sort(element)),
        Type::Data(data) => format!("d_{}", data.name),
        Type::Named(_) => unreachable!("resolved type"),
        Type::Text => unreachable!("text is tested"),
    }
}

fn number(n: &BigInt) -> String {
    if n.is_negative() { format!("(- {})", n.magnitude()) } else { n.to_string() }
}

fn fits(term: &str) -> String {
    format!("(<= {} {term} {})", number(&i64::MIN.into()), number(&i64::MAX.into()))
}

// -------------------------------------------------------------------- process

/// A running Z3, or the reason there is none.
struct Z3(Result<Process, String>);

struct Process {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    time_limit: Duration,
}

impl Z3 {
    fn start(setup: &str) -> Z3 {
        Z3(Process::start(Command::new("z3").args(["-in", "-smt2"]), TIME_LIMIT).and_then(|mut p| {
            p.tell(&format!("(set-option :rlimit {WORK_LIMIT})\n{setup}"))?;
            Ok(p)
        }))
    }

    /// Given the facts, can the goal be false?
    fn ask(&mut self, f: &Function, facts: &[&str], goal: &str) -> Answer {
        let answer = match &mut self.0 {
            Err(why) if why == "Z3 is not installed" => return Answer::Unknown(why.clone()),
            Err(why) => return Answer::Trouble(why.clone()),
            Ok(z3) => z3.ask(f, facts, goal),
        };
        answer.unwrap_or_else(|why| {
            // After a crash or a timeout, nothing more can be asked.
            self.0 = Err(why.clone());
            Answer::Trouble(why)
        })
    }
}

impl Process {
    fn start(command: &mut Command, time_limit: Duration) -> Result<Process, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => "Z3 is not installed".to_string(),
                _ => format!("Z3 could not start: {e}"),
            })?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Process { child, stdin, lines, time_limit })
    }

    /// Send commands that Z3 should accept without a word.
    fn tell(&mut self, commands: &str) -> Result<(), String> {
        self.send(commands, false).map(|_| ())
    }

    /// Send a question and collect everything Z3 says back.
    fn hear(&mut self, commands: &str) -> Result<String, String> {
        self.send(commands, true)
    }

    fn send(&mut self, commands: &str, reply_expected: bool) -> Result<String, String> {
        const END: &str = "kavach-end-of-reply";
        writeln!(self.stdin, "{commands}\n(echo \"{END}\")")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "Z3 crashed".to_string())?;
        let deadline = Instant::now() + self.time_limit;
        let mut reply = Vec::new();
        loop {
            match self.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(line) if line == END => return Ok(reply.join("\n")),
                Ok(line) if reply_expected => reply.push(line),
                Ok(line) => {
                    self.stop();
                    return Err(format!("Z3 gave an unexpected reply: {line}"));
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.stop();
                    return Err(format!("Z3 gave no answer within {} seconds", self.time_limit.as_secs_f32()));
                }
                Err(RecvTimeoutError::Disconnected) => return Err("Z3 crashed".into()),
            }
        }
    }

    fn ask(&mut self, f: &Function, facts: &[&str], goal: &str) -> Result<Answer, String> {
        let facts: String = facts.iter().map(|t| format!("(assert {t})\n")).collect();
        self.tell(&format!("(push)\n{facts}(assert (not {goal}))"))?;
        let reply = self.hear("(check-sat)")?;
        let answer = match reply.as_str() {
            "unsat" => Answer::Holds,
            "sat" if f.params.is_empty() => Answer::Suspect(Vec::new()),
            "sat" if f.params.iter().any(|p| matches!(p.ty, Type::List(_) | Type::Data(_))) => {
                Answer::Unknown("Z3 found a possible counterexample containing a structured value; searching for a concrete input".into())
            }
            "sat" => {
                let names: Vec<String> = f.params.iter().map(|p| format!("in_{}", p.name)).collect();
                let model = self.hear(&format!("(get-value ({}))", names.join(" ")))?;
                match read_model(&model, f) {
                    Some(input) => Answer::Suspect(input),
                    None => Answer::Trouble(format!("Z3 gave a reply Kavach could not read: {model}")),
                }
            }
            "unknown" => Answer::Unknown("Z3 could not decide within its work limit".into()),
            other => Answer::Trouble(format!("Z3 gave an unexpected reply: {other}")),
        };
        self.tell("(pop)")?;
        Ok(answer)
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Process {
    fn drop(&mut self) { self.stop(); }
}

/// Read `((in_a 5) (in_b (- 3)))` in the order of the function's inputs.
fn read_model(text: &str, f: &Function) -> Option<Vec<Value>> {
    let spaced = text.replace('(', " ").replace(')', " ");
    let mut words = spaced.split_whitespace().peekable();
    let mut input = Vec::new();
    for p in &f.params {
        if words.next()? != format!("in_{}", p.name) {
            return None;
        }
        let mut word = words.next()?;
        let negative = word == "-";
        if negative {
            word = words.next()?;
        }
        input.push(match p.ty {
            Type::Bool => Value::Bool(word.parse().ok()?),
            Type::Int | Type::Decimal(_) => {
                let n: BigInt = word.parse().ok()?;
                Value::number(if negative { -n } else { n }, p.ty.places().expect("a number"))
            }
            Type::List(_) | Type::Data(_) | Type::Named(_) | Type::Text => return None,
        });
    }
    words.next().is_none().then_some(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cat` only repeats what it is told, and `sleep` stays silent. Both must
    /// end as an error, never as an answer.
    #[test]
    fn silence_and_nonsense_are_errors() {
        let limit = Duration::from_millis(200);
        let mut echo = Process::start(&mut Command::new("cat"), limit).unwrap();
        assert!(echo.tell("(push)").unwrap_err().contains("unexpected reply: (push)"));
        let mut silent = Process::start(Command::new("sleep").arg("5"), limit).unwrap();
        assert!(silent.hear("(check-sat)").unwrap_err().contains("no answer within"));
    }
}
