//! The reference interpreter. This is the definition of what a program means,
//! so it is written to be obvious, not fast.

use crate::ast::*;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Value {
    Int(BigInt),
    /// 1.50 is 150 units with 2 places.
    Decimal(BigInt, u32),
    Bool(bool),
    Text(String),
    List(Vec<Value>),
    Record { name: String, fields: Vec<(String, Value)> },
    Variant { name: String, variant: String, tag: usize, fields: Vec<Value> },
}

impl Value {
    /// The number this many units stand for, when each unit is the last of `places` digits.
    pub fn number(units: BigInt, places: u32) -> Value {
        if places == 0 { Value::Int(units) } else { Value::Decimal(units, places) }
    }

    pub fn units(&self) -> Option<&BigInt> {
        match self {
            Value::Int(units) | Value::Decimal(units, _) => Some(units),
            _ => None,
        }
    }

    /// Whether every number in this value can be stored.
    pub fn fits(&self) -> bool {
        match self {
            Value::List(items) => items.iter().all(Value::fits),
            Value::Record { fields, .. } => fields.iter().all(|(_, item)| item.fits()),
            Value::Variant { fields, .. } => fields.iter().all(Value::fits),
            _ => self.units().is_none_or(|n| n.to_i64().is_some()),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Decimal(units, places) => f.write_str(&show_decimal(units, *places)),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Text(text) => f.write_str(&quoted(text)),
            Value::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 { f.write_str(", ")?; }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Value::Record { name, fields } => {
                write!(f, "{name} {{ ")?;
                for (i, (name, value)) in fields.iter().enumerate() {
                    if i > 0 { f.write_str(", ")?; }
                    write!(f, "{name}: {value}")?;
                }
                f.write_str(" }")
            }
            Value::Variant { name, variant, fields, .. } => {
                write!(f, "{name}.{variant}")?;
                if !fields.is_empty() {
                    f.write_str("(")?;
                    for (i, value) in fields.iter().enumerate() {
                        if i > 0 { f.write_str(", ")?; }
                        write!(f, "{value}")?;
                    }
                    f.write_str(")")?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    Overflow,
    DivideByZero,
    /// A call with inputs that the called function's `requires` rules out.
    NotAllowed,
    LoopLimit,
    OutOfRange,
}

impl fmt::Display for StopKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StopKind::Overflow => "a number is too big or too small to store",
            StopKind::DivideByZero => "something is divided by zero",
            StopKind::NotAllowed => "a function is called with inputs that its `requires` rules out",
            StopKind::LoopLimit => "execution reached the loop iteration limit",
            StopKind::OutOfRange => "an index is out of range",
        })
    }
}

/// The program stopped with an error instead of returning.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub kind: StopKind,
    /// The function it stopped in, which may be one that was called.
    pub function: String,
    pub pos: Pos,
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct Returned {
    pub value: Value,
    pub pos: Pos,
}

/// Run a function. The caller must have type-checked it and supplied a body.
pub fn run(project: &Project, f: &Function, args: &[Value]) -> Result<Returned, Stop> {
    run_inner(project, f, args, &Cell::new(LOOP_LIMIT), None)
}

pub type Observations = BTreeMap<Pos, Result<bool, Stop>>;

pub fn observe(project: &Project, f: &Function, args: &[Value]) -> (Result<Returned, Stop>, Observations) {
    let mut observations = BTreeMap::new();
    let ran = run_inner(project, f, args, &Cell::new(LOOP_LIMIT), Some(&mut observations));
    (ran, observations)
}

fn run_inner(
    project: &Project, f: &Function, args: &[Value], budget: &Cell<i32>, observations: Option<&mut Observations>,
) -> Result<Returned, Stop> {
    let mut env = Env { project: Some(project), budget: Some(budget), observations, ..Env::new(f, args, None, false) };
    let body = f.body.as_ref().expect("only functions with code are run");
    Ok(env.block(body)?.expect("the type checker makes every path return"))
}

/// Work out whether a rule holds. Numbers in rules have no size limit, so the
/// only way this can stop is a division by zero in the rule itself.
pub fn holds(f: &Function, rule: &Expr, args: &[Value], result: Option<&Value>) -> Result<bool, Stop> {
    match Env::new(f, args, result, true).eval(rule)? {
        Value::Bool(b) => Ok(b),
        _ => unreachable!("the type checker makes every rule Bool"),
    }
}

/// Rewrite a rule with everything filled in except `result`, so a report can
/// say `result <= 5` instead of `result <= in_stock - reserved`.
pub fn fill_in(f: &Function, rule: &Expr, args: &[Value]) -> Expr {
    fn mentions_result(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Result => true,
            ExprKind::Int(_) | ExprKind::Decimal(..) | ExprKind::Bool(_) | ExprKind::Text(_) | ExprKind::Name(_) | ExprKind::Call(..) => false,
            ExprKind::Neg(a) | ExprKind::Not(a) | ExprKind::Round(a, ..) | ExprKind::Widen(a) => mentions_result(a),
            ExprKind::Arith(_, a, b) | ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b) => {
                mentions_result(a) || mentions_result(b)
            }
            ExprKind::Compare(a, rest) => mentions_result(a) || rest.iter().any(|(_, e)| mentions_result(e)),
            ExprKind::List(items) => items.iter().any(mentions_result),
            ExprKind::MakeRecord(_, fields) => fields.iter().any(|(_, value)| mentions_result(value)),
            ExprKind::MakeVariant(_, _, fields, _) => fields.iter().any(mentions_result),
            ExprKind::Len(list) | ExprKind::Field(list, ..) => mentions_result(list),
            ExprKind::Index(list, item) | ExprKind::Append(list, item) | ExprKind::Across { list, body: item, .. } => {
                mentions_result(list) || mentions_result(item)
            }
        }
    }
    fn go(env: &mut Env, e: &Expr) -> Expr {
        let make = |kind| Expr::new(kind, e.pos);
        if !mentions_result(e) {
            return match env.eval(e) {
                Ok(Value::Int(n)) => make(ExprKind::Int(n)),
                Ok(Value::Decimal(units, places)) => make(ExprKind::Decimal(units, places)),
                Ok(Value::Bool(b)) => make(ExprKind::Bool(b)),
                Ok(Value::Text(text)) => make(ExprKind::Text(text)),
                Ok(Value::List(_) | Value::Record { .. } | Value::Variant { .. }) | Err(_) => e.clone(),
            };
        }
        let mut sub = |e: &Expr| Box::new(go(env, e));
        let known = |e: &Expr| if let ExprKind::Bool(b) = e.kind { Some(b) } else { None };
        match &e.kind {
            ExprKind::Neg(a) => make(ExprKind::Neg(sub(a))),
            ExprKind::Not(a) => make(ExprKind::Not(sub(a))),
            ExprKind::Widen(a) => make(ExprKind::Widen(sub(a))),
            ExprKind::Round(a, places, mode) => make(ExprKind::Round(sub(a), *places, *mode)),
            ExprKind::Arith(op, a, b) => make(ExprKind::Arith(*op, sub(a), sub(b))),
            ExprKind::Compare(a, rest) => {
                make(ExprKind::Compare(sub(a), rest.iter().map(|(op, e)| (*op, *sub(e))).collect()))
            }
            // Drop the parts that no longer matter: `true and X` is just `X`.
            ExprKind::And(a, b) => match (sub(a), sub(b)) {
                (a, b) if known(&a) == Some(true) => *b,
                (a, b) if known(&b) == Some(true) => *a,
                (a, b) => make(ExprKind::And(a, b)),
            },
            ExprKind::Or(a, b) => match (sub(a), sub(b)) {
                (a, b) if known(&a) == Some(false) => *b,
                (a, b) if known(&b) == Some(false) => *a,
                (a, b) => make(ExprKind::Or(a, b)),
            },
            ExprKind::Implies(a, b) => match (sub(a), sub(b)) {
                (a, b) if known(&a) == Some(true) => *b,
                (a, b) => make(ExprKind::Implies(a, b)),
            },
            _ => e.clone(),
        }
    }
    go(&mut Env::new(f, args, None, true), rule)
}

struct Env<'a> {
    f: &'a Function,
    /// Only code can call functions; rules cannot.
    project: Option<&'a Project>,
    vars: Vec<(Cow<'a, str>, Value)>,
    result: Option<&'a Value>,
    /// Inside a rule, numbers have no size limit.
    unlimited: bool,
    budget: Option<&'a Cell<i32>>,
    observations: Option<&'a mut Observations>,
}

impl<'a> Env<'a> {
    fn new(f: &'a Function, args: &[Value], result: Option<&'a Value>, unlimited: bool) -> Self {
        assert_eq!(f.params.len(), args.len());
        let vars = f.params.iter().map(|p| Cow::Borrowed(p.name.as_str())).zip(args.iter().cloned()).collect();
        Env { f, project: None, vars, result, unlimited, budget: None, observations: None }
    }

    fn block(&mut self, stmts: &'a [Stmt]) -> Result<Option<Returned>, Stop> {
        let outer = self.vars.len();
        for stmt in stmts {
            match stmt {
                Stmt::Declare { name, value, .. } => {
                    let value = self.eval(value)?;
                    self.vars.push((Cow::Borrowed(name), value));
                }
                Stmt::Assign { name, value, .. } => {
                    let value = self.eval(value)?;
                    let slot = self.vars.iter_mut().find(|(n, _)| n.as_ref() == name);
                    slot.expect("checked name").1 = value;
                }
                Stmt::If { cond, then, otherwise, .. } => {
                    let returned = if self.truth(cond)? {
                        self.block(then)?
                    } else if let Some(block) = otherwise {
                        self.block(block)?
                    } else {
                        None
                    };
                    if returned.is_some() {
                        return Ok(returned);
                    }
                }
                Stmt::Loop { range, invariants, body, pos } => {
                    if let Some(returned) = self.run_loop(range, invariants, body, *pos)? {
                        return Ok(Some(returned));
                    }
                }
                Stmt::Match { value, arms, .. } => {
                    let Value::Variant { tag, fields, .. } = self.eval(value)? else { unreachable!("match needs an enum") };
                    let arm = arms.iter().find(|arm| arm.tag == tag).expect("match is exhaustive");
                    let outer = self.vars.len();
                    self.vars.extend(arm.bindings.iter().map(|name| Cow::Borrowed(name.as_str())).zip(fields));
                    let returned = self.block(&arm.body)?;
                    self.vars.truncate(outer);
                    if returned.is_some() { return Ok(returned); }
                }
                Stmt::Return { value, pos } => return Ok(Some(Returned { value: self.eval(value)?, pos: *pos })),
            }
        }
        self.vars.truncate(outer);
        Ok(None)
    }

    fn run_loop(
        &mut self, range: &'a LoopRange, invariants: &'a [Rule], body: &'a [Stmt], pos: Pos,
    ) -> Result<Option<Returned>, Stop> {
        let outer = self.vars.len();
        let end = match range {
            LoopRange::For { name, start, end } => {
                let start = self.eval(start)?;
                let end = self.units(end)?;
                self.vars.push((Cow::Borrowed(name), start));
                Some(end)
            }
            LoopRange::While(_) => None,
        };
        loop {
            self.observe_invariants(invariants);
            let enters = match range {
                LoopRange::For { .. } => self.vars[outer].1.units() < end.as_ref(),
                LoopRange::While(cond) => self.truth(cond)?,
            };
            if !enters {
                self.vars.truncate(outer);
                return Ok(None);
            }
            let budget = self.budget.expect("code has an execution budget");
            if budget.get() == 0 {
                return Err(Stop { kind: StopKind::LoopLimit, function: self.f.name.clone(), pos,
                    reason: format!("execution reached the limit of {LOOP_LIMIT} loop iterations") });
            }
            budget.set(budget.get() - 1);
            if let Some(returned) = self.block(body)? {
                return Ok(Some(returned));
            }
            if end.is_some() {
                // The counter was strictly below an Int bound, so advancing it fits.
                let next = self.vars[outer].1.units().expect("an Int counter") + 1;
                self.vars[outer].1 = Value::Int(next);
            }
        }
    }

    fn observe_invariants(&mut self, invariants: &[Rule]) {
        if self.observations.is_none() {
            return;
        }
        for rule in invariants {
            let pos = rule.expr.pos;
            if self.observations.as_ref().and_then(|seen| seen.get(&pos)).is_some_and(|r| !matches!(r, Ok(true))) {
                continue;
            }
            self.unlimited = true;
            let holds = self.truth(&rule.expr);
            self.unlimited = false;
            self.observations.as_mut().expect("enabled").insert(pos, holds);
        }
    }

    fn truth(&mut self, e: &Expr) -> Result<bool, Stop> {
        match self.eval(e)? {
            Value::Bool(b) => Ok(b),
            _ => unreachable!("checked type"),
        }
    }

    /// The value of a number, in units of its last digit.
    fn units(&mut self, e: &Expr) -> Result<BigInt, Stop> {
        match self.eval(e)? {
            Value::Int(n) | Value::Decimal(n, _) => Ok(n),
            _ => unreachable!("checked type"),
        }
    }

    fn list(&mut self, e: &Expr) -> Result<Vec<Value>, Stop> {
        match self.eval(e)? {
            Value::List(items) => Ok(items),
            _ => unreachable!("checked list type"),
        }
    }

    fn across(&mut self, kind: Across, name: &str, list: &Expr, body: &Expr) -> Result<Value, Stop> {
        let items = self.list(list)?;
        let mut sum = BigInt::zero();
        for item in items {
            self.vars.push((Cow::Owned(name.to_owned()), item));
            let value = self.eval(body);
            self.vars.pop();
            let value = value?;
            match kind {
                Across::All if value == Value::Bool(false) => return Ok(Value::Bool(false)),
                Across::Any if value == Value::Bool(true) => return Ok(Value::Bool(true)),
                Across::Sum => sum += value.units().expect("sum of numbers"),
                _ => {}
            }
        }
        Ok(match kind {
            Across::All => Value::Bool(true),
            Across::Any => Value::Bool(false),
            Across::Sum => Value::number(sum, body.ty.places().expect("a number")),
        })
    }

    /// The result of a calculation, or a stop if it cannot be stored.
    fn fits(&self, units: BigInt, e: &Expr) -> Result<Value, Stop> {
        let places = e.ty.places().expect("a number");
        let value = Value::number(units, places);
        if self.unlimited || value.fits() {
            return Ok(value);
        }
        let limit = if value.units().is_some_and(|n| n.is_positive()) { "too big" } else { "too small" };
        self.stop(StopKind::Overflow, e, format!("`{e}` is {value}, which is {limit} for {}", e.ty))
    }

    /// `round(a / b, ...)` divides exactly and rounds once. Both sides are first
    /// scaled to whole numbers, which must be small enough to store.
    fn round(&mut self, value: &Expr, places: u32, mode: Rounding, e: &Expr) -> Result<Value, Stop> {
        let (top, bottom) = if let ExprKind::Arith(Arith::Div, a, b) = &value.kind {
            let (top, bottom) = (self.units(a)?, self.units(b)?);
            if bottom.is_zero() {
                return self.stop(StopKind::DivideByZero, value, format!("`{value}` divides by zero"));
            }
            let (up, down) = scales(a.ty.places().expect("a number"), b.ty.places().expect("a number"), places);
            (top * power_of_ten(up), bottom * power_of_ten(down))
        } else {
            let (up, down) = scales(value.ty.places().expect("a number"), 0, places);
            (self.units(value)? * power_of_ten(up), power_of_ten(down))
        };
        if !self.unlimited && (top.to_i64().is_none() || bottom.to_i64().is_none()) {
            return self.stop(StopKind::Overflow, e, format!("a step inside `{e}` is too big to store"));
        }
        self.fits(divide(&top, &bottom, mode), e)
    }

    fn stop<T>(&self, kind: StopKind, e: &Expr, reason: String) -> Result<T, Stop> {
        Err(Stop { kind, function: self.f.name.clone(), pos: e.pos, reason })
    }

    fn call(&mut self, name: &str, args: &[Expr], e: &Expr) -> Result<Value, Stop> {
        let project = self.project.expect("only code can call functions");
        let f = project.get(name);
        let args = args.iter().map(|a| self.eval(a)).collect::<Result<Vec<_>, _>>()?;
        for r in &f.requires {
            if !matches!(holds(f, &r.expr, &args, None), Ok(true)) {
                let got: Vec<String> = f.params.iter().zip(&args).map(|(p, v)| format!("{} = {v}", p.name)).collect();
                return self.stop(StopKind::NotAllowed, e, format!("`{e}` is not allowed, because `{name}` requires {} and gets {}", r.expr, got.join(", ")));
            }
        }
        Ok(run_inner(project, f, &args, self.budget.expect("code has an execution budget"), None)?.value)
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, Stop> {
        Ok(match &e.kind {
            ExprKind::Int(n) => Value::Int(n.clone()),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Text(text) => Value::Text(text.clone()),
            ExprKind::List(items) => Value::List(items.iter().map(|item| self.eval(item)).collect::<Result<_, _>>()?),
            ExprKind::MakeRecord(name, fields) => Value::Record { name: name.clone(),
                fields: fields.iter().map(|(name, value)| Ok((name.clone(), self.eval(value)?))).collect::<Result<_, Stop>>()? },
            ExprKind::MakeVariant(name, variant, fields, tag) => Value::Variant { name: name.clone(), variant: variant.clone(), tag: *tag,
                fields: fields.iter().map(|value| self.eval(value)).collect::<Result<_, _>>()? },
            ExprKind::Field(record, _, index) => {
                let Value::Record { fields, .. } = self.eval(record)? else { unreachable!("checked struct") };
                fields.into_iter().nth(*index).expect("checked field").1
            }
            ExprKind::Len(list) => {
                let len = match self.eval(list)? {
                    Value::List(items) => items.len(),
                    Value::Text(text) => text.chars().count(),
                    _ => unreachable!("checked length operand"),
                };
                Value::Int(len.into())
            }
            ExprKind::Index(list, index) => {
                let items = self.eval(list)?;
                let index = self.units(index)?;
                let index_value = index.to_usize();
                let (value, len) = match items {
                    Value::List(items) => (index_value.and_then(|i| items.get(i).cloned()), items.len()),
                    Value::Text(text) => (index_value.and_then(|i| text.chars().nth(i)).map(|c| Value::Text(c.to_string())), text.chars().count()),
                    _ => unreachable!("checked index operand"),
                };
                match value {
                    Some(item) => item,
                    None => return self.stop(StopKind::OutOfRange, e, format!("index {index} is out of range for a value of length {len}")),
                }
            }
            ExprKind::Append(list, item) => {
                let mut items = self.list(list)?;
                items.push(self.eval(item)?);
                Value::List(items)
            }
            ExprKind::Across { kind, name, list, body } => self.across(*kind, name, list, body)?,
            ExprKind::Name(name) => {
                self.vars.iter().find(|(n, _)| n.as_ref() == name).expect("checked name").1.clone()
            }
            ExprKind::Result => self.result.expect("`result` is only used in `ensures`").clone(),
            ExprKind::Neg(a) => {
                let n = -self.units(a)?;
                self.fits(n, e)?
            }
            ExprKind::Decimal(units, places) => Value::Decimal(units.clone(), *places),
            ExprKind::Round(value, places, mode) => self.round(value, *places, *mode, e)?,
            ExprKind::Widen(a) => {
                let more = e.ty.places().expect("a number") - a.ty.places().expect("a number");
                let units = self.units(a)? * power_of_ten(more);
                self.fits(units, e)?
            }
            ExprKind::Not(a) => Value::Bool(!self.truth(a)?),
            ExprKind::Arith(op, a, b) => {
                let (a, b) = (self.units(a)?, self.units(b)?);
                if matches!(op, Arith::Div | Arith::Rem) && b.is_zero() {
                    return self.stop(StopKind::DivideByZero, e, format!("`{e}` divides by zero"));
                }
                // Division goes toward zero, and `%` is what is left over.
                let n = match op {
                    Arith::Add => a + b,
                    Arith::Sub => a - b,
                    Arith::Mul => a * b,
                    Arith::Div => a / b,
                    Arith::Rem => a % b,
                };
                self.fits(n, e)?
            }
            ExprKind::Compare(first, rest) => {
                let mut left = self.eval(first)?;
                let mut all = true;
                for (op, right) in rest {
                    let right = self.eval(right)?;
                    // Both sides have the same type, so units compare like the numbers do.
                    all &= match (left.units(), right.units()) {
                        (Some(a), Some(b)) => compare(*op, a, b),
                        _ => (left == right) == (*op == Cmp::Eq),
                    };
                    left = right;
                }
                Value::Bool(all)
            }
            // `and`, `or` and `implies` skip the right side when the left decides.
            ExprKind::And(a, b) => Value::Bool(self.truth(a)? && self.truth(b)?),
            ExprKind::Or(a, b) => Value::Bool(self.truth(a)? || self.truth(b)?),
            ExprKind::Implies(a, b) => Value::Bool(!self.truth(a)? || self.truth(b)?),
            ExprKind::Call(name, args) => self.call(name, args, e)?,
        })
    }
}

/// To turn a / b into units of a result with `places`, multiply the top by ten
/// this many times, and the bottom by ten that many times.
pub fn scales(a: u32, b: u32, places: u32) -> (u32, u32) {
    ((places + b).saturating_sub(a), a.saturating_sub(places + b))
}

/// Divide and round once. The bottom is not zero.
pub fn divide(top: &BigInt, bottom: &BigInt, mode: Rounding) -> BigInt {
    let whole = top / bottom;
    let left_over = BigInt::from((top % bottom).magnitude().clone()) * 2;
    let bottom_size = BigInt::from(bottom.magnitude().clone());
    let away = match mode {
        Rounding::Down => false,
        Rounding::HalfUp => left_over >= bottom_size,
        Rounding::HalfEven => left_over > bottom_size || left_over == bottom_size && whole.bit(0),
    };
    match (away, top.is_negative() == bottom.is_negative()) {
        (false, _) => whole,
        (true, true) => whole + 1,
        (true, false) => whole - 1,
    }
}

/// Work out a value given on its own, such as an input on the command line.
pub fn value(e: &Expr) -> Result<Value, Stop> {
    let f = Function { name: "input".into(), ..Function::default() };
    Env::new(&f, &[], None, true).eval(e)
}

fn compare<T: Ord>(op: Cmp, a: &T, b: &T) -> bool {
    match op {
        Cmp::Eq => a == b,
        Cmp::Ne => a != b,
        Cmp::Lt => a < b,
        Cmp::Le => a <= b,
        Cmp::Gt => a > b,
        Cmp::Ge => a >= b,
    }
}
