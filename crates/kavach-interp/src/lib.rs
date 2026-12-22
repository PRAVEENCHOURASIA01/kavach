mod csv;
mod date;
mod dec;
mod json;

use dec::{Dec, Fault};
use kavach_check::{CheckResult, Env};
use kavach_syntax::ast::*;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Int(i64),
    Str(Rc<str>),
}

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Dec(Dec),
    Json(Rc<json::Json>),
    Bool(bool),
    Str(Rc<str>),
    Unit,
    List(Rc<Vec<Value>>),
    Map(Rc<BTreeMap<Key, Value>>),
    Variant(Rc<str>, Rc<Vec<Value>>),
    Struct(Rc<str>, Rc<Vec<Value>>),
    Fn(Rc<str>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Failed(String),
    Trapped(String),
}

pub struct Io {
    pub stdout: Vec<u8>,
    pub stdin: Vec<u8>,
    pub stdin_pos: usize,
    pub max_depth: usize,
}

impl Io {
    pub fn new(stdin: &[u8]) -> Self {
        Io {
            stdout: Vec::new(),
            stdin: stdin.to_vec(),
            stdin_pos: 0,
            max_depth: 2000,
        }
    }
}

enum Flow {
    Return(Value),
    Break,
    Continue,
    Trap(String),
}

type R<T> = Result<T, Flow>;

fn trap<T>(msg: &str) -> R<T> {
    Err(Flow::Trap(msg.to_string()))
}

fn overflow<T>() -> R<T> {
    trap("integer overflow")
}

fn decimal(r: Result<Dec, Fault>) -> R<Value> {
    match r {
        Ok(d) => Ok(Value::Dec(d)),
        Err(f) => trap(f.message()),
    }
}

fn json_value(r: Result<Value, String>) -> Value {
    match r {
        Ok(v) => variant("Ok", vec![v]),
        Err(m) => bad_input_value(m),
    }
}

fn bad_input_value(msg: String) -> Value {
    variant(
        "Err",
        vec![variant("BadInput", vec![Value::Str(msg.into())])],
    )
}

fn records_value(r: Result<Vec<Vec<(String, String)>>, String>) -> Value {
    match r {
        Ok(recs) => variant(
            "Ok",
            vec![Value::List(Rc::new(
                recs.into_iter()
                    .map(|r| {
                        Value::Map(Rc::new(
                            r.into_iter()
                                .map(|(k, v)| (Key::Str(k.into()), str_v(&v)))
                                .collect(),
                        ))
                    })
                    .collect(),
            ))],
        ),
        Err(m) => bad_input_value(m),
    }
}

fn csv_value(r: Result<csv::Table, String>) -> Value {
    match r {
        Ok(rows) => variant(
            "Ok",
            vec![Value::List(Rc::new(
                rows.into_iter()
                    .map(|(_, row)| Value::List(Rc::new(row.iter().map(|f| str_v(f)).collect())))
                    .collect(),
            ))],
        ),
        Err(m) => bad_input_value(m),
    }
}

fn dec(v: &Value) -> Dec {
    match v {
        Value::Dec(d) => *d,
        other => panic!("expected Dec, found {other:?}"),
    }
}

pub fn run(program: &Program, checked: &CheckResult, io: &mut Io) -> Outcome {
    let mut it = Interp::new(program, &checked.env, io);
    match it.call_fn("main", Vec::new()) {
        Ok(v) => match v {
            Value::Variant(name, args) if &*name == "Err" => {
                Outcome::Failed(render_error(&args[0]))
            }
            _ => Outcome::Ok,
        },
        Err(Flow::Trap(m)) => Outcome::Trapped(m),
        Err(_) => Outcome::Trapped("control flow escaped main".into()),
    }
}

pub fn render_error(v: &Value) -> String {
    match v {
        Value::Variant(name, args) => match args.first() {
            Some(Value::Str(m)) => format!("{name}({})", kavach_perm::quote(m)),
            _ => format!("{name}"),
        },
        _ => "main returned an invalid error value".into(),
    }
}

struct Interp<'a> {
    fns: HashMap<&'a str, &'a FnDecl>,
    consts: HashMap<&'a str, &'a Expr>,
    env: &'a Env,
    io: &'a mut Io,
    scopes: Vec<HashMap<String, Value>>,
    depth: usize,
}

fn s(v: &Value) -> Rc<str> {
    match v {
        Value::Str(s) => s.clone(),
        other => panic!("expected Str, found {other:?}"),
    }
}

fn int(v: &Value) -> i64 {
    match v {
        Value::Int(n) => *n,
        other => panic!("expected Int, found {other:?}"),
    }
}

fn boolean(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        other => panic!("expected Bool, found {other:?}"),
    }
}

fn list(v: &Value) -> Rc<Vec<Value>> {
    match v {
        Value::List(l) => l.clone(),
        other => panic!("expected List, found {other:?}"),
    }
}

fn map(v: &Value) -> Rc<BTreeMap<Key, Value>> {
    match v {
        Value::Map(m) => m.clone(),
        other => panic!("expected Map, found {other:?}"),
    }
}

fn key(v: &Value) -> Key {
    match v {
        Value::Int(n) => Key::Int(*n),
        Value::Str(s) => Key::Str(s.clone()),
        other => panic!("bad map key {other:?}"),
    }
}

fn unkey(k: &Key) -> Value {
    match k {
        Key::Int(n) => Value::Int(*n),
        Key::Str(s) => Value::Str(s.clone()),
    }
}

fn variant(name: &str, args: Vec<Value>) -> Value {
    Value::Variant(name.into(), Rc::new(args))
}

fn some(v: Value) -> Value {
    variant("Some", vec![v])
}

fn none() -> Value {
    variant("None", vec![])
}

fn str_v(s: &str) -> Value {
    Value::Str(s.into())
}

fn str_list<'x>(parts: impl Iterator<Item = &'x str>) -> Value {
    Value::List(Rc::new(parts.map(str_v).collect()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Holds,
    Broken(Option<String>),
    Trapped(String),
}

fn show(v: &Value) -> String {
    match v {
        Value::Int(n) => n.to_string(),
        Value::Dec(d) => d.render(),
        Value::Bool(b) => b.to_string(),
        Value::Str(s) => kavach_perm::quote(s),
        Value::Unit => "()".into(),
        _ => "a value that cannot be shown".into(),
    }
}

pub fn run_example(
    program: &Program,
    checked: &CheckResult,
    example: &ExampleDecl,
    io: &mut Io,
) -> Verdict {
    let mut it = Interp::new(program, &checked.env, io);
    let result = it.block(&example.body);
    match result {
        Ok(Value::Bool(true)) | Err(Flow::Return(Value::Bool(true))) => Verdict::Holds,
        Ok(_) => Verdict::Broken(it.sides(&example.body)),
        Err(Flow::Return(_)) => Verdict::Broken(None),
        Err(Flow::Trap(m)) => Verdict::Trapped(m),
        Err(_) => Verdict::Trapped("control flow escaped the example".into()),
    }
}

pub fn run_examples(
    program: &Program,
    checked: &CheckResult,
    timeout: std::time::Duration,
) -> Vec<(ExampleDecl, Option<Verdict>)> {
    let examples: Vec<ExampleDecl> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Example(e) => Some(e.clone()),
            _ => None,
        })
        .collect();
    let (tx, rx) = std::sync::mpsc::channel();
    let (program, checked, list) = (program.clone(), checked.clone(), examples.clone());
    std::thread::spawn(move || {
        for e in &list {
            let mut io = Io::new(b"");
            let verdict = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_example(&program, &checked, e, &mut io)
            }))
            .unwrap_or_else(|_| Verdict::Trapped("the interpreter failed".into()));
            if tx.send(verdict).is_err() {
                return;
            }
        }
    });
    let mut out = Vec::new();
    let mut alive = true;
    for e in examples {
        let v = if alive {
            match rx.recv_timeout(timeout) {
                Ok(v) => Some(v),
                Err(_) => {
                    alive = false;
                    let secs = timeout.as_secs();
                    Some(Verdict::Trapped(format!(
                        "did not finish within {secs} second{}",
                        if secs == 1 { "" } else { "s" }
                    )))
                }
            }
        } else {
            None
        };
        out.push((e, v));
    }
    out
}

pub fn verdict_text(v: &Option<Verdict>) -> (bool, String) {
    match v {
        Some(Verdict::Holds) => (true, "holds".into()),
        Some(Verdict::Broken(None)) => (false, "it evaluated to false".into()),
        Some(Verdict::Broken(Some(d))) => (false, format!("it evaluated to false; {d}")),
        Some(Verdict::Trapped(m)) => (false, format!("it stopped: {m}")),
        None => (false, "not run: an earlier example did not finish".into()),
    }
}

pub const EXAMPLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub fn promise_reports(
    program: &Program,
    checked: &CheckResult,
    file: &str,
    source: &str,
) -> Vec<kavach_check::Report> {
    broken_promises(program, checked, EXAMPLE_TIMEOUT)
        .into_iter()
        .map(|diagnostic| kavach_check::Report {
            diagnostic,
            file: file.to_string(),
            text: source.to_string(),
        })
        .collect()
}

pub fn broken_promises(
    program: &Program,
    checked: &CheckResult,
    timeout: std::time::Duration,
) -> Vec<kavach_syntax::Diagnostic> {
    run_examples(program, checked, timeout)
        .into_iter()
        .filter_map(|(e, v)| {
            let (ok, text) = verdict_text(&v);
            (!ok).then(|| {
                kavach_syntax::Diagnostic::new(
                    kavach_syntax::Code::E0501,
                    e.name.span,
                    format!("example \"{}\" does not hold: {text}", e.name.text),
                )
                .with_suggestion(
                    "fix the code the example checks; change the example only if the promise itself is wrong, and tell the user you changed it",
                )
            })
        })
        .collect()
}

fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Dec(x), Value::Dec(y)) => x.cmp(*y) == std::cmp::Ordering::Equal,
        (Value::Unit, Value::Unit) => true,
        other => panic!("equality on {other:?}"),
    }
}

impl<'a> Interp<'a> {
    fn new(program: &'a Program, env: &'a Env, io: &'a mut Io) -> Self {
        let mut fns = HashMap::new();
        let mut consts = HashMap::new();
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    fns.insert(f.name.text.as_str(), f);
                }
                Item::Const(c) => {
                    consts.insert(c.name.text.as_str(), &c.value);
                }
                _ => {}
            }
        }
        Interp {
            fns,
            consts,
            env,
            io,
            scopes: Vec::new(),
            depth: 0,
        }
    }

    fn call_fn(&mut self, name: &str, args: Vec<Value>) -> R<Value> {
        let f = self.fns[name];
        if self.depth >= self.io.max_depth {
            return trap("stack overflow");
        }
        self.depth += 1;
        let mut scope = HashMap::new();
        for (p, a) in f.params.iter().zip(args) {
            scope.insert(p.name.text.clone(), a);
        }
        let saved = std::mem::replace(&mut self.scopes, vec![scope]);
        let result = self.block(&f.body);
        self.scopes = saved;
        self.depth -= 1;
        match result {
            Ok(v) => Ok(v),
            Err(Flow::Return(v)) => Ok(v),
            Err(e) => Err(e),
        }
    }

    fn lookup(&self, name: &str) -> Option<&Value> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn assign(&mut self, name: &str, v: Value) {
        for s in self.scopes.iter_mut().rev() {
            if let Some(slot) = s.get_mut(name) {
                *slot = v;
                return;
            }
        }
        panic!("assignment to unknown {name}");
    }

    fn bind(&mut self, name: &str, v: Value) {
        self.scopes
            .last_mut()
            .expect("scope")
            .insert(name.to_string(), v);
    }

    fn sides(&mut self, b: &Block) -> Option<String> {
        let Some(Expr {
            kind: ExprKind::Binary { op, lhs, rhs },
            ..
        }) = b.tail.as_deref()
        else {
            return None;
        };
        if !matches!(
            op,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        ) {
            return None;
        }
        self.scopes.push(HashMap::new());
        let mut run = || -> R<(Value, Value)> {
            for st in &b.stmts {
                self.stmt(st)?;
            }
            Ok((self.expr(lhs)?, self.expr(rhs)?))
        };
        let r = run();
        self.scopes.pop();
        let (l, r) = r.ok()?;
        Some(format!(
            "the left side of `{}` is {}, the right side is {}",
            op.text(),
            show(&l),
            show(&r)
        ))
    }

    fn block(&mut self, b: &Block) -> R<Value> {
        self.scopes.push(HashMap::new());
        let r = self.block_inner(b);
        self.scopes.pop();
        r
    }

    fn block_inner(&mut self, b: &Block) -> R<Value> {
        for st in &b.stmts {
            self.stmt(st)?;
        }
        match &b.tail {
            Some(e) => self.expr(e),
            None => Ok(Value::Unit),
        }
    }

    fn body(&mut self, b: &Block) -> R<()> {
        match self.block(b) {
            Ok(_) | Err(Flow::Continue) => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn stmt(&mut self, st: &Stmt) -> R<()> {
        match &st.kind {
            StmtKind::Let { target, value, .. } => {
                let v = self.expr(value)?;
                if let LetTarget::Name(n) = target {
                    self.bind(&n.text, v);
                }
            }
            StmtKind::Var { name, value, .. } => {
                let v = self.expr(value)?;
                self.bind(&name.text, v);
            }
            StmtKind::Assign { name, value } => {
                let v = self.expr(value)?;
                self.assign(&name.text, v);
            }
            StmtKind::Expr { expr, .. } => {
                self.expr(expr)?;
            }
            StmtKind::While { cond, body } => loop {
                if !boolean(&self.expr(cond)?) {
                    break;
                }
                match self.body(body) {
                    Ok(()) => {}
                    Err(Flow::Break) => break,
                    Err(e) => return Err(e),
                }
            },
            StmtKind::For { var, iter, body } => {
                let xs = list(&self.expr(iter)?);
                for x in xs.iter() {
                    self.scopes.push(HashMap::new());
                    self.bind(&var.text, x.clone());
                    let r = self.body(body);
                    self.scopes.pop();
                    match r {
                        Ok(()) => {}
                        Err(Flow::Break) => break,
                        Err(e) => return Err(e),
                    }
                }
            }
            StmtKind::Return { value } => {
                let v = self.expr(value)?;
                return Err(Flow::Return(v));
            }
            StmtKind::Break => return Err(Flow::Break),
            StmtKind::Continue => return Err(Flow::Continue),
        }
        Ok(())
    }

    fn expr(&mut self, e: &Expr) -> R<Value> {
        match &e.kind {
            ExprKind::Int(n) => Ok(Value::Int(*n)),
            ExprKind::Dec(t) => {
                let (m, s) =
                    kavach_syntax::lexer::decimal_parts(t).expect("checked decimal literal");
                Ok(Value::Dec(Dec { m, s }))
            }
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Unit => Ok(Value::Unit),
            ExprKind::Str(t) => Ok(str_v(t)),
            ExprKind::Paren(inner) => self.expr(inner),
            ExprKind::Name(n) => {
                if let Some(v) = self.lookup(n) {
                    return Ok(v.clone());
                }
                if let Some(c) = self.consts.get(n.as_str()).copied() {
                    return self.expr(c);
                }
                Ok(Value::Fn(n.as_str().into()))
            }
            ExprKind::TypeName(n) => Ok(variant(n, vec![])),
            ExprKind::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for i in items {
                    out.push(self.expr(i)?);
                }
                Ok(Value::List(Rc::new(out)))
            }
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs),
            ExprKind::Unary { op, expr } => {
                let v = self.expr(expr)?;
                match op {
                    UnOp::Neg if matches!(v, Value::Dec(_)) => Ok(Value::Dec(dec(&v).neg())),
                    UnOp::Neg => match int(&v).checked_neg() {
                        Some(n) => Ok(Value::Int(n)),
                        None => overflow(),
                    },
                    UnOp::Not => Ok(Value::Bool(!boolean(&v))),
                }
            }
            ExprKind::Call { callee, args } => self.call(callee, args),
            ExprKind::Field { expr, name } => {
                let v = self.expr(expr)?;
                Ok(self.field(&v, &name.text))
            }
            ExprKind::Try(inner) => {
                let v = self.expr(inner)?;
                match &v {
                    Value::Variant(n, args) if &**n == "Ok" || &**n == "Some" => {
                        Ok(args[0].clone())
                    }
                    _ => Err(Flow::Return(v)),
                }
            }
            ExprKind::If { cond, then, els } => {
                if boolean(&self.expr(cond)?) {
                    self.block(then)
                } else {
                    match els {
                        None => Ok(Value::Unit),
                        Some(Else::Block(b)) => self.block(b),
                        Some(Else::If(nested)) => self.expr(nested),
                    }
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let v = self.expr(scrutinee)?;
                for arm in arms {
                    let mut binds = Vec::new();
                    if matches(&arm.pattern, &v, &mut binds) {
                        self.scopes.push(binds.into_iter().collect());
                        let r = self.expr(&arm.body);
                        self.scopes.pop();
                        return r;
                    }
                }
                panic!("non-exhaustive match at run time")
            }
            ExprKind::Block(b) => self.block(b),
        }
    }

    fn field(&self, v: &Value, name: &str) -> Value {
        match v {
            Value::Struct(sname, fields) => {
                let idx = if &**sname == "HttpResponse" {
                    kavach_check::builtins::HTTP_RESPONSE_FIELDS
                        .iter()
                        .position(|f| *f == name)
                        .expect("field")
                } else {
                    self.env.structs[&**sname]
                        .iter()
                        .position(|(f, _)| f == name)
                        .expect("field")
                };
                fields[idx].clone()
            }
            other => panic!("field access on {other:?}"),
        }
    }

    fn binary(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr) -> R<Value> {
        let l = self.expr(lhs)?;
        match op {
            BinOp::And => {
                return if boolean(&l) {
                    self.expr(rhs)
                } else {
                    Ok(Value::Bool(false))
                };
            }
            BinOp::Or => {
                return if boolean(&l) {
                    Ok(Value::Bool(true))
                } else {
                    self.expr(rhs)
                };
            }
            _ => {}
        }
        let r = self.expr(rhs)?;
        if let (Value::Dec(x), Value::Dec(y)) = (&l, &r) {
            let (x, y) = (*x, *y);
            let order = x.cmp(y);
            return match op {
                BinOp::Add => decimal(x.add(y)),
                BinOp::Sub => decimal(x.sub(y)),
                BinOp::Mul => decimal(x.mul(y)),
                BinOp::Eq => Ok(Value::Bool(order.is_eq())),
                BinOp::Ne => Ok(Value::Bool(order.is_ne())),
                BinOp::Lt => Ok(Value::Bool(order.is_lt())),
                BinOp::Le => Ok(Value::Bool(order.is_le())),
                BinOp::Gt => Ok(Value::Bool(order.is_gt())),
                BinOp::Ge => Ok(Value::Bool(order.is_ge())),
                other => panic!("{other:?} on Dec values"),
            };
        }
        let arith = |f: fn(i64, i64) -> Option<i64>| match f(int(&l), int(&r)) {
            Some(n) => Ok(Value::Int(n)),
            None => overflow(),
        };
        match op {
            BinOp::Add => arith(i64::checked_add),
            BinOp::Sub => arith(i64::checked_sub),
            BinOp::Mul => arith(i64::checked_mul),
            BinOp::Div => {
                if int(&r) == 0 {
                    return trap("division by zero");
                }
                arith(i64::checked_div)
            }
            BinOp::Rem => {
                if int(&r) == 0 {
                    return trap("division by zero");
                }
                Ok(Value::Int(int(&l).wrapping_rem(int(&r))))
            }
            BinOp::Concat => Ok(Value::Str(format!("{}{}", s(&l), s(&r)).into())),
            BinOp::Eq => Ok(Value::Bool(equal(&l, &r))),
            BinOp::Ne => Ok(Value::Bool(!equal(&l, &r))),
            BinOp::Lt => Ok(Value::Bool(int(&l) < int(&r))),
            BinOp::Le => Ok(Value::Bool(int(&l) <= int(&r))),
            BinOp::Gt => Ok(Value::Bool(int(&l) > int(&r))),
            BinOp::Ge => Ok(Value::Bool(int(&l) >= int(&r))),
            BinOp::And | BinOp::Or => unreachable!(),
        }
    }

    fn args(&mut self, args: &[Arg]) -> R<Vec<Value>> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            out.push(self.expr(&a.value)?);
        }
        Ok(out)
    }

    fn call_value(&mut self, f: &Value, args: Vec<Value>) -> R<Value> {
        match f {
            Value::Fn(name) => self.call_fn(name, args),
            other => panic!("call of {other:?}"),
        }
    }

    fn call(&mut self, callee: &Expr, args: &[Arg]) -> R<Value> {
        match &callee.kind {
            ExprKind::Field { expr: target, name } => {
                if let ExprKind::Name(m) = &target.kind
                    && self.lookup(m).is_none()
                    && kavach_check::builtins::MODULES.contains(&m.as_str())
                {
                    let vals = self.args(args)?;
                    return self.builtin(m, &name.text, vals);
                }
                let t = self.expr(target)?;
                let f = self.field(&t, &name.text);
                let vals = self.args(args)?;
                self.call_value(&f, vals)
            }
            ExprKind::Name(n) => {
                if let Some(v) = self.lookup(n).cloned() {
                    let vals = self.args(args)?;
                    return self.call_value(&v, vals);
                }
                let vals = self.args(args)?;
                self.call_fn(n, vals)
            }
            ExprKind::TypeName(n) => {
                let vals = self.args(args)?;
                if self.env.structs.contains_key(n) || n == "HttpResponse" {
                    Ok(Value::Struct(n.as_str().into(), Rc::new(vals)))
                } else {
                    Ok(variant(n, vals))
                }
            }
            _ => {
                let f = self.expr(callee)?;
                let vals = self.args(args)?;
                self.call_value(&f, vals)
            }
        }
    }

    fn builtin(&mut self, module: &str, function: &str, a: Vec<Value>) -> R<Value> {
        let v = match (module, function) {
            ("str", "len") => Value::Int(s(&a[0]).chars().count() as i64),
            ("str", "concat") => Value::Str(format!("{}{}", s(&a[0]), s(&a[1])).into()),
            ("str", "contains") => Value::Bool(s(&a[0]).contains(&*s(&a[1]))),
            ("str", "starts_with") => Value::Bool(s(&a[0]).starts_with(&*s(&a[1]))),
            ("str", "ends_with") => Value::Bool(s(&a[0]).ends_with(&*s(&a[1]))),
            ("str", "split") => {
                let t = s(&a[0]);
                let sep = s(&a[1]);
                str_list(t.split(&*sep))
            }
            ("str", "lines") => {
                let t = s(&a[0]);
                let mut parts: Vec<&str> = t.split('\n').collect();
                if parts.last() == Some(&"") {
                    parts.pop();
                }
                str_list(parts.into_iter())
            }
            ("str", "words") => {
                let t = s(&a[0]);
                str_list(t.split_whitespace())
            }
            ("str", "trim") => str_v(s(&a[0]).trim()),
            ("str", "upper") => Value::Str(
                s(&a[0])
                    .chars()
                    .flat_map(char::to_uppercase)
                    .collect::<String>()
                    .into(),
            ),
            ("str", "lower") => Value::Str(
                s(&a[0])
                    .chars()
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
                    .into(),
            ),
            ("str", "join") => {
                let parts: Vec<String> = list(&a[0]).iter().map(|x| s(x).to_string()).collect();
                Value::Str(parts.join(&*s(&a[1])).into())
            }
            ("str", "slice") => {
                let chars: Vec<char> = s(&a[0]).chars().collect();
                let (from, to) = (int(&a[1]), int(&a[2]));
                if from < 0 || to < from || to > chars.len() as i64 {
                    none()
                } else {
                    some(Value::Str(
                        chars[from as usize..to as usize]
                            .iter()
                            .collect::<String>()
                            .into(),
                    ))
                }
            }
            ("int", "to_str") => Value::Str(int(&a[0]).to_string().into()),
            ("dec", "parse") => {
                let t = s(&a[0]);
                match Dec::parse(&t) {
                    Some(d) => variant("Ok", vec![Value::Dec(d)]),
                    None => variant(
                        "Err",
                        vec![variant(
                            "BadInput",
                            vec![Value::Str(format!("invalid decimal: {t}").into())],
                        )],
                    ),
                }
            }
            ("dec", "to_str") => Value::Str(dec(&a[0]).render().into()),
            ("dec", "from_int") => Value::Dec(Dec::from_int(int(&a[0]))),
            ("dec", "to_int") => match dec(&a[0]).to_int() {
                Some(n) => Value::Int(n),
                None => return overflow(),
            },
            ("dec", "round") => return decimal(dec(&a[0]).round(int(&a[1]))),
            ("dec", "div") => return decimal(dec(&a[0]).div(dec(&a[1]), int(&a[2]))),
            ("dec", "abs") => Value::Dec(dec(&a[0]).abs()),
            ("csv", "parse") => csv_value(csv::table(&s(&a[0]), ',')),
            ("csv", "parse_sep") => {
                csv_value(csv::separator(&s(&a[1])).and_then(|c| csv::table(&s(&a[0]), c)))
            }
            ("csv", "records") => records_value(csv::records(&s(&a[0]), ',')),
            ("csv", "records_sep") => {
                records_value(csv::separator(&s(&a[1])).and_then(|c| csv::records(&s(&a[0]), c)))
            }
            ("date", "parse") => match date::parse(&s(&a[0])) {
                Some(d) => variant("Ok", vec![Value::Int(d)]),
                None => {
                    bad_input_value(format!("invalid date: {} (expected YYYY-MM-DD)", s(&a[0])))
                }
            },
            ("date", "to_str") => str_v(&date::render(int(&a[0]))),
            ("date", "new") => {
                let (y, m, d) = (int(&a[0]), int(&a[1]), int(&a[2]));
                match date::from_parts(y, m, d) {
                    Some(n) => variant("Ok", vec![Value::Int(n)]),
                    None => bad_input_value(format!("invalid date: year {y}, month {m}, day {d}")),
                }
            }
            ("date", "year") => Value::Int(date::parts(int(&a[0])).0),
            ("date", "month") => Value::Int(date::parts(int(&a[0])).1),
            ("date", "day") => Value::Int(date::parts(int(&a[0])).2),
            ("date", "weekday") => Value::Int(date::weekday(int(&a[0]))),
            ("date", "add_days") => match int(&a[0]).checked_add(int(&a[1])) {
                Some(n) if date::in_range(n) => Value::Int(n),
                _ => return trap(date::OUT_OF_RANGE),
            },
            ("date", "add_months") => match date::add_months(int(&a[0]), int(&a[1])) {
                Some(n) => Value::Int(n),
                None => return trap(date::OUT_OF_RANGE),
            },
            ("date", "days_between") => Value::Int(int(&a[1]) - int(&a[0])),
            ("date", "from_ms") => match date::from_ms(int(&a[0])) {
                Some(n) => Value::Int(n),
                None => return trap(date::OUT_OF_RANGE),
            },
            ("date", "to_ms") => Value::Int(date::to_ms(int(&a[0]))),
            ("date", "parse_datetime") => match date::parse_datetime(&s(&a[0])) {
                Some(ms) => variant("Ok", vec![Value::Int(ms)]),
                None => bad_input_value(format!(
                    "invalid date and time: {} (expected YYYY-MM-DDTHH:MM:SS with Z or an offset such as +05:30)",
                    s(&a[0])
                )),
            },
            ("date", "format_datetime") => match date::format_datetime(int(&a[0])) {
                Some(t) => str_v(&t),
                None => return trap(date::OUT_OF_RANGE),
            },
            ("json", "parse") => json_value(json::parse(&s(&a[0]))),
            ("json", "to_str" | "pretty") => {
                let mut out = String::new();
                json::render(&a[0], if function == "pretty" { 2 } else { 0 }, 0, &mut out);
                Value::Str(out.into())
            }
            ("json", "kind") => str_v(json::kind(json::node(&a[0]))),
            ("json", "get") => json_value(json::get(&a[0], &s(&a[1]))),
            ("json", "at") => json_value(json::at(&a[0], int(&a[1]))),
            ("json", "has") => Value::Bool(json::has(&a[0], &s(&a[1]))),
            ("json", "as_str") => json_value(json::read(&a[0], "a string")),
            ("json", "as_bool") => json_value(json::read(&a[0], "a boolean")),
            ("json", "as_list") => json_value(json::read(&a[0], "an array")),
            ("json", "as_map") => json_value(json::read(&a[0], "an object")),
            ("json", "as_int") => json_value(json::as_int(&a[0])),
            ("json", "as_dec") => json_value(json::as_dec(&a[0])),
            ("json", "null") => json::leaf(json::Node::Null),
            ("json", "bool") => json::leaf(json::Node::Bool(boolean(&a[0]))),
            ("json", "int") => json::leaf(json::Node::Num(int(&a[0]).to_string().into())),
            ("json", "dec") => json::leaf(json::Node::Num(dec(&a[0]).render().into())),
            ("json", "string") => json::leaf(json::Node::Str(s(&a[0]))),
            ("json", "array") => match json::container(json::Node::Arr(list(&a[0]))) {
                Some(v) => v,
                None => return trap(json::TOO_DEEP),
            },
            ("json", "object") => match json::container(json::Node::Obj(map(&a[0]))) {
                Some(v) => v,
                None => return trap(json::TOO_DEEP),
            },
            ("csv", "to_str") => {
                let rows: Vec<Vec<String>> = list(&a[0])
                    .iter()
                    .map(|r| list(r).iter().map(|f| s(f).to_string()).collect())
                    .collect();
                Value::Str(csv::render(&rows).into())
            }
            ("int", "parse") => {
                let t = s(&a[0]);
                match t.parse::<i64>() {
                    Ok(n) => variant("Ok", vec![Value::Int(n)]),
                    Err(_) => variant(
                        "Err",
                        vec![variant(
                            "BadInput",
                            vec![Value::Str(format!("invalid integer: {t}").into())],
                        )],
                    ),
                }
            }
            ("list", "len") => Value::Int(list(&a[0]).len() as i64),
            ("list", "get") => {
                let xs = list(&a[0]);
                let i = int(&a[1]);
                if i < 0 || i >= xs.len() as i64 {
                    none()
                } else {
                    some(xs[i as usize].clone())
                }
            }
            ("list", "push") => {
                let mut xs = (*list(&a[0])).clone();
                xs.push(a[1].clone());
                Value::List(Rc::new(xs))
            }
            ("list", "concat") => {
                let mut xs = (*list(&a[0])).clone();
                xs.extend(list(&a[1]).iter().cloned());
                Value::List(Rc::new(xs))
            }
            ("list", "range") => {
                let (from, to) = (int(&a[0]), int(&a[1]));
                if to <= from {
                    Value::List(Rc::new(Vec::new()))
                } else {
                    match to.checked_sub(from) {
                        Some(n) if n <= (1 << 27) => {}
                        _ => return trap("out of memory"),
                    }
                    Value::List(Rc::new((from..to).map(Value::Int).collect()))
                }
            }
            ("list", "sort") if matches!(list(&a[0]).first(), Some(Value::Dec(_))) => {
                let mut xs = (*list(&a[0])).clone();
                xs.sort_by(|x, y| dec(x).cmp(dec(y)));
                Value::List(Rc::new(xs))
            }
            ("list", "sort") => {
                let mut xs = (*list(&a[0])).clone();
                xs.sort_by_key(key);
                Value::List(Rc::new(xs))
            }
            ("list", "reverse") => {
                let mut xs = (*list(&a[0])).clone();
                xs.reverse();
                Value::List(Rc::new(xs))
            }
            ("map", "empty") => Value::Map(Rc::new(BTreeMap::new())),
            ("map", "get") => match map(&a[0]).get(&key(&a[1])) {
                Some(v) => some(v.clone()),
                None => none(),
            },
            ("map", "has") => Value::Bool(map(&a[0]).contains_key(&key(&a[1]))),
            ("map", "set") => {
                let mut m = (*map(&a[0])).clone();
                m.insert(key(&a[1]), a[2].clone());
                Value::Map(Rc::new(m))
            }
            ("map", "remove") => {
                let mut m = (*map(&a[0])).clone();
                m.remove(&key(&a[1]));
                Value::Map(Rc::new(m))
            }
            ("map", "keys") => Value::List(Rc::new(map(&a[0]).keys().map(unkey).collect())),
            ("stdout", "print") | ("stdout", "println") => {
                self.io.stdout.extend_from_slice(s(&a[0]).as_bytes());
                if function == "println" {
                    self.io.stdout.push(b'\n');
                }
                Value::Unit
            }
            ("stdin", "read_line") => {
                let rest = &self.io.stdin[self.io.stdin_pos..];
                if rest.is_empty() {
                    none()
                } else {
                    let end = rest.iter().position(|b| *b == b'\n');
                    let (line, used) = match end {
                        Some(i) => (&rest[..i], i + 1),
                        None => (rest, rest.len()),
                    };
                    let text = String::from_utf8_lossy(line).into_owned();
                    self.io.stdin_pos += used;
                    some(Value::Str(text.into()))
                }
            }
            ("stdin", "read_all") => {
                let rest = &self.io.stdin[self.io.stdin_pos..];
                let text = String::from_utf8_lossy(rest).into_owned();
                self.io.stdin_pos = self.io.stdin.len();
                Value::Str(text.into())
            }
            (m, f) => {
                return trap(&format!(
                    "{m}.{f} is not supported by the reference interpreter"
                ));
            }
        };
        Ok(v)
    }
}

fn matches(p: &Pattern, v: &Value, binds: &mut Vec<(String, Value)>) -> bool {
    match (&p.kind, v) {
        (PatternKind::Wildcard, _) | (PatternKind::Unit, _) => true,
        (PatternKind::Bind(n), _) => {
            binds.push((n.clone(), v.clone()));
            true
        }
        (PatternKind::Int(n), Value::Int(m)) => n == m,
        (PatternKind::Bool(b), Value::Bool(c)) => b == c,
        (PatternKind::Str(t), Value::Str(u)) => t.as_str() == &**u,
        (PatternKind::Variant { name, args }, Value::Variant(vn, vals)) => {
            if name.text.as_str() != &**vn {
                return false;
            }
            args.iter()
                .zip(vals.iter())
                .all(|(p, v)| matches(p, v, binds))
        }
        _ => false,
    }
}
