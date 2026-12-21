use kavach_check::types::Ty;
use kavach_check::{CheckResult, Env};
use kavach_perm::abi::{self, HOST_MODULE, RT_FNS, RT_MODULE};
use kavach_perm::{Kind, Permission};
use kavach_syntax::Span;
use kavach_syntax::ast::*;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, DataCountSection, DataSection, ElementSection, Elements,
    EntityType, ExportKind, ExportSection, Function, FunctionSection, GlobalSection, GlobalType,
    ImportSection, Instruction, MemArg, MemArgTarget, MemoryType, Module, NameMap, NameSection,
    RefType, TableSection, TableType, TypeSection, ValType,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Label {
    Plain,
    Break,
    Continue,
}

pub fn compile(program: &Program, checked: &CheckResult) -> Result<Vec<u8>, String> {
    if !checked.diagnostics.is_empty() {
        return Err("the program has diagnostics; fix them before building".to_string());
    }
    let mut g = Gen::new(program, &checked.env, &checked.types);
    let bytes = g.module()?;
    wasmparser::validate(&bytes).map_err(|e| format!("internal error: invalid module: {e}"))?;
    Ok(bytes)
}

struct Gen<'a> {
    program: &'a Program,
    env: &'a Env,
    types: &'a HashMap<Span, Ty>,
    consts: HashMap<String, &'a Expr>,
    tags: HashMap<String, i64>,
    fn_idx: HashMap<String, u32>,
    rt_idx: HashMap<&'static str, u32>,
    host_idx: HashMap<&'static str, u32>,
    trap_idx: u32,
    sigs: Vec<(usize, bool)>,
    slots: Vec<u32>,
    slot_of: HashMap<String, i64>,
    lits: Vec<Vec<u8>>,
    lit_of: HashMap<Vec<u8>, u32>,
    code: Vec<Instruction<'static>>,
    n_params: u32,
    extra: u32,
    scopes: Vec<HashMap<String, u32>>,
    labels: Vec<Label>,
    needs: Vec<Permission>,
}

fn mem(word: u32) -> MemArg {
    MemArg {
        offset: 8 * u64::from(word),
        align: 3,
        target: MemArgTarget::Memory(0),
        ordering: None,
    }
}

impl<'a> Gen<'a> {
    fn new(program: &'a Program, env: &'a Env, types: &'a HashMap<Span, Ty>) -> Self {
        let mut consts = HashMap::new();
        let mut tags = HashMap::new();
        tags.insert("Some".to_string(), abi::TAG_SOME);
        tags.insert("None".to_string(), abi::TAG_NONE);
        tags.insert("Ok".to_string(), abi::TAG_OK);
        tags.insert("Err".to_string(), abi::TAG_ERR);
        for (i, v) in abi::ERROR_VARIANTS.iter().enumerate() {
            tags.insert(v.to_string(), i as i64);
        }
        for item in &program.items {
            match item {
                Item::Const(c) => {
                    consts.insert(c.name.text.clone(), &c.value);
                }
                Item::Enum(e) => {
                    for (i, v) in e.variants.iter().enumerate() {
                        tags.insert(v.name.text.clone(), i as i64);
                    }
                }
                _ => {}
            }
        }
        Gen {
            program,
            env,
            types,
            consts,
            tags,
            fn_idx: HashMap::new(),
            rt_idx: HashMap::new(),
            host_idx: HashMap::new(),
            trap_idx: 0,
            sigs: Vec::new(),
            slots: Vec::new(),
            slot_of: HashMap::new(),
            lits: Vec::new(),
            lit_of: HashMap::new(),
            code: Vec::new(),
            n_params: 0,
            extra: 0,
            scopes: Vec::new(),
            labels: Vec::new(),
            needs: Vec::new(),
        }
    }

    fn sig(&mut self, params: usize, ret: bool) -> u32 {
        if let Some(i) = self.sigs.iter().position(|s| *s == (params, ret)) {
            return i as u32;
        }
        self.sigs.push((params, ret));
        (self.sigs.len() - 1) as u32
    }

    fn fns(&self) -> Vec<&'a FnDecl> {
        self.program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fn(f) => Some(f),
                _ => None,
            })
            .collect()
    }

    fn module(&mut self) -> Result<Vec<u8>, String> {
        let mut imports = ImportSection::new();
        let mut names = NameMap::new();
        let mut func_types = Vec::new();
        imports.import(
            RT_MODULE,
            "memory",
            EntityType::Memory(MemoryType {
                minimum: 1,
                maximum: None,
                memory64: false,
                shared: false,
                page_size_log2: None,
            }),
        );
        let mut next = 0u32;
        for (name, arity) in RT_FNS {
            let t = self.sig(*arity, true);
            imports.import(RT_MODULE, name, EntityType::Function(t));
            self.rt_idx.insert(name, next);
            names.append(next, &format!("rt.{name}"));
            next += 1;
        }
        let t = self.sig(1, false);
        imports.import(HOST_MODULE, abi::TRAP_FN, EntityType::Function(t));
        self.trap_idx = next;
        names.append(next, "kavach.trap");
        next += 1;
        let kinds: BTreeSet<Kind> = self
            .env
            .fns
            .values()
            .flat_map(|s| s.needs.iter().map(|p| p.kind))
            .collect();
        for h in abi::HOST_FNS {
            if h.kind.is_some_and(|k| kinds.contains(&k)) {
                let t = self.sig(h.params, true);
                imports.import(HOST_MODULE, h.name, EntityType::Function(t));
                self.host_idx.insert(h.name, next);
                names.append(next, &format!("kavach.{}", h.name));
                next += 1;
            }
        }
        let fns = self.fns();
        for f in &fns {
            self.fn_idx.insert(f.name.text.clone(), next);
            names.append(next, &f.name.text);
            func_types.push(self.sig(f.params.len(), true));
            next += 1;
        }
        let run_idx = next;
        names.append(run_idx, "run");
        func_types.push(self.sig(0, true));

        let mut code = CodeSection::new();
        for f in &fns {
            let body = self.function(f)?;
            code.function(&body);
        }
        let main_result = matches!(
            self.env.fns.get("main").map(|s| &s.ret),
            Some(Ty::Result(_, _))
        );
        let main_idx = *self
            .fn_idx
            .get("main")
            .ok_or_else(|| "the program has no main function".to_string())?;
        code.function(&self.run(main_idx, main_result));

        let mut module = Module::new();
        let mut types = TypeSection::new();
        for (params, ret) in &self.sigs {
            let ps = vec![ValType::I64; *params];
            let rs = if *ret { vec![ValType::I64] } else { vec![] };
            types.ty().function(ps, rs);
        }
        module.section(&types);
        module.section(&imports);
        let mut functions = FunctionSection::new();
        for t in &func_types {
            functions.function(*t);
        }
        module.section(&functions);
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            minimum: self.slots.len() as u64,
            maximum: Some(self.slots.len() as u64),
            table64: false,
            shared: false,
        });
        module.section(&tables);
        let mut globals = GlobalSection::new();
        for _ in &self.lits {
            globals.global(
                GlobalType {
                    val_type: ValType::I64,
                    mutable: true,
                    shared: false,
                },
                &ConstExpr::i64_const(0),
            );
        }
        module.section(&globals);
        let mut exports = ExportSection::new();
        exports.export("run", ExportKind::Func, run_idx);
        module.section(&exports);
        if !self.slots.is_empty() {
            let mut elements = ElementSection::new();
            elements.active(
                Some(0),
                &ConstExpr::i32_const(0),
                Elements::Functions(Cow::Borrowed(&self.slots)),
            );
            module.section(&elements);
        }
        module.section(&DataCountSection {
            count: self.lits.len() as u32,
        });
        module.section(&code);
        let mut data = DataSection::new();
        for l in &self.lits {
            data.passive(l.iter().copied());
        }
        module.section(&data);
        let mut name_section = NameSection::new();
        name_section.functions(&names);
        module.section(&name_section);
        Ok(module.finish())
    }

    fn run(&mut self, main_idx: u32, main_result: bool) -> Function {
        let mut f = Function::new([(1, ValType::I64)]);
        for (i, l) in self.lits.iter().enumerate() {
            let len = l.len() as i64;
            f.instruction(&Instruction::I64Const(len));
            f.instruction(&Instruction::Call(self.rt_idx["str_alloc"]));
            f.instruction(&Instruction::GlobalSet(i as u32));
            f.instruction(&Instruction::GlobalGet(i as u32));
            f.instruction(&Instruction::I32WrapI64);
            f.instruction(&Instruction::I32Const(8));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(0));
            f.instruction(&Instruction::I32Const(len as i32));
            f.instruction(&Instruction::MemoryInit {
                mem: 0,
                data_index: i as u32,
            });
            f.instruction(&Instruction::DataDrop(i as u32));
        }
        f.instruction(&Instruction::Call(main_idx));
        if main_result {
            f.instruction(&Instruction::LocalTee(0));
            f.instruction(&Instruction::I32WrapI64);
            f.instruction(&Instruction::I64Load(mem(0)));
            f.instruction(&Instruction::I64Eqz);
            f.instruction(&Instruction::If(BlockType::Result(ValType::I64)));
            f.instruction(&Instruction::I64Const(0));
            f.instruction(&Instruction::Else);
            f.instruction(&Instruction::LocalGet(0));
            f.instruction(&Instruction::I32WrapI64);
            f.instruction(&Instruction::I64Load(mem(1)));
            f.instruction(&Instruction::End);
        } else {
            f.instruction(&Instruction::Drop);
            f.instruction(&Instruction::I64Const(0));
        }
        f.instruction(&Instruction::End);
        f
    }

    fn function(&mut self, f: &FnDecl) -> Result<Function, String> {
        self.code.clear();
        self.n_params = f.params.len() as u32;
        self.extra = 0;
        self.labels.clear();
        let mut scope = HashMap::new();
        for (i, p) in f.params.iter().enumerate() {
            scope.insert(p.name.text.clone(), i as u32);
        }
        self.scopes = vec![scope];
        self.needs = self
            .env
            .fns
            .get(&f.name.text)
            .map(|s| s.needs.clone())
            .unwrap_or_default();
        self.block(&f.body);
        self.i(Instruction::End);
        let mut func = Function::new([(self.extra, ValType::I64)]);
        for ins in &self.code {
            func.instruction(ins);
        }
        Ok(func)
    }

    fn i(&mut self, ins: Instruction<'static>) {
        self.code.push(ins);
    }

    fn local(&mut self) -> u32 {
        let l = self.n_params + self.extra;
        self.extra += 1;
        l
    }

    fn lookup(&self, name: &str) -> Option<u32> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }

    fn bind(&mut self, name: &str) -> u32 {
        let l = self.local();
        self.scopes
            .last_mut()
            .expect("scope")
            .insert(name.to_string(), l);
        l
    }

    fn lit(&mut self, s: &str) -> u32 {
        let key = s.as_bytes().to_vec();
        if let Some(i) = self.lit_of.get(&key) {
            return *i;
        }
        self.lits.push(key.clone());
        let i = (self.lits.len() - 1) as u32;
        self.lit_of.insert(key, i);
        i
    }

    fn rt(&mut self, name: &str) {
        let idx = *self
            .rt_idx
            .get(name)
            .unwrap_or_else(|| panic!("missing runtime function {name}"));
        self.i(Instruction::Call(idx));
    }

    fn trap(&mut self, code: i64) {
        self.i(Instruction::I64Const(code));
        self.i(Instruction::Call(self.trap_idx));
        self.i(Instruction::Unreachable);
    }

    fn load(&mut self, word: u32) {
        self.i(Instruction::I32WrapI64);
        self.i(Instruction::I64Load(mem(word)));
    }

    fn depth(&self, target: usize) -> u32 {
        (self.labels.len() - 1 - target) as u32
    }

    fn innermost(&self, label: Label) -> u32 {
        let pos = self
            .labels
            .iter()
            .rposition(|l| *l == label)
            .expect("loop label");
        self.depth(pos)
    }

    fn open(&mut self, ins: Instruction<'static>, label: Label) -> usize {
        self.i(ins);
        self.labels.push(label);
        self.labels.len() - 1
    }

    fn close(&mut self) {
        self.i(Instruction::End);
        self.labels.pop();
    }

    fn slot(&mut self, name: &str) -> i64 {
        if let Some(s) = self.slot_of.get(name) {
            return *s;
        }
        self.slots.push(self.fn_idx[name]);
        let s = (self.slots.len() - 1) as i64;
        self.slot_of.insert(name.to_string(), s);
        s
    }

    fn block(&mut self, b: &Block) {
        self.scopes.push(HashMap::new());
        for s in &b.stmts {
            self.stmt(s);
        }
        match &b.tail {
            Some(e) => self.expr(e),
            None => self.i(Instruction::I64Const(0)),
        }
        self.scopes.pop();
    }

    fn body(&mut self, b: &Block) {
        self.block(b);
        self.i(Instruction::Drop);
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let { target, value, .. } => {
                self.expr(value);
                match target {
                    LetTarget::Name(n) => {
                        let l = self.bind(&n.text);
                        self.i(Instruction::LocalSet(l));
                    }
                    LetTarget::Discard(_) => self.i(Instruction::Drop),
                }
            }
            StmtKind::Var { name, value, .. } => {
                self.expr(value);
                let l = self.bind(&name.text);
                self.i(Instruction::LocalSet(l));
            }
            StmtKind::Assign { name, value } => {
                self.expr(value);
                let l = self.lookup(&name.text).expect("assigned variable");
                self.i(Instruction::LocalSet(l));
            }
            StmtKind::Expr { expr, .. } => {
                self.expr(expr);
                self.i(Instruction::Drop);
            }
            StmtKind::While { cond, body } => {
                self.open(Instruction::Block(BlockType::Empty), Label::Break);
                self.open(Instruction::Loop(BlockType::Empty), Label::Plain);
                self.expr(cond);
                self.i(Instruction::I64Eqz);
                self.i(Instruction::BrIf(1));
                self.open(Instruction::Block(BlockType::Empty), Label::Continue);
                self.body(body);
                self.close();
                self.i(Instruction::Br(0));
                self.close();
                self.close();
            }
            StmtKind::For { var, iter, body } => {
                self.expr(iter);
                let xs = self.local();
                self.i(Instruction::LocalSet(xs));
                let n = self.local();
                self.i(Instruction::LocalGet(xs));
                self.rt("list_len");
                self.i(Instruction::LocalSet(n));
                let idx = self.local();
                self.i(Instruction::I64Const(0));
                self.i(Instruction::LocalSet(idx));
                self.open(Instruction::Block(BlockType::Empty), Label::Break);
                self.open(Instruction::Loop(BlockType::Empty), Label::Plain);
                self.i(Instruction::LocalGet(idx));
                self.i(Instruction::LocalGet(n));
                self.i(Instruction::I64GeS);
                self.i(Instruction::BrIf(1));
                self.scopes.push(HashMap::new());
                self.i(Instruction::LocalGet(xs));
                self.i(Instruction::LocalGet(idx));
                self.rt("list_at");
                let x = self.bind(&var.text);
                self.i(Instruction::LocalSet(x));
                self.i(Instruction::LocalGet(idx));
                self.i(Instruction::I64Const(1));
                self.i(Instruction::I64Add);
                self.i(Instruction::LocalSet(idx));
                self.open(Instruction::Block(BlockType::Empty), Label::Continue);
                self.body(body);
                self.close();
                self.scopes.pop();
                self.i(Instruction::Br(0));
                self.close();
                self.close();
            }
            StmtKind::Return { value } => {
                self.expr(value);
                self.i(Instruction::Return);
            }
            StmtKind::Break => {
                let d = self.innermost(Label::Break);
                self.i(Instruction::Br(d));
            }
            StmtKind::Continue => {
                let d = self.innermost(Label::Continue);
                self.i(Instruction::Br(d));
            }
        }
    }

    fn alloc_words(&mut self, n: usize) -> u32 {
        let t = self.local();
        self.i(Instruction::I64Const(8 * n as i64));
        self.rt("alloc");
        self.i(Instruction::LocalSet(t));
        t
    }

    fn store_at(&mut self, obj: u32, word: u32, value: impl FnOnce(&mut Self)) {
        self.i(Instruction::LocalGet(obj));
        self.i(Instruction::I32WrapI64);
        value(self);
        self.i(Instruction::I64Store(mem(word)));
    }

    fn variant(&mut self, tag: i64, args: &[&Expr]) {
        let t = self.alloc_words(1 + args.len());
        self.store_at(t, 0, |g| g.i(Instruction::I64Const(tag)));
        for (j, a) in args.iter().enumerate() {
            self.store_at(t, 1 + j as u32, |g| g.expr(a));
        }
        self.i(Instruction::LocalGet(t));
    }

    fn record(&mut self, args: &[&Expr]) {
        let t = self.alloc_words(args.len().max(1));
        for (j, a) in args.iter().enumerate() {
            self.store_at(t, j as u32, |g| g.expr(a));
        }
        self.i(Instruction::LocalGet(t));
    }

    fn bool_from_i32(&mut self) {
        self.i(Instruction::I64ExtendI32U);
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(n) => self.i(Instruction::I64Const(*n)),
            ExprKind::Dec(d) => {
                let (m, s) =
                    kavach_syntax::lexer::decimal_parts(d).expect("checked decimal literal");
                self.i(Instruction::I64Const(m as i64));
                self.i(Instruction::I64Const((m >> 64) as i64));
                self.i(Instruction::I64Const(i64::from(s)));
                self.rt("dec_new");
            }
            ExprKind::Bool(b) => self.i(Instruction::I64Const(i64::from(*b))),
            ExprKind::Unit => self.i(Instruction::I64Const(0)),
            ExprKind::Str(s) => {
                let g = self.lit(s);
                self.i(Instruction::GlobalGet(g));
            }
            ExprKind::Paren(inner) => self.expr(inner),
            ExprKind::Name(n) => self.name(n),
            ExprKind::TypeName(n) => {
                let tag = self.tags[n.as_str()];
                self.variant(tag, &[]);
            }
            ExprKind::List(items) => {
                let xs = self.local();
                self.i(Instruction::I64Const(items.len() as i64));
                self.rt("list_new");
                self.i(Instruction::LocalSet(xs));
                for (j, item) in items.iter().enumerate() {
                    self.i(Instruction::LocalGet(xs));
                    self.i(Instruction::I64Const(j as i64));
                    self.expr(item);
                    self.rt("list_set_init");
                    self.i(Instruction::Drop);
                }
                self.i(Instruction::LocalGet(xs));
            }
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, e.span),
            ExprKind::Unary { op, expr } => match op {
                UnOp::Neg if self.is_dec(e.span) => {
                    self.expr(expr);
                    self.rt("dec_neg");
                }
                UnOp::Neg => {
                    self.expr(expr);
                    let t = self.local();
                    self.i(Instruction::LocalTee(t));
                    self.i(Instruction::I64Const(i64::MIN));
                    self.i(Instruction::I64Eq);
                    self.i(Instruction::If(BlockType::Empty));
                    self.trap(abi::TRAP_OVERFLOW);
                    self.i(Instruction::End);
                    self.i(Instruction::I64Const(0));
                    self.i(Instruction::LocalGet(t));
                    self.i(Instruction::I64Sub);
                }
                UnOp::Not => {
                    self.expr(expr);
                    self.i(Instruction::I64Eqz);
                    self.bool_from_i32();
                }
            },
            ExprKind::Call { callee, args } => self.call(callee, args, e.span),
            ExprKind::Field { expr, name } => {
                self.expr(expr);
                let w = self.field_word(name);
                self.load(w);
            }
            ExprKind::Try(inner) => {
                self.expr(inner);
                let t = self.local();
                self.i(Instruction::LocalTee(t));
                self.load(0);
                self.i(Instruction::I64Const(1));
                self.i(Instruction::I64Eq);
                self.i(Instruction::If(BlockType::Empty));
                self.i(Instruction::LocalGet(t));
                self.i(Instruction::Return);
                self.i(Instruction::End);
                self.i(Instruction::LocalGet(t));
                self.load(1);
            }
            ExprKind::If { cond, then, els } => {
                self.expr(cond);
                self.i(Instruction::I32WrapI64);
                self.open(
                    Instruction::If(BlockType::Result(ValType::I64)),
                    Label::Plain,
                );
                self.block(then);
                self.i(Instruction::Else);
                match els {
                    None => self.i(Instruction::I64Const(0)),
                    Some(Else::Block(b)) => self.block(b),
                    Some(Else::If(nested)) => self.expr(nested),
                }
                self.close();
            }
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms),
            ExprKind::Block(b) => self.block(b),
        }
    }

    fn name(&mut self, n: &str) {
        if let Some(l) = self.lookup(n) {
            self.i(Instruction::LocalGet(l));
        } else if let Some(c) = self.consts.get(n).copied() {
            self.expr(c);
        } else {
            let s = self.slot(n);
            self.i(Instruction::I64Const(s));
        }
    }

    fn field_word(&self, name: &Name) -> u32 {
        let Some(Ty::Named(s)) = self.types.get(&name.span) else {
            panic!("no struct type recorded for field {}", name.text);
        };
        if s == "HttpResponse" {
            return kavach_check::builtins::HTTP_RESPONSE_FIELDS
                .iter()
                .position(|f| *f == name.text)
                .expect("HttpResponse field") as u32;
        }
        self.env.structs[s]
            .iter()
            .position(|(f, _)| f == &name.text)
            .expect("field") as u32
    }

    fn checked_arith(&mut self, lhs: &Expr, rhs: &Expr, add: bool) {
        self.expr(lhs);
        let a = self.local();
        self.i(Instruction::LocalSet(a));
        self.expr(rhs);
        let b = self.local();
        self.i(Instruction::LocalSet(b));
        let r = self.local();
        self.i(Instruction::LocalGet(a));
        self.i(Instruction::LocalGet(b));
        self.i(if add {
            Instruction::I64Add
        } else {
            Instruction::I64Sub
        });
        self.i(Instruction::LocalSet(r));
        if add {
            self.i(Instruction::LocalGet(a));
            self.i(Instruction::LocalGet(r));
            self.i(Instruction::I64Xor);
            self.i(Instruction::LocalGet(b));
            self.i(Instruction::LocalGet(r));
            self.i(Instruction::I64Xor);
        } else {
            self.i(Instruction::LocalGet(a));
            self.i(Instruction::LocalGet(b));
            self.i(Instruction::I64Xor);
            self.i(Instruction::LocalGet(a));
            self.i(Instruction::LocalGet(r));
            self.i(Instruction::I64Xor);
        }
        self.i(Instruction::I64And);
        self.i(Instruction::I64Const(0));
        self.i(Instruction::I64LtS);
        self.i(Instruction::If(BlockType::Empty));
        self.trap(abi::TRAP_OVERFLOW);
        self.i(Instruction::End);
        self.i(Instruction::LocalGet(r));
    }

    fn divide(&mut self, lhs: &Expr, rhs: &Expr, rem: bool) {
        self.expr(lhs);
        self.expr(rhs);
        let b = self.local();
        self.i(Instruction::LocalTee(b));
        self.i(Instruction::I64Eqz);
        self.i(Instruction::If(BlockType::Empty));
        self.trap(abi::TRAP_DIVIDE_BY_ZERO);
        self.i(Instruction::End);
        self.i(Instruction::LocalGet(b));
        self.i(if rem {
            Instruction::I64RemS
        } else {
            Instruction::I64DivS
        });
    }

    fn binary(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr, span: Span) {
        if self.is_dec(span) && !matches!(op, BinOp::And | BinOp::Or | BinOp::Concat) {
            self.dec_binary(op, lhs, rhs);
            return;
        }
        match op {
            BinOp::Add => self.checked_arith(lhs, rhs, true),
            BinOp::Sub => self.checked_arith(lhs, rhs, false),
            BinOp::Mul => {
                self.expr(lhs);
                self.expr(rhs);
                self.rt("mul");
            }
            BinOp::Div => self.divide(lhs, rhs, false),
            BinOp::Rem => self.divide(lhs, rhs, true),
            BinOp::Concat => {
                self.expr(lhs);
                self.expr(rhs);
                self.rt("str_concat");
            }
            BinOp::Eq | BinOp::Ne => {
                self.expr(lhs);
                self.expr(rhs);
                if self.types.get(&span) == Some(&Ty::Str) {
                    self.rt("str_eq");
                    if op == BinOp::Ne {
                        self.i(Instruction::I64Eqz);
                        self.bool_from_i32();
                    }
                } else {
                    self.i(if op == BinOp::Eq {
                        Instruction::I64Eq
                    } else {
                        Instruction::I64Ne
                    });
                    self.bool_from_i32();
                }
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                self.expr(lhs);
                self.expr(rhs);
                self.i(match op {
                    BinOp::Lt => Instruction::I64LtS,
                    BinOp::Le => Instruction::I64LeS,
                    BinOp::Gt => Instruction::I64GtS,
                    _ => Instruction::I64GeS,
                });
                self.bool_from_i32();
            }
            BinOp::And | BinOp::Or => {
                self.expr(lhs);
                self.i(Instruction::I32WrapI64);
                self.open(
                    Instruction::If(BlockType::Result(ValType::I64)),
                    Label::Plain,
                );
                if op == BinOp::And {
                    self.expr(rhs);
                    self.i(Instruction::Else);
                    self.i(Instruction::I64Const(0));
                } else {
                    self.i(Instruction::I64Const(1));
                    self.i(Instruction::Else);
                    self.expr(rhs);
                }
                self.close();
            }
        }
    }

    fn call_indirect(&mut self, callee: u32, args: &[Arg]) {
        for a in args {
            self.expr(&a.value);
        }
        self.i(Instruction::LocalGet(callee));
        self.i(Instruction::I32WrapI64);
        let t = self.sig(args.len(), true);
        self.i(Instruction::CallIndirect {
            type_index: t,
            table_index: 0,
        });
    }

    fn call(&mut self, callee: &Expr, args: &[Arg], span: Span) {
        match &callee.kind {
            ExprKind::Field { expr: target, name } => {
                if let ExprKind::Name(m) = &target.kind
                    && self.lookup(m).is_none()
                    && kavach_check::builtins::MODULES.contains(&m.as_str())
                {
                    return self.builtin(m, &name.text, args, span);
                }
                self.expr(target);
                let w = self.field_word(name);
                self.load(w);
                let f = self.local();
                self.i(Instruction::LocalSet(f));
                self.call_indirect(f, args);
            }
            ExprKind::Name(n) => {
                if let Some(l) = self.lookup(n) {
                    self.call_indirect(l, args);
                } else if let Some(idx) = self.fn_idx.get(n).copied() {
                    for a in args {
                        self.expr(&a.value);
                    }
                    self.i(Instruction::Call(idx));
                } else {
                    self.name(n);
                    let f = self.local();
                    self.i(Instruction::LocalSet(f));
                    self.call_indirect(f, args);
                }
            }
            ExprKind::TypeName(n) => {
                let values: Vec<&Expr> = args.iter().map(|a| &a.value).collect();
                if self.env.structs.contains_key(n) || n == "HttpResponse" {
                    self.record(&values);
                } else {
                    let tag = self.tags[n.as_str()];
                    self.variant(tag, &values);
                }
            }
            _ => {
                self.expr(callee);
                let f = self.local();
                self.i(Instruction::LocalSet(f));
                self.call_indirect(f, args);
            }
        }
    }

    fn key_kind(&self, span: Span) -> i64 {
        match self.types.get(&span) {
            Some(Ty::Str) => 1,
            Some(t) if *t == Ty::dec() => 2,
            _ => 0,
        }
    }

    fn is_dec(&self, span: Span) -> bool {
        self.types.get(&span) == Some(&Ty::dec())
    }

    fn dec_binary(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr) {
        self.expr(lhs);
        self.expr(rhs);
        match op {
            BinOp::Add => self.rt("dec_add"),
            BinOp::Sub => self.rt("dec_sub"),
            BinOp::Mul => self.rt("dec_mul"),
            _ => {
                self.rt("dec_cmp");
                self.i(Instruction::I64Const(0));
                self.i(match op {
                    BinOp::Eq => Instruction::I64Eq,
                    BinOp::Ne => Instruction::I64Ne,
                    BinOp::Lt => Instruction::I64LtS,
                    BinOp::Le => Instruction::I64LeS,
                    BinOp::Gt => Instruction::I64GtS,
                    _ => Instruction::I64GeS,
                });
                self.bool_from_i32();
            }
        }
    }

    fn builtin(&mut self, module: &str, function: &str, args: &[Arg], span: Span) {
        if let Some(h) = abi::host_fn(module, function) {
            let kind = h.kind.expect("host kind");
            for (j, a) in args.iter().enumerate() {
                let literal = match (&a.value.kind, kind) {
                    (ExprKind::Str(s), Kind::FsRead | Kind::FsWrite) if j == 0 => {
                        kavach_perm::literal_resource(kind, s)
                            .ok()
                            .and_then(|p| p.arg)
                    }
                    _ => None,
                };
                match literal {
                    Some(p) => {
                        let g = self.lit(&p);
                        self.i(Instruction::GlobalGet(g));
                    }
                    None => self.expr(&a.value),
                }
            }
            if h.candidates {
                let entries: Vec<String> = self
                    .needs
                    .iter()
                    .filter(|p| p.kind == kind)
                    .filter_map(|p| p.arg.clone())
                    .collect();
                let g = self.lit(&abi::candidate_text(&entries));
                self.i(Instruction::GlobalGet(g));
            }
            let idx = self.host_idx[h.name];
            self.i(Instruction::Call(idx));
            return;
        }
        if module == "map" && function == "empty" {
            self.i(Instruction::I64Const(0));
            return;
        }
        for a in args {
            self.expr(&a.value);
        }
        let name = format!("{module}_{function}");
        if (module == "map" && function != "keys") || (module == "list" && function == "sort") {
            let k = self.key_kind(span);
            self.i(Instruction::I64Const(k));
        }
        self.rt(&name);
    }

    fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm]) {
        self.expr(scrutinee);
        let s = self.local();
        self.i(Instruction::LocalSet(s));
        let end = self.open(
            Instruction::Block(BlockType::Result(ValType::I64)),
            Label::Plain,
        );
        for arm in arms {
            let next = self.open(Instruction::Block(BlockType::Empty), Label::Plain);
            self.scopes.push(HashMap::new());
            self.pattern(&arm.pattern, s, next);
            self.expr(&arm.body);
            let d = self.depth(end);
            self.i(Instruction::Br(d));
            self.scopes.pop();
            self.close();
        }
        self.i(Instruction::Unreachable);
        self.close();
    }

    fn fail_unless(&mut self, next: usize) {
        self.i(Instruction::I64Eqz);
        let d = self.depth(next);
        self.i(Instruction::BrIf(d));
    }

    fn pattern(&mut self, p: &Pattern, value: u32, next: usize) {
        match &p.kind {
            PatternKind::Wildcard | PatternKind::Unit => {}
            PatternKind::Bind(n) => {
                let l = self.bind(n);
                self.i(Instruction::LocalGet(value));
                self.i(Instruction::LocalSet(l));
            }
            PatternKind::Int(n) => {
                self.i(Instruction::LocalGet(value));
                self.i(Instruction::I64Const(*n));
                self.i(Instruction::I64Eq);
                self.bool_from_i32();
                self.fail_unless(next);
            }
            PatternKind::Bool(b) => {
                self.i(Instruction::LocalGet(value));
                self.i(Instruction::I64Const(i64::from(*b)));
                self.i(Instruction::I64Eq);
                self.bool_from_i32();
                self.fail_unless(next);
            }
            PatternKind::Str(s) => {
                self.i(Instruction::LocalGet(value));
                let g = self.lit(s);
                self.i(Instruction::GlobalGet(g));
                self.rt("str_eq");
                self.fail_unless(next);
            }
            PatternKind::Variant { name, args } => {
                let tag = self.tags[name.text.as_str()];
                self.i(Instruction::LocalGet(value));
                self.load(0);
                self.i(Instruction::I64Const(tag));
                self.i(Instruction::I64Eq);
                self.bool_from_i32();
                self.fail_unless(next);
                for (j, a) in args.iter().enumerate() {
                    if matches!(a.kind, PatternKind::Wildcard | PatternKind::Unit) {
                        continue;
                    }
                    self.i(Instruction::LocalGet(value));
                    self.load(1 + j as u32);
                    let l = self.local();
                    self.i(Instruction::LocalSet(l));
                    self.pattern(a, l, next);
                }
            }
        }
    }
}
