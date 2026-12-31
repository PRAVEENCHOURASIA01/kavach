//! Look for a concrete change of behavior that the contract accepts.

use crate::ast::*;
use crate::inputs::{Inputs, shrink};
use crate::interp::{StopKind, Value, holds, run};
use num_traits::ToPrimitive;

const CHANGES: usize = 8;
const INPUTS: usize = 256;

pub struct Witness {
    pub change: String,
    pub line: u32,
    pub input: Vec<Value>,
    pub original: Value,
    pub changed: Value,
}

pub struct Mutations {
    pub tried: usize,
    pub caught: usize,
    pub witness: Option<Witness>,
}

enum Trial {
    Same,
    Caught,
    Survived(Value, Value),
}

pub fn mutations(project: &Project, f: &Function) -> Mutations {
    let mut summary = Mutations { tried: 0, caught: 0, witness: None };
    let Some(body) = &f.body else { return summary };
    if f.missing_code.is_some() { return summary; }
    let inputs: Vec<_> = Inputs::new(f, Vec::new()).take(10_000).filter(|input| allowed(f, input)).take(INPUTS).collect();
    for n in 0..CHANGES {
        let mut changed = body.clone();
        let mut left = n;
        let Some((line, change)) = mutate_block(&mut changed, &mut left) else { break };
        let mutant = Function { body: Some(changed), ..f.clone() };
        summary.tried += 1;
        let mut caught = false;
        let mut witness = None;
        for input in &inputs {
            match trial(project, f, &mutant, input) {
                Trial::Same => {}
                Trial::Caught => { caught = true; break; }
                Trial::Survived(..) if witness.is_none() => witness = Some(input),
                Trial::Survived(..) => {}
            }
        }
        if caught {
            summary.caught += 1;
        } else if let Some(input) = witness && summary.witness.is_none() {
            let input = shrink(input.clone(), |candidate| {
                allowed(f, candidate) && matches!(trial(project, f, &mutant, candidate), Trial::Survived(..))
            });
            if let Trial::Survived(original, changed) = trial(project, f, &mutant, &input) {
                summary.witness = Some(Witness { change, line, input, original, changed });
            }
        }
    }
    summary
}

fn allowed(f: &Function, input: &[Value]) -> bool {
    f.requires.iter().all(|rule| holds(f, &rule.expr, input, None) == Ok(true))
}

fn accepted(f: &Function, input: &[Value], output: &Value) -> bool {
    f.ensures.iter().all(|rule| holds(f, &rule.expr, input, Some(output)) == Ok(true))
}

fn trial(project: &Project, f: &Function, mutant: &Function, input: &[Value]) -> Trial {
    let Ok(original) = run(project, f, input) else { return Trial::Same };
    if !accepted(f, input, &original.value) { return Trial::Same; }
    let changed = match run(project, mutant, input) {
        Ok(changed) => changed,
        Err(stop) if stop.kind == StopKind::LoopLimit => return Trial::Same,
        Err(_) => return Trial::Caught,
    };
    if changed.value == original.value { return Trial::Same; }
    if accepted(f, input, &changed.value) {
        Trial::Survived(original.value, changed.value)
    } else {
        Trial::Caught
    }
}

fn mutate_block(body: &mut [Stmt], left: &mut usize) -> Option<(u32, String)> {
    body.iter_mut().find_map(|stmt| match stmt {
        Stmt::Declare { value, .. } | Stmt::Assign { value, .. } => mutate(value, left),
        Stmt::Return { value, .. } => mutate(value, left).or_else(|| {
            let zero = match value.ty {
                Type::Int => ExprKind::Int(0.into()),
                Type::Decimal(places) => ExprKind::Decimal(0.into(), places),
                Type::Bool => ExprKind::Bool(false),
                _ => return None,
            };
            if *left == 0 {
                value.kind = zero;
                Some((value.pos.line, format!("returned `{value}` unconditionally on this path")))
            } else {
                *left -= 1;
                None
            }
        }),
        Stmt::If { cond, then, otherwise, .. } => mutate(cond, left).or_else(|| mutate_block(then, left))
            .or_else(|| otherwise.as_mut().and_then(|body| mutate_block(body, left))),
        Stmt::Loop { range, body, .. } => {
            let header = match range {
                LoopRange::While(cond) => mutate(cond, left),
                LoopRange::For { start, end, .. } => mutate(start, left).or_else(|| mutate(end, left)),
            };
            header.or_else(|| mutate_block(body, left))
        }
        Stmt::Match { value, arms, .. } => mutate(value, left).or_else(|| arms.iter_mut().find_map(|arm| mutate_block(&mut arm.body, left))),
    })
}

fn mutate(e: &mut Expr, left: &mut usize) -> Option<(u32, String)> {
    let line = e.pos.line;
    let pick = |left: &mut usize| {
        if *left == 0 { true } else { *left -= 1; false }
    };
    match &mut e.kind {
        ExprKind::Int(n) | ExprKind::Decimal(n, _) if pick(left) => {
            let before = n.clone();
            if n.to_i64() == Some(i64::MAX) { *n -= 1; } else { *n += 1; }
            Some((line, format!("changed literal units from {before} to {n}")))
        }
        ExprKind::Bool(b) if pick(left) => {
            *b = !*b;
            Some((line, format!("changed boolean literal to {b}")))
        }
        ExprKind::Round(_, _, mode) if *mode != Rounding::Down && pick(left) => {
            let before = *mode;
            *mode = Rounding::Down;
            Some((line, format!("rounded {mode} instead of {before}")))
        }
        ExprKind::Compare(first, rest) => {
            for (op, _) in rest.iter_mut() {
                if pick(left) {
                    let before = *op;
                    *op = match before {
                        Cmp::Eq => Cmp::Ne, Cmp::Ne => Cmp::Eq, Cmp::Lt => Cmp::Le,
                        Cmp::Le => Cmp::Lt, Cmp::Gt => Cmp::Ge, Cmp::Ge => Cmp::Gt,
                    };
                    return Some((line, format!("used `{op}` instead of `{before}`")));
                }
            }
            mutate(first, left).or_else(|| rest.iter_mut().find_map(|(_, item)| mutate(item, left)))
        }
        ExprKind::Arith(op, a, b) => {
            if matches!(op, Arith::Add | Arith::Sub) && pick(left) {
                let before = *op;
                *op = if before == Arith::Add { Arith::Sub } else { Arith::Add };
                Some((line, format!("used `{op}` instead of `{before}`")))
            } else {
                mutate(a, left).or_else(|| mutate(b, left))
            }
        }
        ExprKind::Neg(a) | ExprKind::Not(a) | ExprKind::Round(a, ..) | ExprKind::Widen(a) | ExprKind::Len(a)
        | ExprKind::Field(a, ..) => mutate(a, left),
        ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Index(a, b) | ExprKind::Append(a, b) => {
            mutate(a, left).or_else(|| mutate(b, left))
        }
        ExprKind::Call(_, args) | ExprKind::List(args) | ExprKind::MakeVariant(_, _, args, _) => {
            args.iter_mut().find_map(|item| mutate(item, left))
        }
        ExprKind::MakeRecord(_, fields) => fields.iter_mut().find_map(|(_, item)| mutate(item, left)),
        _ => None,
    }
}
