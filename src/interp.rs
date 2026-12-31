//! The reference interpreter. This is the definition of what a program means,
//! so it is written to be obvious, not fast.

use crate::ast::*;
use num_bigint::BigInt;
use num_traits::{ToPrimitive, Zero};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Value {
    Int(BigInt),
    Bool(bool),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Bool(b) => write!(f, "{b}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    Overflow,
    DivideByZero,
    /// A call with inputs that the called function's `requires` rules out.
    NotAllowed,
}

impl fmt::Display for StopKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StopKind::Overflow => "a number does not fit in Int",
            StopKind::DivideByZero => "something is divided by zero",
            StopKind::NotAllowed => "a function is called with inputs that its `requires` rules out",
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
    let mut env = Env { project: Some(project), ..Env::new(f, args, None, false) };
    let body = f.body.as_ref().expect("only functions with code are run");
    Ok(env.block(body)?.expect("the type checker makes every path return"))
}

/// Work out whether a rule holds. Numbers in rules have no size limit, so the
/// only way this can stop is a division by zero in the rule itself.
pub fn holds(f: &Function, rule: &Expr, args: &[Value], result: Option<&Value>) -> Result<bool, Stop> {
    match Env::new(f, args, result, true).eval(rule)? {
        Value::Bool(b) => Ok(b),
        Value::Int(_) => unreachable!("the type checker makes every rule Bool"),
    }
}

/// Rewrite a rule with everything filled in except `result`, so a report can
/// say `result <= 5` instead of `result <= in_stock - reserved`.
pub fn fill_in(f: &Function, rule: &Expr, args: &[Value]) -> Expr {
    fn mentions_result(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Result => true,
            ExprKind::Int(_) | ExprKind::Bool(_) | ExprKind::Name(_) | ExprKind::Call(..) => false,
            ExprKind::Neg(a) | ExprKind::Not(a) => mentions_result(a),
            ExprKind::Arith(_, a, b) | ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b) => {
                mentions_result(a) || mentions_result(b)
            }
            ExprKind::Compare(a, rest) => mentions_result(a) || rest.iter().any(|(_, e)| mentions_result(e)),
        }
    }
    fn go(env: &mut Env, e: &Expr) -> Expr {
        let make = |kind| Expr::new(kind, e.pos);
        if !mentions_result(e) {
            return match env.eval(e) {
                Ok(Value::Int(n)) => make(ExprKind::Int(n)),
                Ok(Value::Bool(b)) => make(ExprKind::Bool(b)),
                Err(_) => e.clone(),
            };
        }
        let mut sub = |e: &Expr| Box::new(go(env, e));
        let known = |e: &Expr| if let ExprKind::Bool(b) = e.kind { Some(b) } else { None };
        match &e.kind {
            ExprKind::Neg(a) => make(ExprKind::Neg(sub(a))),
            ExprKind::Not(a) => make(ExprKind::Not(sub(a))),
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
    vars: Vec<(&'a str, Value)>,
    result: Option<&'a Value>,
    /// Inside a rule, numbers have no size limit.
    unlimited: bool,
}

impl<'a> Env<'a> {
    fn new(f: &'a Function, args: &[Value], result: Option<&'a Value>, unlimited: bool) -> Self {
        assert_eq!(f.params.len(), args.len());
        let vars = f.params.iter().map(|p| p.name.as_str()).zip(args.iter().cloned()).collect();
        Env { f, project: None, vars, result, unlimited }
    }

    fn block(&mut self, stmts: &'a [Stmt]) -> Result<Option<Returned>, Stop> {
        let outer = self.vars.len();
        for stmt in stmts {
            match stmt {
                Stmt::Declare { name, value, .. } => {
                    let value = self.eval(value)?;
                    self.vars.push((name, value));
                }
                Stmt::Assign { name, value, .. } => {
                    let value = self.eval(value)?;
                    let slot = self.vars.iter_mut().find(|(n, _)| n == name);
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
                Stmt::Return { value, pos } => return Ok(Some(Returned { value: self.eval(value)?, pos: *pos })),
            }
        }
        self.vars.truncate(outer);
        Ok(None)
    }

    fn truth(&mut self, e: &Expr) -> Result<bool, Stop> {
        match self.eval(e)? {
            Value::Bool(b) => Ok(b),
            Value::Int(_) => unreachable!("checked type"),
        }
    }

    fn number(&mut self, e: &Expr) -> Result<BigInt, Stop> {
        match self.eval(e)? {
            Value::Int(n) => Ok(n),
            Value::Bool(_) => unreachable!("checked type"),
        }
    }

    /// The result of arithmetic, or a stop if it does not fit in Int.
    fn fits(&self, n: BigInt, e: &Expr) -> Result<Value, Stop> {
        if self.unlimited || n.to_i64().is_some() {
            return Ok(Value::Int(n));
        }
        let limit = if n > BigInt::zero() { "too big" } else { "too small" };
        self.stop(StopKind::Overflow, e, format!("`{e}` is {n}, which is {limit} for Int"))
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
        Ok(run(project, f, &args)?.value)
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, Stop> {
        Ok(match &e.kind {
            ExprKind::Int(n) => Value::Int(n.clone()),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Name(name) => {
                self.vars.iter().find(|(n, _)| n == name).expect("checked name").1.clone()
            }
            ExprKind::Result => self.result.expect("`result` is only used in `ensures`").clone(),
            ExprKind::Neg(a) => {
                let n = -self.number(a)?;
                self.fits(n, e)?
            }
            ExprKind::Not(a) => Value::Bool(!self.truth(a)?),
            ExprKind::Arith(op, a, b) => {
                let (a, b) = (self.number(a)?, self.number(b)?);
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
                    all &= match (&left, &right) {
                        (Value::Int(a), Value::Int(b)) => compare(*op, a, b),
                        (Value::Bool(a), Value::Bool(b)) => compare(*op, a, b),
                        _ => unreachable!("checked type"),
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
