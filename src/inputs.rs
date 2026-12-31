//! Makes test inputs, and shrinks a failing one to something small.
//! The same function always gets the same inputs, so results repeat exactly.

use crate::ast::*;
use crate::interp::Value;
use num_bigint::{BigInt, BigUint};
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::collections::{BTreeSet, HashSet};

/// Every combination of small values, smallest first; then the edges of Int;
/// then random values, favouring numbers that appear in the function.
pub struct Inputs<'a> {
    f: &'a Function,
    queue: std::vec::IntoIter<Vec<Value>>,
    pool: Vec<i64>,
    seen: HashSet<Vec<Value>>,
    random: Random,
}

/// How many small combinations to try before moving on.
const SMALL: usize = 4000;

impl<'a> Inputs<'a> {
    /// `hints` are inputs worth trying early, such as the solver's.
    pub fn new(f: &'a Function, hints: Vec<Vec<Value>>) -> Self {
        let mut queue = grid(f, &small_numbers(f), SMALL);
        queue.sort_by_cached_key(|i| size(i));
        queue.extend(hints);
        let edges = [0, 1, -1, i64::MAX, i64::MIN, i64::MAX - 1, i64::MIN + 1];
        queue.extend(grid(f, &edges, SMALL));
        Inputs { f, queue: queue.into_iter(), pool: interesting(f), seen: HashSet::new(), random: Random(0x6b61_7661_6368) }
    }

    /// How many different inputs exist, if that is a small number.
    pub fn total(f: &Function) -> Option<usize> {
        let only_bools = f.params.iter().all(|p| p.ty == Type::Bool);
        (only_bools && f.params.len() < 20).then(|| 1 << f.params.len())
    }

    fn random_number(&mut self, so_far: &[Value]) -> i64 {
        let r = &mut self.random;
        let pick = |r: &mut Random, pool: &[i64]| pool[r.below(pool.len() as u64) as usize];
        match r.below(8) {
            0..=2 => pick(r, &self.pool),
            // Somewhere between two numbers the function mentions.
            3 | 4 => {
                let (a, b) = (pick(r, &self.pool), pick(r, &self.pool));
                let (lo, hi) = (a.min(b), a.max(b));
                let width = (hi as i128 - lo as i128 + 1) as u128;
                (lo as i128 + (r.wide() % width) as i128) as i64
            }
            // Close to another input, because bugs hide where inputs are equal.
            5 => {
                let ints: Vec<i64> = so_far.iter().filter_map(|v| if let Value::Int(n) = v { n.to_i64() } else { None }).collect();
                if ints.is_empty() { pick(r, &self.pool) } else { pick(r, &ints).saturating_add(r.below(3) as i64 - 1) }
            }
            // Any size, from tiny to huge.
            _ => {
                let bits = r.below(64) as u32;
                (r.next() as i64) >> bits
            }
        }
    }
}

impl Iterator for Inputs<'_> {
    type Item = Vec<Value>;

    fn next(&mut self) -> Option<Vec<Value>> {
        for input in self.queue.by_ref() {
            if self.seen.insert(input.clone()) {
                return Some(input);
            }
        }
        // Give up if new inputs have become hard to find.
        for _ in 0..1000 {
            let mut input = Vec::new();
            for p in &self.f.params {
                let value = match p.ty {
                    Type::Int => Value::Int(self.random_number(&input).into()),
                    Type::Bool => Value::Bool(self.random.below(2) == 1),
                };
                input.push(value);
            }
            if self.seen.insert(input.clone()) {
                return Some(input);
            }
        }
        None
    }
}

/// How simple an input is. Smaller numbers first, and positive before negative.
pub fn size(input: &[Value]) -> (BigUint, usize, Vec<BigUint>) {
    let parts: Vec<BigUint> = input
        .iter()
        .map(|v| match v {
            Value::Int(n) => n.magnitude().clone(),
            Value::Bool(b) => BigUint::from(*b as u8),
        })
        .collect();
    let negatives = input.iter().filter(|v| matches!(v, Value::Int(n) if n.is_negative())).count();
    (parts.iter().sum(), negatives, parts.into_iter().rev().collect())
}

/// Repeatedly try simpler inputs that still fail, until none is found.
pub fn shrink(mut input: Vec<Value>, mut still_fails: impl FnMut(&[Value]) -> bool) -> Vec<Value> {
    loop {
        let current = size(&input);
        let better = simpler(&input).into_iter().find(|c| size(c) < current && still_fails(c));
        match better {
            Some(next) => input = next,
            None => return input,
        }
    }
}

fn simpler(input: &[Value]) -> Vec<Vec<Value>> {
    let mut out = Vec::new();
    let with = |changes: &[(usize, Value)]| {
        let mut copy = input.to_vec();
        for (i, v) in changes {
            copy[*i] = v.clone();
        }
        copy
    };
    for (i, value) in input.iter().enumerate() {
        match value {
            Value::Bool(true) => out.push(with(&[(i, Value::Bool(false))])),
            Value::Bool(false) => {}
            Value::Int(n) => {
                out.push(with(&[(i, Value::Int(-n))]));
                // Move toward zero in ever smaller steps.
                let mut step = BigInt::from(n.magnitude().clone());
                while !step.is_zero() {
                    let shifted = n - &step * n.signum();
                    out.push(with(&[(i, Value::Int(shifted.clone()))]));
                    // Move another number with it, for rules about their difference or sum.
                    for (j, other) in input.iter().enumerate() {
                        if let Value::Int(m) = other
                            && i != j
                        {
                            for moved in [m - &step * n.signum(), m + &step * n.signum()] {
                                if moved.to_i64().is_some() {
                                    out.push(with(&[(i, Value::Int(shifted.clone())), (j, Value::Int(moved))]));
                                }
                            }
                        }
                    }
                    step = if step.is_one() { BigInt::zero() } else { step / 2 };
                }
            }
        }
    }
    out
}

/// -k..=k, with k as large as the budget allows for this many inputs.
fn small_numbers(f: &Function) -> Vec<i64> {
    let ints = f.params.iter().filter(|p| p.ty == Type::Int).count() as u32;
    let mut k = 1i64;
    while k < 100 && (2 * k as usize + 3).checked_pow(ints).is_some_and(|n| n <= SMALL) {
        k += 1;
    }
    (0..=k).flat_map(|n| if n == 0 { vec![0] } else { vec![n, -n] }).collect()
}

/// Every combination of the given numbers, up to a limit.
fn grid(f: &Function, numbers: &[i64], limit: usize) -> Vec<Vec<Value>> {
    let mut rows: Vec<Vec<Value>> = vec![Vec::new()];
    for p in &f.params {
        let choices: Vec<Value> = match p.ty {
            Type::Int => numbers.iter().map(|n| Value::Int((*n).into())).collect(),
            Type::Bool => vec![Value::Bool(false), Value::Bool(true)],
        };
        rows = choices.iter().flat_map(|c| rows.iter().map(move |r| [r.as_slice(), std::slice::from_ref(c)].concat())).take(limit).collect();
    }
    rows
}

/// Numbers written in the function and its rules, their neighbours, and edges.
fn interesting(f: &Function) -> Vec<i64> {
    fn expr(e: &Expr, out: &mut BTreeSet<i64>) {
        match &e.kind {
            ExprKind::Int(n) => {
                for near in [n - 1, n.clone(), n + 1, -n] {
                    out.extend(near.to_i64());
                }
            }
            ExprKind::Bool(_) | ExprKind::Name(_) | ExprKind::Result => {}
            ExprKind::Call(_, args) => args.iter().for_each(|e| expr(e, out)),
            ExprKind::Neg(a) | ExprKind::Not(a) => expr(a, out),
            ExprKind::Arith(_, a, b) | ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b) => {
                expr(a, out);
                expr(b, out);
            }
            ExprKind::Compare(a, rest) => {
                expr(a, out);
                rest.iter().for_each(|(_, e)| expr(e, out));
            }
        }
    }
    fn block(stmts: &[Stmt], out: &mut BTreeSet<i64>) {
        for s in stmts {
            match s {
                Stmt::Declare { value, .. } | Stmt::Assign { value, .. } | Stmt::Return { value, .. } => expr(value, out),
                Stmt::If { cond, then, otherwise, .. } => {
                    expr(cond, out);
                    block(then, out);
                    otherwise.iter().for_each(|b| block(b, out));
                }
            }
        }
    }
    let mut out: BTreeSet<i64> = [0, 1, -1, 2, 10, 100, 1000, i64::MAX, i64::MIN].into();
    f.requires.iter().chain(&f.ensures).for_each(|r| expr(&r.expr, &mut out));
    f.body.iter().for_each(|b| block(b, &mut out));
    out.into_iter().collect()
}

/// SplitMix64: a small, well-known random number generator.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn wide(&mut self) -> u128 {
        (self.next() as u128) << 64 | self.next() as u128
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}
