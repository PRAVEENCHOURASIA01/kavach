//! Makes test inputs, and shrinks a failing one to something small.
//! The same function always gets the same inputs, so results repeat exactly.

use crate::ast::*;
use crate::interp::Value;
use num_bigint::{BigInt, BigUint};
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Every combination of small values, smallest first; then the edges of Int;
/// then random values, favouring numbers that appear in the function.
pub struct Inputs<'a> {
    f: &'a Function,
    queue: std::vec::IntoIter<Vec<Value>>,
    /// For each count of places, numbers worth trying, in units.
    pool: HashMap<u32, Vec<i64>>,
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
        let mut places = BTreeSet::new();
        for p in &f.params { number_types(&p.ty, &mut places); }
        let pool = places.into_iter().map(|places| (places, interesting(f, places))).collect();
        Inputs { f, queue: queue.into_iter(), pool, seen: HashSet::new(), random: Random(0x6b61_7661_6368) }
    }

    /// How many different inputs exist, if that is a small number.
    pub fn total(f: &Function) -> Option<usize> {
        f.params.iter().try_fold(1usize, |n, p| n.checked_mul(finite_values(&p.ty)?))
    }

    fn random_number(&mut self, places: u32, so_far: &[Value]) -> i64 {
        let r = &mut self.random;
        let pool = &self.pool[&places];
        let pick = |r: &mut Random, pool: &[i64]| pool[r.below(pool.len() as u64) as usize];
        match r.below(8) {
            0..=2 => pick(r, pool),
            // Somewhere between two numbers the function mentions.
            3 | 4 => {
                let (a, b) = (pick(r, pool), pick(r, pool));
                let (lo, hi) = (a.min(b), a.max(b));
                let width = (hi as i128 - lo as i128 + 1) as u128;
                (lo as i128 + (r.wide() % width) as i128) as i64
            }
            // Close to another input, because bugs hide where inputs are equal.
            5 => {
                let ints: Vec<i64> = so_far.iter().filter_map(|v| v.units()?.to_i64()).collect();
                if ints.is_empty() { pick(r, pool) } else { pick(r, &ints).saturating_add(r.below(3) as i64 - 1) }
            }
            // Any size, from tiny to huge.
            _ => {
                let bits = r.below(64) as u32;
                (r.next() as i64) >> bits
            }
        }
    }

    fn random_value(&mut self, ty: &Type, so_far: &[Value], depth: usize) -> Value {
        match ty {
            Type::Int | Type::Decimal(_) => {
                let places = ty.places().expect("number");
                Value::number(self.random_number(places, so_far).into(), places)
            }
            Type::Bool => Value::Bool(self.random.below(2) == 1),
            Type::Text => {
                const CHARS: &[char] = &['a', 'b', '0', ' ', '\n', 'é', '中', '🪴'];
                let len = self.random.below(16);
                Value::Text((0..len).map(|_| CHARS[self.random.below(CHARS.len() as u64) as usize]).collect())
            }
            Type::List(element) => {
                let length = if depth >= 3 { 0 } else { self.random.below(if depth == 0 { 17 } else { 4 }) };
                let mut items = Vec::new();
                for _ in 0..length {
                    items.push(self.random_value(element, &items, depth + 1));
                }
                Value::List(items)
            }
            Type::Data(data) => match &data.kind {
                DataKind::Struct(fields) => Value::Record { name: data.name.clone(), fields: fields.iter()
                    .map(|field| (field.name.clone(), self.random_value(&field.ty, &[], depth))).collect() },
                DataKind::Enum(variants) => {
                    let tag = self.random.below(variants.len() as u64) as usize;
                    let variant = &variants[tag];
                    Value::Variant { name: data.name.clone(), variant: variant.name.clone(), tag,
                        fields: variant.fields.iter().map(|field| self.random_value(&field.ty, &[], depth)).collect() }
                }
            },
            Type::Named(_) => unreachable!("resolved type"),
        }
    }
}

fn number_types(ty: &Type, out: &mut BTreeSet<u32>) {
    match ty {
        Type::List(element) => number_types(element, out),
        Type::Data(data) => data.dependencies().for_each(|ty| number_types(ty, out)),
        ty => out.extend(ty.places()),
    }
}

fn finite_values(ty: &Type) -> Option<usize> {
    let product = |fields: &[Param]| fields.iter().try_fold(1usize, |n, p| n.checked_mul(finite_values(&p.ty)?));
    match ty {
        Type::Bool => Some(2),
        Type::Data(data) => match &data.kind {
            DataKind::Struct(fields) => product(fields),
            DataKind::Enum(variants) => variants.iter().try_fold(0usize, |n, variant| n.checked_add(product(&variant.fields)?)),
        },
        _ => None,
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
                let value = self.random_value(&p.ty, &input, 0);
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
            Value::Int(n) | Value::Decimal(n, _) => n.magnitude().clone(),
            Value::Bool(b) => BigUint::from(*b as u8),
            Value::List(items) => size(items).0 + items.len(),
            Value::Text(text) => BigUint::from(text.chars().count()),
            Value::Record { fields, .. } => size(&fields.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()).0,
            Value::Variant { tag, fields, .. } => size(fields).0 + *tag,
        })
        .collect();
    let negatives = input.iter().filter(|v| v.units().is_some_and(|n| n.is_negative())).count();
    (parts.iter().sum(), negatives, parts.into_iter().rev().collect())
}

/// Repeatedly try simpler inputs that still fail, until none is found.
pub fn shrink(mut input: Vec<Value>, mut still_fails: impl FnMut(&[Value]) -> bool) -> Vec<Value> {
    loop {
        let current = size(&input);
        let better = simpler(&input).into_iter().find(|c| c.iter().all(Value::fits) && size(c) < current && still_fails(c));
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
            Value::Text(text) if !text.is_empty() => {
                out.push(with(&[(i, Value::Text(String::new()))]));
                for (offset, ch) in text.char_indices() {
                    let mut shorter = text.clone();
                    shorter.replace_range(offset..offset + ch.len_utf8(), "");
                    out.push(with(&[(i, Value::Text(shorter))]));
                }
            }
            Value::Text(_) => {}
            Value::List(items) if !items.is_empty() => {
                out.push(with(&[(i, Value::List(Vec::new()))]));
                for index in 0..items.len() {
                    let mut rest = items.clone();
                    rest.remove(index);
                    out.push(with(&[(i, Value::List(rest))]));
                }
                for candidate in simpler(items) {
                    out.push(with(&[(i, Value::List(candidate))]));
                }
            }
            Value::List(_) => {}
            Value::Record { name, fields } => {
                let values: Vec<_> = fields.iter().map(|(_, value)| value.clone()).collect();
                for candidate in simpler(&values) {
                    let fields = fields.iter().map(|(name, _)| name.clone()).zip(candidate).collect();
                    out.push(with(&[(i, Value::Record { name: name.clone(), fields })]));
                }
            }
            Value::Variant { name, variant, tag, fields } => {
                for fields in simpler(fields) {
                    out.push(with(&[(i, Value::Variant { name: name.clone(), variant: variant.clone(), tag: *tag, fields })]));
                }
            }
            Value::Int(n) | Value::Decimal(n, _) => {
                // The same kind of number, with other units.
                let like = |v: &Value, units: BigInt| if let Value::Decimal(_, places) = v { Value::Decimal(units, *places) } else { Value::Int(units) };
                out.push(with(&[(i, like(value, -n))]));
                // Move toward zero in ever smaller steps.
                let mut step = BigInt::from(n.magnitude().clone());
                while !step.is_zero() {
                    let shifted = n - &step * n.signum();
                    out.push(with(&[(i, like(value, shifted.clone()))]));
                    // Move another number with it, for rules about their difference or sum.
                    for (j, other) in input.iter().enumerate() {
                        if let Some(m) = other.units()
                            && i != j
                        {
                            for moved in [m - &step * n.signum(), m + &step * n.signum()] {
                                if moved.to_i64().is_some() {
                                    out.push(with(&[(i, like(value, shifted.clone())), (j, like(other, moved))]));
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
    let ints = f.params.iter().filter(|p| p.ty != Type::Bool).count() as u32;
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
        let choices = choices(&p.ty, numbers);
        rows = choices.iter().flat_map(|c| rows.iter().map(move |r| [r.as_slice(), std::slice::from_ref(c)].concat())).take(limit).collect();
    }
    rows
}

fn choices(ty: &Type, numbers: &[i64]) -> Vec<Value> {
    match ty {
        Type::Int | Type::Decimal(_) => numbers.iter().map(|n| Value::number((*n).into(), ty.places().expect("number"))).collect(),
        Type::Bool => vec![Value::Bool(false), Value::Bool(true)],
        Type::Text => ["", "a", "ab", "0", " ", "\n", "é", "中", "🪴"].into_iter().map(|text| Value::Text(text.into())).collect(),
        Type::List(element) => std::iter::once(Value::List(Vec::new()))
            .chain(choices(element, numbers).into_iter().map(|item| Value::List(vec![item]))).collect(),
        Type::Data(data) => match &data.kind {
            DataKind::Struct(fields) => field_choices(fields, numbers).into_iter().map(|values| Value::Record {
                name: data.name.clone(), fields: fields.iter().map(|p| p.name.clone()).zip(values).collect(),
            }).collect(),
            DataKind::Enum(variants) => variants.iter().enumerate().flat_map(|(tag, v)| field_choices(&v.fields, numbers).into_iter().map(move |fields| {
                Value::Variant { name: data.name.clone(), variant: v.name.clone(), tag, fields }
            })).collect(),
        },
        Type::Named(_) => unreachable!("resolved type"),
    }
}

fn field_choices(fields: &[Param], numbers: &[i64]) -> Vec<Vec<Value>> {
    let mut rows = vec![Vec::new()];
    for field in fields {
        let options = choices(&field.ty, numbers);
        rows = options.iter().flat_map(|item| rows.iter().map(move |row| [row.as_slice(), std::slice::from_ref(item)].concat()))
            .take(64).collect();
    }
    rows
}

/// Numbers written in the function and its rules, their neighbours, and edges.
fn interesting(f: &Function, places: u32) -> Vec<i64> {
    fn expr(e: &Expr, out: &mut Vec<(BigInt, u32)>) {
        match &e.kind {
            ExprKind::Int(n) => out.push((n.clone(), 0)),
            ExprKind::Decimal(n, places) => out.push((n.clone(), *places)),
            ExprKind::Bool(_) | ExprKind::Text(_) | ExprKind::Name(_) | ExprKind::Result => {}
            ExprKind::Call(_, args) | ExprKind::List(args) | ExprKind::MakeVariant(_, _, args, _) => args.iter().for_each(|e| expr(e, out)),
            ExprKind::MakeRecord(_, fields) => fields.iter().for_each(|(_, e)| expr(e, out)),
            ExprKind::Neg(a) | ExprKind::Not(a) | ExprKind::Round(a, ..) | ExprKind::Widen(a) | ExprKind::Len(a) | ExprKind::Field(a, ..) => expr(a, out),
            ExprKind::Arith(_, a, b) | ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b)
            | ExprKind::Index(a, b) | ExprKind::Append(a, b) | ExprKind::Across { list: a, body: b, .. } => {
                expr(a, out);
                expr(b, out);
            }
            ExprKind::Compare(a, rest) => {
                expr(a, out);
                rest.iter().for_each(|(_, e)| expr(e, out));
            }
        }
    }
    fn block(stmts: &[Stmt], out: &mut Vec<(BigInt, u32)>) {
        for s in stmts {
            match s {
                Stmt::Declare { value, .. } | Stmt::Assign { value, .. } | Stmt::Return { value, .. } => expr(value, out),
                Stmt::If { cond, then, otherwise, .. } => {
                    expr(cond, out);
                    block(then, out);
                    otherwise.iter().for_each(|b| block(b, out));
                }
                Stmt::Loop { range, invariants, body, .. } => {
                    match range {
                        LoopRange::While(cond) => expr(cond, out),
                        LoopRange::For { start, end, .. } => {
                            expr(start, out);
                            expr(end, out);
                        }
                    }
                    invariants.iter().for_each(|rule| expr(&rule.expr, out));
                    block(body, out);
                }
                Stmt::Match { value, arms, .. } => {
                    expr(value, out);
                    arms.iter().for_each(|arm| block(&arm.body, out));
                }
            }
        }
    }
    let mut written = Vec::new();
    f.requires.iter().chain(&f.ensures).for_each(|r| expr(&r.expr, &mut written));
    f.body.iter().for_each(|b| block(b, &mut written));
    let mut out: BTreeSet<i64> = [0, 1, -1, 2, 10, 100, 1000, i64::MAX, i64::MIN].into();
    for (n, from) in written {
        // The same number in units of this many places, cut off if it has more.
        let n = if from <= places { n * power_of_ten(places - from) } else { n / power_of_ten(from - places) };
        for near in [&n - 1, n.clone(), &n + 1, -n] {
            out.extend(near.to_i64());
        }
    }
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
