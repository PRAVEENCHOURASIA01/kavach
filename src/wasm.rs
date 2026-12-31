//! Compiles functions to WebAssembly, and runs the result.
//!
//! WebAssembly numbers wrap around when they overflow, so all arithmetic goes
//! through small helper functions that check first. When something goes wrong,
//! the program writes down what and where, and then stops.

use crate::ast::{self, Arith, Cmp, Expr, ExprKind, Function, Pos, Project, Stmt, Type};
use crate::interp::{StopKind, Value};
use num_traits::ToPrimitive;
use std::collections::HashMap;
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, ExportKind, ExportSection, FunctionSection, GlobalSection,
    GlobalType, InstructionSink, Module, TypeSection, ValType,
};

/// A name in Kavach cannot contain a dot, so these cannot clash with one.
const STOP_KIND: &str = "kavach.stop_kind";
const STOP_PLACE: &str = "kavach.stop_place";

const OVERFLOW: i32 = 1;
const DIVIDE_BY_ZERO: i32 = 2;

/// The helper functions, in the order they appear in the compiled program.
const STOP: u32 = 0;
const ADD: u32 = 1;
const SUB: u32 = 2;
const MUL: u32 = 3;
const DIV: u32 = 4;
const REM: u32 = 5;
const HELPERS: u32 = 6;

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
    let mut declared = FunctionSection::new();
    let mut exports = ExportSection::new();
    let mut code = CodeSection::new();

    // Types 0 and 1 are shared by the helpers; each user function has its own.
    types.ty().function([ValType::I32; 2], []);
    types.ty().function([ValType::I64, ValType::I64, ValType::I32], [ValType::I64]);
    declared.function(0);
    code.function(&stop_helper());
    for helper in [add_helper(), sub_helper(), mul_helper(), div_helper(), rem_helper()] {
        declared.function(1);
        code.function(&helper);
    }
    let compiled: Vec<&Function> = functions.iter().filter(|f| f.body.is_some()).collect();
    let numbers = compiled.iter().enumerate().map(|(i, f)| (f.name.as_str(), HELPERS + i as u32)).collect();
    let mut places = Vec::new();
    for (i, f) in compiled.into_iter().enumerate() {
        let i = i as u32;
        types.ty().function(f.params.iter().map(|p| wasm_type(&p.ty)), [wasm_type(&f.returns)]);
        declared.function(2 + i);
        exports.export(&f.name, ExportKind::Func, HELPERS + i);
        code.function(&function(f, &numbers, &mut places));
    }

    let mut globals = GlobalSection::new();
    for (i, name) in [STOP_KIND, STOP_PLACE].into_iter().enumerate() {
        globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(0));
        exports.export(name, ExportKind::Global, i as u32);
    }

    let mut module = Module::new();
    module.section(&types).section(&declared).section(&globals).section(&exports).section(&code);
    Binary { bytes: module.finish(), places }
}

fn wasm_type(ty: &Type) -> ValType {
    match ty {
        Type::Int => ValType::I64,
        Type::Bool => ValType::I32,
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
                Stmt::Return { value, .. } => {
                    self.expr(value);
                    self.sink().return_();
                }
            }
        }
        self.vars.truncate(outer);
    }

    /// Write code that leaves the value on the stack.
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(n) => {
                self.sink().i64_const(n.to_i64().expect("the type checker made sure it fits"));
            }
            ExprKind::Bool(b) => {
                self.sink().i32_const(*b as i32);
            }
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
            ExprKind::Implies(..) | ExprKind::Result => unreachable!("only allowed in rules"),
        }
    }

    fn helper(&mut self, helper: u32, pos: Pos) {
        self.places.push((self.f.name.clone(), pos));
        let place = self.places.len() as i32 - 1;
        self.sink().i32_const(place).call(helper);
    }

    fn compare(&mut self, op: Cmp, ty: &Type) {
        let mut c = self.sink();
        match (op, ty) {
            (Cmp::Eq, Type::Int) => c.i64_eq(),
            (Cmp::Ne, Type::Int) => c.i64_ne(),
            (Cmp::Lt, Type::Int) => c.i64_lt_s(),
            (Cmp::Le, Type::Int) => c.i64_le_s(),
            (Cmp::Gt, Type::Int) => c.i64_gt_s(),
            (Cmp::Ge, Type::Int) => c.i64_ge_s(),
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
    store: wasmi::Store<()>,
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
            let mut store = wasmi::Store::new(&engine, ());
            let instance = wasmi::Linker::new(&engine).instantiate_and_start(&mut store, &module)?;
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
        let args: Vec<wasmi::Val> = args
            .iter()
            .map(|v| match v {
                Value::Int(n) => Ok(wasmi::Val::I64(n.to_i64().ok_or("an input does not fit in Int")?)),
                Value::Bool(b) => Ok(wasmi::Val::I32(*b as i32)),
            })
            .collect::<Result<_, &str>>()?;
        self.set(STOP_KIND, 0)?;
        let mut out = [wasmi::Val::I32(0)];
        if let Err(e) = func.call(&mut self.store, &args, &mut out) {
            let kind = match self.get(STOP_KIND)? {
                OVERFLOW => StopKind::Overflow,
                DIVIDE_BY_ZERO => StopKind::DivideByZero,
                _ => return Err(format!("the compiled program crashed: {e}")),
            };
            let place = self.get(STOP_PLACE)?;
            let (function, pos) = self.places.get(place as usize).ok_or("the compiled program stopped at an unknown place")?;
            return Ok(Ending::Stopped(kind, function.clone(), *pos));
        }
        match (&out[0], &f.returns) {
            (wasmi::Val::I64(n), Type::Int) => Ok(Ending::Returned(Value::Int((*n).into()))),
            (wasmi::Val::I32(b @ (0 | 1)), Type::Bool) => Ok(Ending::Returned(Value::Bool(*b == 1))),
            (other, ty) => Err(format!("the compiled program returned {other:?}, which is not {ty}")),
        }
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
