//! Compiles functions to WebAssembly, and runs the result.
//!
//! WebAssembly numbers wrap around when they overflow, so all arithmetic goes
//! through small helper functions that check first. When something goes wrong,
//! the program writes down what and where, and then stops.

use crate::ast::{self, Arith, Arm, Cmp, Expr, ExprKind, Function, LOOP_LIMIT, LoopRange, Pos, Project, Rounding, Stmt, Type};
use crate::interp::{StopKind, Value, scales};
use crate::wasm_values::{Lists, MODULE as VALUES};
use num_traits::ToPrimitive;
use std::collections::HashMap;
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, EntityType, ExportKind, ExportSection, FunctionSection, GlobalSection, ImportSection,
    GlobalType, InstructionSink, Module, TypeSection, ValType,
};

/// A name in Kavach cannot contain a dot, so these cannot clash with one.
const STOP_KIND: &str = "kavach.stop_kind";
const STOP_PLACE: &str = "kavach.stop_place";
const LOOP_BUDGET: &str = "kavach.loop_budget";
const LOOP_BUDGET_INDEX: u32 = 2;

const OVERFLOW: i32 = 1;
const DIVIDE_BY_ZERO: i32 = 2;
const LOOP_EXHAUSTED: i32 = 3;
const OUT_OF_RANGE: i32 = 4;

const LIST_APPEND: u32 = 0;
const LIST_LEN: u32 = 1;
const LIST_GET: u32 = 2;

/// The helper functions, in the order they appear in the compiled program.
const STOP: u32 = 3;
const ADD: u32 = 4;
const SUB: u32 = 5;
const MUL: u32 = 6;
const DIV: u32 = 7;
const REM: u32 = 8;
const NOT_ZERO: u32 = 9;
/// Then one for each way to round.
const ROUND_DOWN: u32 = 10;
const ROUND_HALF_UP: u32 = 11;
const ROUND_HALF_EVEN: u32 = 12;
const HELPERS: u32 = 13;

/// A compiled program. When it stops, it gives a number that stands for a
/// place in the source, and `places` says which.
#[derive(Clone)]
pub struct Binary {
    pub bytes: Vec<u8>,
    pub places: Vec<(String, Pos)>,
}

/// Compile every function that has code.
pub fn compile(project: &Project) -> Binary {
    let functions = &project.functions;
    let mut types = TypeSection::new();
    let mut imports = ImportSection::new();
    let mut declared = FunctionSection::new();
    let mut exports = ExportSection::new();
    let mut code = CodeSection::new();

    // Types 0 to 2 are shared by the helpers; each user function has its own.
    types.ty().function([ValType::I32; 2], []);
    types.ty().function([ValType::I64, ValType::I64, ValType::I32], [ValType::I64]);
    types.ty().function([ValType::I64, ValType::I32], [ValType::I64]);
    types.ty().function([ValType::I64; 2], [ValType::I64]);
    types.ty().function([ValType::I64], [ValType::I64]);
    imports.import(VALUES, "append", EntityType::Function(3));
    imports.import(VALUES, "len", EntityType::Function(4));
    imports.import(VALUES, "get", EntityType::Function(3));
    declared.function(0);
    code.function(&stop_helper());
    for helper in [add_helper(), sub_helper(), mul_helper(), div_helper(), rem_helper()] {
        declared.function(1);
        code.function(&helper);
    }
    declared.function(2);
    code.function(&not_zero_helper());
    for mode in [Rounding::Down, Rounding::HalfUp, Rounding::HalfEven] {
        declared.function(1);
        code.function(&round_helper(mode));
    }
    let compiled: Vec<&Function> = functions.iter().filter(|f| f.body.is_some()).collect();
    let numbers = compiled.iter().enumerate().map(|(i, f)| (f.name.as_str(), HELPERS + i as u32)).collect();
    let mut places = Vec::new();
    for (i, f) in compiled.into_iter().enumerate() {
        let i = i as u32;
        types.ty().function(f.params.iter().map(|p| wasm_type(&p.ty)), [wasm_type(&f.returns)]);
        declared.function(5 + i);
        exports.export(&f.name, ExportKind::Func, HELPERS + i);
        code.function(&function(f, &numbers, &mut places));
    }

    let mut globals = GlobalSection::new();
    for (i, name) in [STOP_KIND, STOP_PLACE, LOOP_BUDGET].into_iter().enumerate() {
        globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(0));
        exports.export(name, ExportKind::Global, i as u32);
    }

    let mut module = Module::new();
    module.section(&types).section(&imports).section(&declared).section(&globals).section(&exports).section(&code);
    Binary { bytes: module.finish(), places }
}

fn wasm_type(ty: &Type) -> ValType {
    match ty {
        Type::Int | Type::Decimal(_) | Type::List(_) | Type::Data(_) | Type::Text => ValType::I64,
        Type::Bool => ValType::I32,
        Type::Named(_) => unreachable!("checked type"),
    }
}

// -------------------------------------------------------------------- helpers

/// stop(kind, place): write down what happened, then stop.
fn stop_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([]);
    let mut c = f.instructions();
    for i in 0..2 {
        c.local_get(i).global_set(i);
    }
    c.unreachable().end();
    f
}

// The others take (a, b, place) and return the exact answer or stop.
const A: u32 = 0;
const B: u32 = 1;
const PLACE: u32 = 2;
const ANSWER: u32 = 3;

/// If the condition on the stack is true, stop.
fn stop_if(c: &mut InstructionSink, kind: i32) {
    c.if_(BlockType::Empty).i32_const(kind).local_get(PLACE).call(STOP).end();
}

/// Adding overflows exactly when both numbers have the opposite sign of the answer.
fn add_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([(1, ValType::I64)]);
    let mut c = f.instructions();
    c.local_get(A).local_get(B).i64_add().local_set(ANSWER);
    c.local_get(A).local_get(ANSWER).i64_xor();
    c.local_get(B).local_get(ANSWER).i64_xor();
    c.i64_and().i64_const(0).i64_lt_s();
    stop_if(&mut c, OVERFLOW);
    c.local_get(ANSWER).end();
    f
}

/// Subtracting overflows exactly when the signs differ and the answer's sign is not a's.
fn sub_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([(1, ValType::I64)]);
    let mut c = f.instructions();
    c.local_get(A).local_get(B).i64_sub().local_set(ANSWER);
    c.local_get(A).local_get(B).i64_xor();
    c.local_get(A).local_get(ANSWER).i64_xor();
    c.i64_and().i64_const(0).i64_lt_s();
    stop_if(&mut c, OVERFLOW);
    c.local_get(ANSWER).end();
    f
}

/// Multiplying fits exactly when dividing the answer by `a` gives `b` back.
/// 0 and -1 are handled first, because dividing by them can go wrong.
fn mul_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([(1, ValType::I64)]);
    let mut c = f.instructions();
    c.local_get(A).i64_eqz().if_(BlockType::Empty).i64_const(0).return_().end();
    c.local_get(A).i64_const(-1).i64_eq().if_(BlockType::Empty);
    c.i64_const(0).local_get(B).local_get(PLACE).call(SUB).return_().end();
    c.local_get(A).local_get(B).i64_mul().local_tee(ANSWER);
    c.local_get(A).i64_div_s().local_get(B).i64_ne();
    stop_if(&mut c, OVERFLOW);
    c.local_get(ANSWER).end();
    f
}

fn div_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([]);
    let mut c = f.instructions();
    c.local_get(B).i64_eqz();
    stop_if(&mut c, DIVIDE_BY_ZERO);
    // The only division whose answer does not fit.
    c.local_get(A).i64_const(i64::MIN).i64_eq().local_get(B).i64_const(-1).i64_eq().i32_and();
    stop_if(&mut c, OVERFLOW);
    c.local_get(A).local_get(B).i64_div_s().end();
    f
}

fn rem_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([]);
    let mut c = f.instructions();
    c.local_get(B).i64_eqz();
    stop_if(&mut c, DIVIDE_BY_ZERO);
    c.local_get(A).local_get(B).i64_rem_s().end();
    f
}

/// not_zero(n, place): give n back, or stop.
fn not_zero_helper() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([]);
    let mut c = f.instructions();
    c.local_get(0).i64_eqz().if_(BlockType::Empty).i32_const(DIVIDE_BY_ZERO).local_get(1).call(STOP).end();
    c.local_get(0).end();
    f
}

/// Divide and round once. The bottom is not zero.
fn round_helper(mode: Rounding) -> wasm_encoder::Function {
    const LEFT: u32 = 4;
    const SIZE: u32 = 5;
    let mut f = wasm_encoder::Function::new([(3, ValType::I64)]);
    let mut c = f.instructions();
    c.local_get(A).local_get(B).local_get(PLACE).call(DIV).local_set(ANSWER);
    if mode != Rounding::Down {
        // Work with -|left over| and -|bottom|, because the smallest number has
        // no positive twin. The comparison is half <= left over, both negated.
        let negated_size = |c: &mut InstructionSink, from: u32, to: u32| {
            c.i64_const(0).local_get(from).i64_sub().local_get(from);
            c.local_get(from).i64_const(0).i64_gt_s().select().local_set(to);
        };
        c.local_get(A).local_get(B).i64_rem_s().local_set(LEFT);
        negated_size(&mut c, LEFT, LEFT);
        negated_size(&mut c, B, SIZE);
        let rest = |c: &mut InstructionSink| {
            c.local_get(LEFT).local_get(SIZE).local_get(LEFT).i64_sub();
        };
        rest(&mut c);
        if mode == Rounding::HalfUp {
            c.i64_le_s();
        } else {
            c.i64_lt_s();
            rest(&mut c);
            c.i64_eq().local_get(ANSWER).i64_const(1).i64_and().i64_const(0).i64_ne().i32_and().i32_or();
        }
        c.if_(BlockType::Empty);
        // Away from zero: up if the signs are the same, down if they differ.
        c.local_get(ANSWER).i64_const(1).i64_const(-1);
        c.local_get(A).local_get(B).i64_xor().i64_const(0).i64_ge_s().select();
        c.i64_add().local_set(ANSWER).end();
    }
    c.local_get(ANSWER).end();
    f
}

// ------------------------------------------------------------------ functions

fn function(f: &Function, numbers: &HashMap<&str, u32>, places: &mut Vec<(String, Pos)>) -> wasm_encoder::Function {
    let mut writer = Writer { f, numbers, places, code: Vec::new(), vars: Vec::new(), locals: Vec::new(), params: f.params.len() as u32 };
    for (i, p) in f.params.iter().enumerate() {
        writer.vars.push((p.name.clone(), p.ty.clone(), i as u32));
    }
    writer.block(f.body.as_ref().expect("only functions with code are compiled"));
    // Every path has returned by now, but WebAssembly wants to be told.
    writer.sink().unreachable().end();
    let mut out = wasm_encoder::Function::new_with_locals_types(writer.locals);
    out.raw(writer.code);
    out
}

struct Writer<'a> {
    f: &'a Function,
    /// The number of every compiled function, for calls.
    numbers: &'a HashMap<&'a str, u32>,
    places: &'a mut Vec<(String, Pos)>,
    code: Vec<u8>,
    /// The variables in view: name, type and place.
    vars: Vec<(String, Type, u32)>,
    locals: Vec<ValType>,
    params: u32,
}

impl Writer<'_> {
    fn sink(&mut self) -> InstructionSink<'_> {
        InstructionSink::new(&mut self.code)
    }

    fn local(&mut self, ty: &Type) -> u32 {
        self.locals.push(wasm_type(ty));
        self.params + self.locals.len() as u32 - 1
    }

    fn var(&self, name: &str) -> u32 {
        self.vars.iter().find(|(n, ..)| n == name).expect("checked name").2
    }

    fn block(&mut self, stmts: &[Stmt]) {
        let outer = self.vars.len();
        for stmt in stmts {
            match stmt {
                Stmt::Declare { name, value, .. } => {
                    self.expr(value);
                    let place = self.local(&value.ty);
                    self.sink().local_set(place);
                    self.vars.push((name.clone(), value.ty.clone(), place));
                }
                Stmt::Assign { name, value, .. } => {
                    self.expr(value);
                    let place = self.var(name);
                    self.sink().local_set(place);
                }
                Stmt::If { cond, then, otherwise, .. } => {
                    self.expr(cond);
                    self.sink().if_(BlockType::Empty);
                    self.block(then);
                    if let Some(block) = otherwise {
                        self.sink().else_();
                        self.block(block);
                    }
                    self.sink().end();
                }
                Stmt::Loop { range, body, pos, .. } => self.loop_code(range, body, *pos),
                Stmt::Match { value, arms, .. } => self.match_code(value, arms),
                Stmt::Return { value, .. } => {
                    self.expr(value);
                    self.sink().return_();
                }
            }
        }
        self.vars.truncate(outer);
    }

    fn match_code(&mut self, value: &Expr, arms: &[Arm]) {
        let record = self.local(&value.ty);
        let tag = self.local(&Type::Int);
        self.expr(value);
        self.sink().local_tee(record).i64_const(0).call(LIST_GET).local_set(tag).block(BlockType::Empty);
        let outer = self.vars.len();
        for arm in arms {
            self.sink().local_get(tag).i64_const(arm.tag as i64).i64_eq().if_(BlockType::Empty);
            for (i, (name, ty)) in arm.bindings.iter().zip(&arm.types).enumerate() {
                let slot = self.local(ty);
                self.sink().local_get(record).i64_const(i as i64 + 1).call(LIST_GET);
                self.unpack(ty);
                self.sink().local_set(slot);
                self.vars.push((name.clone(), ty.clone(), slot));
            }
            self.block(&arm.body);
            self.vars.truncate(outer);
            self.sink().br(1).end();
        }
        self.sink().unreachable().end();
    }

    fn loop_code(&mut self, range: &LoopRange, body: &[Stmt], pos: Pos) {
        let outer = self.vars.len();
        let bounds = if let LoopRange::For { name, start, end } = range {
            let counter = self.local(&Type::Int);
            let limit = self.local(&Type::Int);
            self.expr(start);
            self.sink().local_set(counter);
            self.expr(end);
            self.sink().local_set(limit);
            self.vars.push((name.clone(), Type::Int, counter));
            Some((counter, limit))
        } else {
            None
        };
        self.sink().block(BlockType::Empty).loop_(BlockType::Empty);
        match range {
            LoopRange::While(cond) => self.expr(cond),
            LoopRange::For { .. } => {
                let (counter, limit) = bounds.expect("a for loop has bounds");
                self.sink().local_get(counter).local_get(limit).i64_lt_s();
            }
        }
        self.sink().i32_eqz().br_if(1);
        let place = self.places.len() as i32;
        self.places.push((self.f.name.clone(), pos));
        self.sink().global_get(LOOP_BUDGET_INDEX).i32_eqz().if_(BlockType::Empty)
            .i32_const(LOOP_EXHAUSTED).i32_const(place).call(STOP).end()
            .global_get(LOOP_BUDGET_INDEX).i32_const(1).i32_sub().global_set(LOOP_BUDGET_INDEX);
        self.block(body);
        if let Some((counter, _)) = bounds {
            self.sink().local_get(counter).i64_const(1).i64_add().local_set(counter);
        }
        self.sink().br(0).end().end();
        self.vars.truncate(outer);
    }

    /// Write code that leaves the value on the stack.
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(n) => {
                self.sink().i64_const(n.to_i64().expect("the type checker made sure it fits"));
            }
            ExprKind::Decimal(units, _) => {
                self.sink().i64_const(units.to_i64().expect("the type checker made sure it fits"));
            }
            ExprKind::Widen(a) => {
                self.expr(a);
                self.scale(e.ty.places().expect("a number") - a.ty.places().expect("a number"), e.pos);
            }
            ExprKind::Round(value, places, mode) => self.round(value, *places, *mode, e.pos),
            ExprKind::Bool(b) => {
                self.sink().i32_const(*b as i32);
            }
            ExprKind::Text(text) => {
                self.sink().i64_const(0);
                for ch in text.chars() {
                    self.sink().i64_const(i64::from(u32::from(ch))).call(LIST_APPEND);
                }
            }
            ExprKind::List(items) => {
                self.sink().i64_const(0);
                for item in items {
                    self.list_item(item);
                    self.sink().call(LIST_APPEND);
                }
            }
            ExprKind::MakeRecord(_, fields) => {
                self.sink().i64_const(0);
                for (_, value) in fields {
                    self.list_item(value);
                    self.sink().call(LIST_APPEND);
                }
            }
            ExprKind::MakeVariant(_, _, fields, tag) => {
                self.sink().i64_const(0).i64_const(*tag as i64).call(LIST_APPEND);
                for value in fields {
                    self.list_item(value);
                    self.sink().call(LIST_APPEND);
                }
            }
            ExprKind::Field(record, _, index) => {
                self.expr(record);
                self.sink().i64_const(*index as i64).call(LIST_GET);
                self.unpack(&e.ty);
            }
            ExprKind::Len(list) => {
                self.expr(list);
                self.sink().call(LIST_LEN);
            }
            ExprKind::Append(list, item) => {
                self.expr(list);
                self.list_item(item);
                self.sink().call(LIST_APPEND);
            }
            ExprKind::Index(list, index) => self.index(list, index, e.pos, &e.ty),
            ExprKind::Name(name) => {
                let place = self.var(name);
                self.sink().local_get(place);
            }
            ExprKind::Neg(a) => {
                self.sink().i64_const(0);
                self.expr(a);
                self.helper(SUB, e.pos)
            }
            ExprKind::Not(a) => {
                self.expr(a);
                self.sink().i32_eqz();
            }
            ExprKind::Arith(op, a, b) => {
                self.expr(a);
                self.expr(b);
                let helper = match op {
                    Arith::Add => ADD,
                    Arith::Sub => SUB,
                    Arith::Mul => MUL,
                    Arith::Div => DIV,
                    Arith::Rem => REM,
                };
                self.helper(helper, e.pos)
            }
            ExprKind::Compare(first, rest) => {
                self.expr(first);
                let ty = &first.ty;
                for (i, (op, right)) in rest.iter().enumerate() {
                    self.expr(right);
                    // A value in the middle of a chain is needed twice.
                    let again = (i + 1 < rest.len()).then(|| self.local(ty));
                    if let Some(place) = again {
                        self.sink().local_tee(place);
                    }
                    self.compare(*op, ty);
                    if i > 0 {
                        self.sink().i32_and();
                    }
                    if let Some(place) = again {
                        self.sink().local_get(place);
                    }
                }
            }
            ExprKind::And(a, b) => {
                self.expr(a);
                self.sink().if_(BlockType::Result(ValType::I32));
                self.expr(b);
                self.sink().else_().i32_const(0).end();
            }
            ExprKind::Or(a, b) => {
                self.expr(a);
                self.sink().if_(BlockType::Result(ValType::I32)).i32_const(1).else_();
                self.expr(b);
                self.sink().end();
            }
            ExprKind::Call(name, args) => {
                args.iter().for_each(|a| self.expr(a));
                let number = self.numbers.get(name.as_str()).copied();
                match number {
                    Some(number) => self.sink().call(number),
                    // It has no code yet. `check` and `run` refuse before this is reached.
                    None => self.sink().unreachable(),
                };
            }
            ExprKind::Implies(..) | ExprKind::Result | ExprKind::Across { .. } => unreachable!("only allowed in rules"),
        }
    }

    fn list_item(&mut self, item: &Expr) {
        self.expr(item);
        if item.ty == Type::Bool {
            self.sink().i64_extend_i32_u();
        }
    }

    fn index(&mut self, list: &Expr, index: &Expr, pos: Pos, ty: &Type) {
        let list_slot = self.local(&list.ty);
        let index_slot = self.local(&Type::Int);
        self.expr(list);
        self.sink().local_set(list_slot);
        self.expr(index);
        let place = self.places.len() as i32;
        self.places.push((self.f.name.clone(), pos));
        self.sink().local_tee(index_slot).i64_const(0).i64_lt_s()
            .local_get(index_slot).local_get(list_slot).call(LIST_LEN).i64_ge_s().i32_or()
            .if_(BlockType::Empty).i32_const(OUT_OF_RANGE).i32_const(place).call(STOP).end()
            .local_get(list_slot).local_get(index_slot).call(LIST_GET);
        if list.ty == Type::Text {
            let scalar = self.local(&Type::Int);
            self.sink().local_set(scalar).i64_const(0).local_get(scalar).call(LIST_APPEND);
        }
        self.unpack(ty);
    }

    fn unpack(&mut self, ty: &Type) {
        if *ty == Type::Bool { self.sink().i32_wrap_i64(); }
    }

    /// Multiply the number on the stack by ten this many times.
    fn scale(&mut self, times: u32, pos: Pos) {
        if times > 0 {
            self.sink().i64_const(10i64.pow(times));
            self.helper(MUL, pos);
        }
    }

    /// The same steps, in the same order, as in the interpreter.
    fn round(&mut self, value: &Expr, places: u32, mode: Rounding, pos: Pos) {
        if let ExprKind::Arith(Arith::Div, a, b) = &value.kind {
            let (top, bottom) = (self.local(&Type::Int), self.local(&Type::Int));
            self.expr(a);
            self.sink().local_set(top);
            self.expr(b);
            self.helper(NOT_ZERO, value.pos);
            self.sink().local_set(bottom);
            let (up, down) = scales(a.ty.places().expect("a number"), b.ty.places().expect("a number"), places);
            self.sink().local_get(top);
            self.scale(up, pos);
            self.sink().local_get(bottom);
            self.scale(down, pos);
        } else {
            let (up, down) = scales(value.ty.places().expect("a number"), 0, places);
            self.expr(value);
            self.scale(up, pos);
            self.sink().i64_const(10i64.pow(down));
        }
        let helper = match mode {
            Rounding::Down => ROUND_DOWN,
            Rounding::HalfUp => ROUND_HALF_UP,
            Rounding::HalfEven => ROUND_HALF_EVEN,
        };
        self.helper(helper, pos);
    }

    fn helper(&mut self, helper: u32, pos: Pos) {
        self.places.push((self.f.name.clone(), pos));
        let place = self.places.len() as i32 - 1;
        self.sink().i32_const(place).call(helper);
    }

    fn compare(&mut self, op: Cmp, ty: &Type) {
        let mut c = self.sink();
        match (op, ty) {
            (Cmp::Eq, Type::Int | Type::Decimal(_) | Type::List(_) | Type::Data(_) | Type::Text) => c.i64_eq(),
            (Cmp::Ne, Type::Int | Type::Decimal(_) | Type::List(_) | Type::Data(_) | Type::Text) => c.i64_ne(),
            (Cmp::Lt, Type::Int | Type::Decimal(_)) => c.i64_lt_s(),
            (Cmp::Le, Type::Int | Type::Decimal(_)) => c.i64_le_s(),
            (Cmp::Gt, Type::Int | Type::Decimal(_)) => c.i64_gt_s(),
            (Cmp::Ge, Type::Int | Type::Decimal(_)) => c.i64_ge_s(),
            (Cmp::Eq, Type::Bool) => c.i32_eq(),
            (Cmp::Ne, Type::Bool) => c.i32_ne(),
            _ => unreachable!("true and false have no order"),
        };
    }
}

// -------------------------------------------------------------------- running

/// How a compiled function ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    Returned(Value),
    /// Why it stopped, and the function and position where it did.
    Stopped(StopKind, String, Pos),
    /// Something that a correct compiler never causes.
    Broken(String),
}

impl std::fmt::Display for Ending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ending::Returned(value) => write!(f, "returns {value}"),
            Ending::Stopped(kind, function, pos) => write!(f, "stops at line {} in `{function}`: {kind}", pos.line),
            Ending::Broken(why) => f.write_str(why),
        }
    }
}

/// A compiled program, ready to run. If it could not be loaded, it holds the reason.
pub struct Program(Result<Loaded, String>);

struct Loaded {
    store: wasmi::Store<Lists>,
    instance: wasmi::Instance,
    places: Vec<(String, Pos)>,
}

impl Program {
    pub fn new(project: &Project) -> Program {
        Program::load(&compile(project))
    }

    pub fn load(binary: &Binary) -> Program {
        let load = || {
            let engine = wasmi::Engine::default();
            // This also validates it, so a malformed program never starts.
            let module = wasmi::Module::new(&engine, &binary.bytes)?;
            let mut store = wasmi::Store::new(&engine, Lists::default());
            let mut linker = wasmi::Linker::new(&engine);
            Lists::install(&mut linker)?;
            let instance = linker.instantiate_and_start(&mut store, &module)?;
            Ok::<_, wasmi::Error>(Loaded { store, instance, places: binary.places.clone() })
        };
        Program(load().map_err(|e| format!("the compiled program could not be loaded: {e}")))
    }

    pub fn problem(&self) -> Option<&str> {
        self.0.as_ref().err().map(String::as_str)
    }

    pub fn run(&mut self, f: &ast::Function, args: &[Value]) -> Ending {
        match &mut self.0 {
            Ok(loaded) => loaded.run(f, args).unwrap_or_else(Ending::Broken),
            Err(why) => Ending::Broken(why.clone()),
        }
    }
}

impl Loaded {
    fn run(&mut self, f: &ast::Function, args: &[Value]) -> Result<Ending, String> {
        let func = self.instance.get_func(&self.store, &f.name).ok_or("the function is missing from the compiled program")?;
        let lists = self.store.data_mut();
        lists.reset();
        let args: Vec<_> = args.iter().map(|value| lists.encode(value)).collect::<Result<_, _>>()?;
        self.set(STOP_KIND, 0)?;
        self.set(LOOP_BUDGET, LOOP_LIMIT)?;
        let mut out = [wasmi::Val::I32(0)];
        if let Err(e) = func.call(&mut self.store, &args, &mut out) {
            let kind = match self.get(STOP_KIND)? {
                OVERFLOW => StopKind::Overflow,
                DIVIDE_BY_ZERO => StopKind::DivideByZero,
                LOOP_EXHAUSTED => StopKind::LoopLimit,
                OUT_OF_RANGE => StopKind::OutOfRange,
                _ => return Err(format!("the compiled program crashed: {e}")),
            };
            let place = self.get(STOP_PLACE)?;
            let (function, pos) = self.places.get(place as usize).ok_or("the compiled program stopped at an unknown place")?;
            return Ok(Ending::Stopped(kind, function.clone(), *pos));
        }
        self.store.data().decode(&out[0], &f.returns).map(Ending::Returned)
    }

    fn global(&self, name: &str) -> Result<wasmi::Global, String> {
        self.instance.get_global(&self.store, name).ok_or_else(|| format!("`{name}` is missing from the compiled program"))
    }

    fn get(&self, name: &str) -> Result<i32, String> {
        self.global(name)?.get(&self.store).i32().ok_or_else(|| format!("`{name}` has the wrong type"))
    }

    fn set(&mut self, name: &str, value: i32) -> Result<(), String> {
        self.global(name)?.set(&mut self.store, wasmi::Val::I32(value)).map_err(|e| e.to_string())
    }
}
