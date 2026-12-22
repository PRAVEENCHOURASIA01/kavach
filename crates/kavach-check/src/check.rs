use crate::builtins::{
    self, BUILTIN_TYPES, BUILTIN_VARIANTS, Constraint, ERROR_VARIANTS, MODULES, method_module,
    module_functions,
};
use crate::exhaust::{self, CtorInfo};
use crate::types::{FnTy, Subst, Ty};
use kavach_perm::{ErrorClass, Kind, Manifest, PermError, Permission};
use kavach_syntax::ast::*;
use kavach_syntax::{Code, Diagnostic, Span};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct FnSig {
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub needs: Vec<Permission>,
    pub needs_spans: Vec<Span>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AliasInfo {
    pub needs: Vec<Permission>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumInfo {
    pub variants: Vec<(String, Vec<Ty>)>,
}

#[derive(Default, Clone)]
pub struct Env {
    pub fns: BTreeMap<String, FnSig>,
    pub consts: BTreeMap<String, Ty>,
    pub structs: BTreeMap<String, Vec<(String, Ty)>>,
    pub enums: BTreeMap<String, EnumInfo>,
    pub variants: BTreeMap<String, (String, Vec<Ty>)>,
    pub aliases: BTreeMap<String, Ty>,
    pub alias_info: BTreeMap<String, AliasInfo>,
}

#[derive(Clone)]
pub struct CheckResult {
    pub env: Env,
    pub diagnostics: Vec<Diagnostic>,
    pub types: HashMap<Span, Ty>,
}

#[derive(Clone)]
struct Local {
    ty: Ty,
    mutable: bool,
    param: bool,
}

struct Checker {
    env: Env,
    diags: Vec<Diagnostic>,
    subst: Subst,
    scopes: Vec<HashMap<String, Local>>,
    ret: Ty,
    loops: usize,
    last_expr_stmt: Option<(Span, Ty)>,
    cur_fn: String,
    cur_needs: Vec<Permission>,
    hint: Option<Ty>,
    pending: Vec<(Span, Ty)>,
    types: HashMap<Span, Ty>,
}

pub fn check_program(program: &Program) -> CheckResult {
    check_program_with(program, None)
}

pub fn check_program_with(program: &Program, manifest: Option<&Manifest>) -> CheckResult {
    check_inner(program, manifest, false)
}

pub fn check_library(program: &Program, manifest: &Manifest) -> CheckResult {
    check_inner(program, Some(manifest), true)
}

fn check_inner(program: &Program, manifest: Option<&Manifest>, library: bool) -> CheckResult {
    let mut c = Checker {
        env: Env::default(),
        diags: Vec::new(),
        subst: Subst::default(),
        scopes: Vec::new(),
        ret: Ty::Unit,
        loops: 0,
        last_expr_stmt: None,
        cur_fn: String::new(),
        cur_needs: Vec::new(),
        hint: None,
        pending: Vec::new(),
        types: HashMap::new(),
    };
    c.collect(program);
    for item in &program.items {
        match item {
            Item::Fn(f) => c.check_fn(f),
            Item::Const(k) => c.check_const(k),
            Item::Example(e) => c.check_example(e),
            _ => {}
        }
        c.flush_types();
    }
    if !library {
        c.check_main(program);
    }
    if let Some(m) = manifest {
        c.check_manifest(program, m);
    }
    let mut diagnostics = c.diags;
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end, d.code));
    diagnostics.dedup();
    CheckResult {
        env: c.env,
        diagnostics,
        types: c.types,
    }
}

fn strip_needs(t: &Ty) -> Ty {
    match t {
        Ty::List(a) => Ty::list(strip_needs(a)),
        Ty::Option(a) => Ty::option(strip_needs(a)),
        Ty::Map(a, b) => Ty::map(strip_needs(a), strip_needs(b)),
        Ty::Result(a, b) => Ty::result(strip_needs(a), strip_needs(b)),
        Ty::Fn(f) => Ty::Fn(Box::new(FnTy {
            params: f.params.iter().map(strip_needs).collect(),
            ret: strip_needs(&f.ret),
            needs: Vec::new(),
        })),
        other => other.clone(),
    }
}

fn needs_gap(expected: &Ty, actual: &Ty) -> Option<Vec<Permission>> {
    match (expected, actual) {
        (Ty::List(a), Ty::List(b)) | (Ty::Option(a), Ty::Option(b)) => needs_gap(a, b),
        (Ty::Map(a1, b1), Ty::Map(a2, b2)) | (Ty::Result(a1, b1), Ty::Result(a2, b2)) => {
            needs_gap(a1, a2).or_else(|| needs_gap(b1, b2))
        }
        (Ty::Fn(e), Ty::Fn(a)) => {
            let extra = kavach_perm::missing(&a.needs, &e.needs);
            if !extra.is_empty() {
                return Some(extra);
            }
            e.params
                .iter()
                .zip(&a.params)
                .find_map(|(x, y)| needs_gap(y, x))
                .or_else(|| needs_gap(&e.ret, &a.ret))
        }
        _ => None,
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn closest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let limit = if name.len() <= 3 { 1 } else { 2 };
    candidates
        .map(|c| (edit_distance(name, c), c))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, c)| c.to_string())
}

fn type_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "String" => "Str",
        "Vec" => "List",
        "HashMap" | "BTreeMap" => "Map",
        "Err" => "Error",
        "Void" => "Unit",
        "Integer" => "Int",
        "Boolean" => "Bool",
        _ => return None,
    })
}

impl CtorInfo for Checker {
    fn ctors(&self, ty: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match ty {
            Ty::Bool => Some(vec![("true".into(), vec![]), ("false".into(), vec![])]),
            Ty::Unit => Some(vec![("()".into(), vec![])]),
            Ty::Option(t) => Some(vec![
                ("Some".into(), vec![(**t).clone()]),
                ("None".into(), vec![]),
            ]),
            Ty::Result(t, e) => Some(vec![
                ("Ok".into(), vec![(**t).clone()]),
                ("Err".into(), vec![(**e).clone()]),
            ]),
            Ty::Named(n) if n == "Error" => Some(
                ERROR_VARIANTS
                    .iter()
                    .map(|v| (v.to_string(), vec![Ty::Str]))
                    .collect(),
            ),
            Ty::Named(n) => self.env.enums.get(n).map(|e| e.variants.clone()),
            _ => None,
        }
    }
}

impl Checker {
    fn err(&mut self, code: Code, span: Span, message: impl Into<String>) {
        self.diags.push(Diagnostic::new(code, span, message));
    }

    fn err_hint(
        &mut self,
        code: Code,
        span: Span,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) {
        self.diags
            .push(Diagnostic::new(code, span, message).with_suggestion(hint));
    }

    fn show(&self, t: &Ty) -> String {
        self.subst.resolve(t).to_string()
    }

    fn collect(&mut self, program: &Program) {
        let mut values: HashMap<String, Span> = HashMap::new();
        let mut types: HashMap<String, Span> = HashMap::new();
        let mut ctors: HashMap<String, Span> = HashMap::new();
        let mut examples: HashMap<String, Span> = HashMap::new();
        for item in &program.items {
            let name = item.name();
            match item {
                Item::Example(_) => {
                    if examples.insert(name.text.clone(), name.span).is_some() {
                        self.err(
                            Code::E0207,
                            name.span,
                            format!("example \"{}\" is described more than once", name.text),
                        );
                    }
                }
                Item::Fn(_) | Item::Const(_) => {
                    if MODULES.contains(&name.text.as_str()) {
                        self.err(
                            Code::E0207,
                            name.span,
                            format!("`{}` is the name of a built-in module", name.text),
                        );
                    } else if values.insert(name.text.clone(), name.span).is_some() {
                        self.err(
                            Code::E0207,
                            name.span,
                            format!("`{}` is defined more than once", name.text),
                        );
                    }
                }
                Item::Struct(_) | Item::Enum(_) | Item::TypeAlias(_) => {
                    if BUILTIN_TYPES.contains(&name.text.as_str()) {
                        self.err(
                            Code::E0207,
                            name.span,
                            format!("`{}` is the name of a built-in type", name.text),
                        );
                    } else if types.insert(name.text.clone(), name.span).is_some() {
                        self.err(
                            Code::E0207,
                            name.span,
                            format!("type `{}` is defined more than once", name.text),
                        );
                    }
                    if let Item::Struct(_) = item {
                        ctors.insert(name.text.clone(), name.span);
                    }
                }
            }
        }
        for item in &program.items {
            if let Item::Enum(e) = item {
                for v in &e.variants {
                    let n = v.name.text.as_str();
                    if BUILTIN_VARIANTS.contains(&n) || BUILTIN_TYPES.contains(&n) {
                        self.err_hint(
                            Code::E0207,
                            v.name.span,
                            format!("variant `{n}` clashes with a built-in name"),
                            "variant names are global; pick a different name",
                        );
                    } else if ctors.contains_key(n) {
                        self.err_hint(
                            Code::E0207,
                            v.name.span,
                            format!("variant `{n}` clashes with another variant or struct of the same name"),
                            "variant names are global across all enums; pick a different name",
                        );
                    } else {
                        ctors.insert(n.to_string(), v.name.span);
                    }
                }
            }
        }
        for item in &program.items {
            match item {
                Item::Struct(s) => {
                    self.env.structs.insert(s.name.text.clone(), Vec::new());
                }
                Item::Enum(e) => {
                    self.env.enums.insert(
                        e.name.text.clone(),
                        EnumInfo {
                            variants: Vec::new(),
                        },
                    );
                }
                _ => {}
            }
        }
        for item in &program.items {
            if let Item::TypeAlias(a) = item {
                let params = a.params.iter().map(|p| self.resolve_type(p)).collect();
                let ret = self.resolve_type(&a.ret);
                let (needs, _) = self.declared_perms(&a.needs, &a.name.text);
                self.env
                    .alias_info
                    .entry(a.name.text.clone())
                    .or_insert(AliasInfo {
                        needs: needs.clone(),
                        span: a.name.span,
                    });
                self.env.aliases.insert(
                    a.name.text.clone(),
                    Ty::Fn(Box::new(FnTy { params, ret, needs })),
                );
            }
        }
        for item in &program.items {
            match item {
                Item::Struct(s) => {
                    let mut seen = HashMap::new();
                    let mut fields = Vec::new();
                    for f in &s.fields {
                        if seen.insert(f.name.text.clone(), ()).is_some() {
                            self.err(
                                Code::E0207,
                                f.name.span,
                                format!("field `{}` is declared more than once", f.name.text),
                            );
                        }
                        fields.push((f.name.text.clone(), self.resolve_type(&f.ty)));
                    }
                    self.env.structs.insert(s.name.text.clone(), fields);
                }
                Item::Enum(e) => {
                    let mut variants = Vec::new();
                    for v in &e.variants {
                        let tys: Vec<Ty> = v.fields.iter().map(|t| self.resolve_type(t)).collect();
                        if !self.env.variants.contains_key(&v.name.text)
                            && !BUILTIN_VARIANTS.contains(&v.name.text.as_str())
                        {
                            self.env
                                .variants
                                .insert(v.name.text.clone(), (e.name.text.clone(), tys.clone()));
                        }
                        variants.push((v.name.text.clone(), tys));
                    }
                    self.env
                        .enums
                        .insert(e.name.text.clone(), EnumInfo { variants });
                }
                Item::Fn(f) => {
                    let mut seen = HashMap::new();
                    let mut params = Vec::new();
                    for p in &f.params {
                        if MODULES.contains(&p.name.text.as_str()) {
                            self.err(
                                Code::E0207,
                                p.name.span,
                                format!("`{}` is the name of a built-in module", p.name.text),
                            );
                        } else if seen.insert(p.name.text.clone(), ()).is_some() {
                            self.err(
                                Code::E0207,
                                p.name.span,
                                format!("parameter `{}` is declared more than once", p.name.text),
                            );
                        }
                        params.push((p.name.text.clone(), self.resolve_type(&p.ty)));
                    }
                    let ret = self.resolve_type(&f.ret);
                    let (needs, needs_spans) = self.declared_perms(&f.needs, &f.name.text);
                    let sig = FnSig {
                        params,
                        ret,
                        needs,
                        needs_spans,
                        span: f.name.span,
                    };
                    self.env.fns.entry(f.name.text.clone()).or_insert(sig);
                }
                Item::Const(k) => {
                    let t = self.resolve_type(&k.ty);
                    self.env.consts.entry(k.name.text.clone()).or_insert(t);
                }
                Item::TypeAlias(_) | Item::Example(_) => {}
            }
        }
    }

    fn resolve_type(&mut self, t: &TypeExpr) -> Ty {
        let name = t.name.text.as_str();
        let arity = |c: &mut Checker, n: usize| -> bool {
            if t.args.len() != n {
                c.err(
                    Code::E0202,
                    t.span,
                    format!(
                        "`{name}` takes {n} type argument{}, found {}",
                        if n == 1 { "" } else { "s" },
                        t.args.len()
                    ),
                );
                false
            } else {
                true
            }
        };
        match name {
            "Int" | "Bool" | "Str" | "Dec" | "Json" | "Date" | "Unit" | "Error"
            | "HttpResponse" => {
                if !arity(self, 0) {
                    return Ty::Unknown;
                }
                match name {
                    "Int" => Ty::Int,
                    "Bool" => Ty::Bool,
                    "Str" => Ty::Str,
                    "Unit" => Ty::Unit,
                    other => Ty::Named(other.to_string()),
                }
            }
            "List" | "Option" => {
                if !arity(self, 1) {
                    return Ty::Unknown;
                }
                let inner = self.resolve_type(&t.args[0]);
                if name == "List" {
                    Ty::list(inner)
                } else {
                    Ty::option(inner)
                }
            }
            "Map" | "Result" => {
                if !arity(self, 2) {
                    return Ty::Unknown;
                }
                let a = self.resolve_type(&t.args[0]);
                let b = self.resolve_type(&t.args[1]);
                if name == "Map" {
                    if !matches!(a, Ty::Int | Ty::Str | Ty::Unknown) && a != Ty::date() {
                        self.err(
                            Code::E0202,
                            t.args[0].span,
                            format!("map keys must be Int, Str or Date, found {a}"),
                        );
                    }
                    Ty::map(a, b)
                } else {
                    Ty::result(a, b)
                }
            }
            _ => {
                if self.env.structs.contains_key(name) || self.env.enums.contains_key(name) {
                    if arity(self, 0) {
                        Ty::Named(name.to_string())
                    } else {
                        Ty::Unknown
                    }
                } else if let Some(a) = self.env.aliases.get(name).cloned() {
                    if arity(self, 0) { a } else { Ty::Unknown }
                } else {
                    let mut d =
                        Diagnostic::new(Code::E0201, t.name.span, format!("unknown type `{name}`"));
                    let known: Vec<String> = BUILTIN_TYPES
                        .iter()
                        .map(|s| s.to_string())
                        .chain(self.env.structs.keys().cloned())
                        .chain(self.env.enums.keys().cloned())
                        .chain(self.env.aliases.keys().cloned())
                        .collect();
                    if let Some(h) = type_hint(name)
                        .map(str::to_string)
                        .or_else(|| closest(name, known.iter().map(String::as_str)))
                    {
                        d = d.with_suggestion(format!("did you mean `{h}`?"));
                    }
                    self.diags.push(d);
                    Ty::Unknown
                }
            }
        }
    }

    fn check_main(&mut self, program: &Program) {
        let main = program.items.iter().find_map(|i| match i {
            Item::Fn(f) if f.name.text == "main" => Some(f),
            _ => None,
        });
        match main {
            None => self.err_hint(
                Code::E0201,
                Span::new(0, 0),
                "the program has no `main` function",
                "add `fn main() -> Unit { ... }`",
            ),
            Some(f) => {
                let sig = self.env.fns.get("main").cloned();
                if let Some(sig) = sig {
                    let ok_ret = matches!(sig.ret, Ty::Unit | Ty::Unknown)
                        || sig.ret == Ty::result(Ty::Unit, Ty::error());
                    if !sig.params.is_empty() || !ok_ret {
                        self.err_hint(
                            Code::E0202,
                            f.name.span,
                            "`main` must take no parameters and return Unit or Result<Unit, Error>",
                            "write `fn main() -> Unit` or `fn main() -> Result<Unit, Error>`",
                        );
                    }
                }
            }
        }
    }

    fn note_type(&mut self, span: Span, t: &Ty) {
        self.pending.push((span, t.clone()));
    }

    fn flush_types(&mut self) {
        for (span, t) in std::mem::take(&mut self.pending) {
            let r = self.subst.resolve(&t);
            self.types.insert(span, r);
        }
    }

    fn check_const(&mut self, k: &ConstDecl) {
        self.subst.clear();
        let declared = self
            .env
            .consts
            .get(&k.name.text)
            .cloned()
            .unwrap_or(Ty::Unknown);
        self.scopes = vec![HashMap::new()];
        self.cur_fn = k.name.text.clone();
        self.cur_needs = Vec::new();
        let actual = self.expr(&k.value);
        if !self.subst.unify(&declared, &actual) {
            self.err(
                Code::E0202,
                k.value.span,
                format!(
                    "constant `{}` is declared {declared} but its value is {actual}",
                    k.name.text
                ),
            );
        }
    }

    fn check_example(&mut self, e: &ExampleDecl) {
        self.subst.clear();
        self.ret = Ty::Bool;
        self.loops = 0;
        self.cur_fn = format!("example \"{}\"", e.name.text);
        self.cur_needs = Vec::new();
        self.scopes = vec![HashMap::new()];
        self.hint = Some(Ty::Bool);
        let before = self.diags.len();
        let body_ty = self.block(&e.body);
        for d in &mut self.diags[before..] {
            if matches!(d.code, Code::E0301 | Code::E0302) {
                d.suggestion = Some(
                    "examples cannot use permissions: check a function that needs nothing, and pass it the data directly".into(),
                );
            }
        }
        let body_ty = self.subst.resolve(&body_ty);
        if body_ty != Ty::Never && !self.subst.unify(&Ty::Bool, &body_ty) {
            let span = e.body.tail.as_ref().map(|t| t.span).unwrap_or(e.body.span);
            self.mismatch(span, &Ty::Bool, &body_ty, "example");
        }
    }

    fn check_fn(&mut self, f: &FnDecl) {
        self.subst.clear();
        let sig = match self.env.fns.get(&f.name.text) {
            Some(s) if s.span == f.name.span => s.clone(),
            _ => return,
        };
        self.ret = sig.ret.clone();
        self.loops = 0;
        self.cur_fn = f.name.text.clone();
        self.cur_needs = sig.needs.clone();
        let mut scope = HashMap::new();
        for (name, ty) in &sig.params {
            scope.insert(
                name.clone(),
                Local {
                    ty: ty.clone(),
                    mutable: false,
                    param: true,
                },
            );
        }
        self.scopes = vec![scope];
        self.hint = Some(sig.ret.clone());
        let body_ty = self.block(&f.body);
        let body_ty = self.subst.resolve(&body_ty);
        if body_ty != Ty::Never && !self.subst.unify(&sig.ret, &body_ty) {
            if let (Ty::Fn(_), Ty::Fn(_)) = (self.subst.resolve(&sig.ret), &body_ty) {
                let span = f.body.tail.as_ref().map(|t| t.span).unwrap_or(f.body.span);
                self.mismatch(span, &sig.ret, &body_ty, "return value");
                return;
            }
            if f.body.tail.is_none()
                && let Some(last) = f.body.stmts.last()
                && let StmtKind::Expr { expr, semi: true } = &last.kind
                && let Some((span, ty)) = self.last_expr_stmt.clone()
                && span == expr.span
                && ty != Ty::Unit
                && self.subst.unify(&sig.ret, &ty)
            {
                self.diags
                    .retain(|d| !(d.code == Code::E0204 && d.span == span));
                self.err_hint(
                    Code::E0206,
                    Span {
                        start: last.span.end - 1,
                        end: last.span.end,
                    },
                    format!(
                        "`{}` must return {} but its last expression ends with `;`, so the body returns Unit",
                        f.name.text, sig.ret
                    ),
                    "remove the `;` so the expression becomes the function's value",
                );
                return;
            }
            let (span, msg) = match &f.body.tail {
                Some(t) => (
                    t.span,
                    format!(
                        "`{}` must return {} but this final expression is {}",
                        f.name.text,
                        sig.ret,
                        self.show(&body_ty)
                    ),
                ),
                None => (
                    Span {
                        start: f.body.span.end.saturating_sub(1),
                        end: f.body.span.end,
                    },
                    format!(
                        "`{}` must return {} but its body ends without a value",
                        f.name.text, sig.ret
                    ),
                ),
            };
            let hint = match (&sig.ret, &body_ty) {
                (Ty::Result(_, _), Ty::Unit) => {
                    Some("end the body with `Ok(())` or another `Ok(...)` value")
                }
                (_, Ty::Unit) => {
                    Some("end the body with an expression of the return type, with no `;` after it")
                }
                _ => None,
            };
            let mut d = Diagnostic::new(Code::E0206, span, msg);
            if let Some(h) = hint {
                d = d.with_suggestion(h);
            }
            self.diags.push(d);
        }
    }

    fn perm_error(&mut self, e: PermError, span: Span, chain: Vec<String>) {
        let code = match e.class {
            ErrorClass::UnknownKind => Code::E0310,
            ErrorClass::NonCanonical => Code::E0309,
            ErrorClass::EscapesRoot => Code::E0306,
            ErrorClass::InvalidUrl => Code::E0312,
            ErrorClass::InvalidManifest => Code::E0401,
        };
        let mut d = Diagnostic::new(code, span, e.message).with_chain(chain);
        if let Some(s) = e.suggestion {
            d = d.with_suggestion(s);
        }
        self.diags.push(d);
    }

    fn declared_perms(&mut self, perms: &[Perm], owner: &str) -> (Vec<Permission>, Vec<Span>) {
        let mut out = Vec::new();
        let mut spans = Vec::new();
        for p in perms {
            let kind = p.kind_text();
            match Permission::parse_parts(&kind, p.arg.as_ref().map(|a| a.value.as_str())) {
                Ok(perm) => {
                    out.push(perm);
                    spans.push(p.span);
                }
                Err(e) => {
                    let span = match (e.class, &p.arg) {
                        (ErrorClass::UnknownKind, _) => Span {
                            start: p.kind.span.start,
                            end: p.member.as_ref().map_or(p.kind.span.end, |m| m.span.end),
                        },
                        (_, Some(a)) => a.span,
                        (_, None) => p.span,
                    };
                    self.perm_error(e, span, vec![owner.to_string()]);
                }
            }
        }
        (out, spans)
    }

    fn check_operation(
        &mut self,
        kind: Kind,
        op: &str,
        callee_span: Span,
        literal: Option<(String, Span)>,
    ) {
        let cur = self.cur_fn.clone();
        let declared = kavach_perm::has_kind(&self.cur_needs, kind);
        let undeclared = |missing: String, detail: String| {
            Diagnostic::new(
                Code::E0301,
                callee_span,
                format!(
                    "{op} needs {} permission, but {cur} does not declare any{detail}",
                    kind.name()
                ),
            )
            .with_missing(vec![missing.clone()])
            .with_chain(vec![cur.clone()])
        };
        if !kind.takes_arg() {
            if !declared {
                let d = undeclared(kind.name().to_string(), String::new()).with_suggestion(
                    format!("add `{}` to the needs clause of {cur}", kind.name()),
                );
                self.diags.push(d);
            }
            return;
        }
        let Some((text, lit_span)) = literal else {
            if !declared {
                let d = undeclared(kind.name().to_string(), String::new()).with_suggestion(format!(
                    "add a needs entry such as `{}` that covers every value this argument can take",
                    kind.example()
                ));
                self.diags.push(d);
            }
            return;
        };
        let resource = match kavach_perm::literal_resource(kind, &text) {
            Ok(r) => r,
            Err(e) => {
                self.perm_error(e, lit_span, vec![cur]);
                return;
            }
        };
        if !declared {
            let d = undeclared(resource.to_string(), String::new())
                .with_suggestion(format!("add `{resource}` to the needs clause of {cur}"));
            self.diags.push(d);
            return;
        }
        if !kavach_perm::covered(&resource, &self.cur_needs) {
            let same: Vec<Permission> = self
                .cur_needs
                .iter()
                .filter(|p| p.kind == kind)
                .cloned()
                .collect();
            self.diags.push(
                Diagnostic::new(
                    Code::E0305,
                    lit_span,
                    format!(
                        "this needs {resource}, but {cur} declares only {}",
                        kavach_perm::render_list(&same)
                    ),
                )
                .with_missing(vec![resource.to_string()])
                .with_chain(vec![cur.clone()])
                .with_suggestion(format!(
                    "use a {} covered by the needs clause of {cur}, or add `{resource}` to it",
                    match kind {
                        Kind::NetConnect => "URL",
                        Kind::EnvRead => "variable",
                        _ => "path",
                    }
                )),
            );
        }
    }

    fn check_manifest(&mut self, program: &Program, manifest: &Manifest) {
        let grants = &manifest.grants;
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    let Some(sig) = self.env.fns.get(&f.name.text).cloned() else {
                        continue;
                    };
                    if sig.span != f.name.span {
                        continue;
                    }
                    let extra = kavach_perm::missing(&sig.needs, grants);
                    if extra.is_empty() {
                        continue;
                    }
                    let list = kavach_perm::render_list(&extra);
                    let missing: Vec<String> = extra.iter().map(ToString::to_string).collect();
                    if f.name.text == "main" {
                        let span = sig
                            .needs
                            .iter()
                            .zip(&sig.needs_spans)
                            .find(|(p, _)| extra.contains(p))
                            .map(|(_, s)| *s)
                            .unwrap_or(f.name.span);
                        let mut d = Diagnostic::new(
                            Code::E0307,
                            span,
                            "main needs permissions that kavach.toml does not grant",
                        )
                        .with_missing(missing)
                        .with_chain(vec!["main".to_string()])
                        .with_note(format!(
                            "kavach.toml grants:   {}",
                            kavach_perm::render_list(grants)
                        ))
                        .with_note(format!(
                            "main needs:           {}",
                            kavach_perm::render_list(&sig.needs)
                        ))
                        .with_note("missing from kavach.toml:");
                        for kind in Kind::ALL {
                            if extra.iter().any(|p| p.kind == kind) {
                                d = d.with_note(format!(
                                    "+   {}",
                                    Manifest::missing_key_line(kind, &extra)
                                ));
                            }
                        }
                        d = d.with_suggestion(
                            "narrow main's needs clause to what kavach.toml grants; only a human reviewer changes kavach.toml",
                        );
                        self.diags.push(d);
                    } else {
                        self.diags.push(
                            Diagnostic::new(
                                Code::E0308,
                                f.name.span,
                                format!("{} needs {list}, which kavach.toml does not grant", f.name.text),
                            )
                            .with_missing(missing)
                            .with_chain(vec![f.name.text.clone()])
                            .with_note(format!("kavach.toml grants: {}", kavach_perm::render_list(grants)))
                            .with_suggestion(format!(
                                "narrow the needs clause of {} or remove the function; every function must fit kavach.toml, even if it is never called",
                                f.name.text
                            )),
                        );
                    }
                }
                Item::TypeAlias(a) => {
                    let Some(info) = self.env.alias_info.get(&a.name.text).cloned() else {
                        continue;
                    };
                    if info.span != a.name.span {
                        continue;
                    }
                    let extra = kavach_perm::missing(&info.needs, grants);
                    if extra.is_empty() {
                        continue;
                    }
                    self.diags.push(
                        Diagnostic::new(
                            Code::E0308,
                            a.name.span,
                            format!(
                                "function type {} needs {}, which kavach.toml does not grant",
                                a.name.text,
                                kavach_perm::render_list(&extra)
                            ),
                        )
                        .with_missing(extra.iter().map(ToString::to_string).collect())
                        .with_chain(vec![a.name.text.clone()])
                        .with_note(format!(
                            "kavach.toml grants: {}",
                            kavach_perm::render_list(grants)
                        ))
                        .with_suggestion(format!("narrow the needs clause of {}", a.name.text)),
                    );
                }
                _ => {}
            }
        }
    }

    fn lookup(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn bind(&mut self, name: &str, ty: Ty, mutable: bool, span: Span) {
        if MODULES.contains(&name) {
            self.err(
                Code::E0207,
                span,
                format!("`{name}` is the name of a built-in module"),
            );
            return;
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_string(),
                Local {
                    ty,
                    mutable,
                    param: false,
                },
            );
        }
    }

    fn mismatch(&mut self, span: Span, expected: &Ty, actual: &Ty, context: &str) {
        let (re, ra) = (self.subst.resolve(expected), self.subst.resolve(actual));
        if strip_needs(&re) == strip_needs(&ra) {
            let d = match needs_gap(&re, &ra) {
                Some(extra) => Diagnostic::new(
                    Code::E0303,
                    span,
                    format!(
                        "{context}: this value holds a function that needs {}, but the expected type {re} does not allow it",
                        kavach_perm::render_list(&extra)
                    ),
                )
                .with_missing(extra.iter().map(ToString::to_string).collect())
                .with_chain(vec![self.cur_fn.clone()])
                .with_suggestion("use a function type whose needs clause covers these permissions"),
                None => Diagnostic::new(
                    Code::E0202,
                    span,
                    format!(
                        "{context}: function types must declare the same permissions: expected {re}, found {ra}"
                    ),
                )
                .with_suggestion(
                    "only a named function passed directly may need fewer permissions than its type",
                ),
            };
            self.diags.push(d);
            return;
        }
        let e = self.show(expected);
        let a = self.show(actual);
        let mut d = Diagnostic::new(
            Code::E0202,
            span,
            format!("{context}: expected {e}, found {a}"),
        );
        match (self.subst.resolve(expected), self.subst.resolve(actual)) {
            (Ty::Str, Ty::Int) => d = d.with_suggestion("convert with `int.to_str(...)`"),
            (Ty::Int, Ty::Str) => d = d.with_suggestion("parse with `int.parse(...)?`"),
            (Ty::Str, t) if t == Ty::dec() => d = d.with_suggestion("convert with `dec.to_str(...)`"),
            (t, Ty::Str) if t == Ty::dec() => d = d.with_suggestion("parse with `dec.parse(...)?`"),
            (t, Ty::Int) if t == Ty::dec() => {
                d = d.with_suggestion("convert with `dec.from_int(...)`, or write a Dec such as `1.0`")
            }
            (Ty::Int, t) if t == Ty::dec() => d = d.with_suggestion(
                "Int and Dec don't mix: start from a Dec such as `0.0`, or convert with `dec.to_int(...)`, which drops the decimals",
            ),
            (Ty::Str, t) if t == Ty::date() => d = d.with_suggestion("convert with `date.to_str(...)`"),
            (t, Ty::Str) if t == Ty::date() => d = d.with_suggestion("parse with `date.parse(...)?`"),
            (t, Ty::Int) if t == Ty::date() => d = d.with_suggestion(
                "make a Date with `date.new(year, month, day)?`, or from Unix milliseconds with `date.from_ms(...)`",
            ),
            (Ty::Int, t) if t == Ty::date() => d = d.with_suggestion(
                "a Date is not a number: use `date.days_between(a, b)`, `date.year(d)` or `date.to_ms(d)`",
            ),
            (t, Ty::Str) if t == Ty::json() => d = d.with_suggestion(
                "wrap text with `json.string(...)`, or read JSON text with `json.parse(...)?`",
            ),
            (t, Ty::Int) if t == Ty::json() => d = d.with_suggestion("wrap it with `json.int(...)`"),
            (t, Ty::Bool) if t == Ty::json() => d = d.with_suggestion("wrap it with `json.bool(...)`"),
            (t, a) if t == Ty::json() && a == Ty::dec() => {
                d = d.with_suggestion("wrap it with `json.dec(...)`")
            }
            (Ty::Str, t) if t == Ty::json() => d = d.with_suggestion(
                "read a string with `json.as_str(...)?`, or write JSON text with `json.to_str(...)`",
            ),
            (Ty::Int, t) if t == Ty::json() => d = d.with_suggestion("read it with `json.as_int(...)?`"),
            (Ty::Bool, t) if t == Ty::json() => d = d.with_suggestion("read it with `json.as_bool(...)?`"),
            (e, t) if t == Ty::json() && e == Ty::dec() => {
                d = d.with_suggestion("read it with `json.as_dec(...)?`")
            }
            (Ty::List(e), Ty::List(a)) if *e == Ty::json() => {
                if let Some(wrap) = json_builder(&a) {
                    d = d.with_suggestion(format!(
                        "every element must be a Json: wrap each one with `json.{wrap}(...)`"
                    ))
                }
            }
            (Ty::Map(_, e), Ty::Map(_, a)) if *e == Ty::json() => {
                if let Some(wrap) = json_builder(&a) {
                    d = d.with_suggestion(format!(
                        "every value must be a Json: wrap each one with `json.{wrap}(...)`"
                    ))
                }
            }
            (x, Ty::Result(inner, _)) if self.subst.unify(&x.clone(), &inner) => {
                d = d.with_suggestion(
                    "this is a Result: unwrap it with `?` or handle it with `match`",
                )
            }
            (x, Ty::Option(inner)) if self.subst.unify(&x.clone(), &inner) => {
                d = d.with_suggestion("this is an Option: handle `None` with `match`")
            }
            _ => {}
        }
        self.diags.push(d);
    }

    fn fn_ref<'e>(&self, e: &'e Expr) -> Option<&'e str> {
        match &e.kind {
            ExprKind::Name(n) if self.lookup(n).is_none() && self.env.fns.contains_key(n) => {
                Some(n)
            }
            ExprKind::Paren(inner) => self.fn_ref(inner),
            _ => None,
        }
    }

    fn fn_ref_exceeds(&mut self, f: &str, span: Span, extra: &[Permission], exp: &FnTy) {
        let list = kavach_perm::render_list(extra);
        self.diags.push(
            Diagnostic::new(
                Code::E0303,
                span,
                format!(
                    "`{f}` needs {list}, but it is used as {}, which allows {}",
                    Ty::Fn(Box::new(exp.clone())),
                    kavach_perm::render_list(&exp.needs)
                ),
            )
            .with_missing(extra.iter().map(ToString::to_string).collect())
            .with_chain(vec![self.cur_fn.clone(), f.to_string()])
            .with_suggestion(format!(
                "pass a function that needs no more than the type allows, or add {list} to the type's needs clause"
            )),
        );
    }

    fn expect(&mut self, e: &Expr, expected: &Ty, context: &str) -> Ty {
        if let Some(f) = self.fn_ref(e)
            && let Ty::Fn(exp) = self.subst.resolve(expected)
        {
            let sig = self.env.fns[f].clone();
            let extra = kavach_perm::missing(&sig.needs, &exp.needs);
            if !extra.is_empty() {
                let f = f.to_string();
                self.fn_ref_exceeds(&f, e.span, &extra, &exp);
                return Ty::Unknown;
            }
            let actual = Ty::Fn(Box::new(FnTy {
                params: sig.params.iter().map(|(_, t)| t.clone()).collect(),
                ret: sig.ret.clone(),
                needs: exp.needs.clone(),
            }));
            if !self.subst.unify(expected, &actual) {
                let own = self.name(f, e.span);
                self.mismatch(e.span, expected, &own, context);
                return Ty::Unknown;
            }
            return actual;
        }
        self.hint = Some(expected.clone());
        let actual = self.expr(e);
        if self.subst.shallow(&actual) == Ty::Never {
            return expected.clone();
        }
        if !self.subst.unify(expected, &actual) {
            self.mismatch(e.span, expected, &actual, context);
            return Ty::Unknown;
        }
        actual
    }

    fn unit_like(&self, t: &Ty) -> bool {
        matches!(self.subst.shallow(t), Ty::Unit | Ty::Never | Ty::Unknown)
    }

    fn block(&mut self, b: &Block) -> Ty {
        let hint = self.hint.take();
        self.scopes.push(HashMap::new());
        let mut diverges = false;
        for s in &b.stmts {
            if self.stmt(s) {
                diverges = true;
            }
        }
        let t = match &b.tail {
            Some(e) => {
                self.hint = hint;
                let t = self.expr(e);
                if diverges { Ty::Never } else { t }
            }
            None if diverges => Ty::Never,
            None => Ty::Unit,
        };
        self.scopes.pop();
        t
    }

    fn finish_binding(
        &mut self,
        value: &Expr,
        annotated: Option<&TypeExpr>,
        keyword: &str,
        name: &str,
    ) -> Ty {
        match annotated {
            Some(te) => {
                let declared = self.resolve_type(te);
                self.expect(
                    value,
                    &declared,
                    "the value does not match the declared type",
                );
                declared
            }
            None => {
                let t = self.expr(value);
                let r = self.subst.resolve(&t);
                if r.has_vars() {
                    let example = r.to_string().replace('_', "Int");
                    self.err_hint(
                        Code::E0208,
                        value.span,
                        format!("the type of this value is not fully known ({r})"),
                        format!(
                            "add the full type, for example `{keyword} {name}: {example} = ...;`"
                        ),
                    );
                    Ty::Unknown
                } else if r == Ty::Never {
                    Ty::Unknown
                } else {
                    r
                }
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            StmtKind::Let { target, ty, value } => {
                match target {
                    LetTarget::Name(n) => {
                        let t = self.finish_binding(value, ty.as_ref(), "let", &n.text);
                        self.bind(&n.text, t, false, n.span);
                    }
                    LetTarget::Discard(_) => match ty {
                        Some(te) => {
                            let declared = self.resolve_type(te);
                            self.expect(
                                value,
                                &declared,
                                "the value does not match the declared type",
                            );
                        }
                        None => {
                            self.expr(value);
                        }
                    },
                }
                false
            }
            StmtKind::Var { name, ty, value } => {
                let t = self.finish_binding(value, ty.as_ref(), "var", &name.text);
                self.bind(&name.text, t, true, name.span);
                false
            }
            StmtKind::Assign { name, value } => {
                match self.lookup(&name.text).cloned() {
                    Some(local) if local.mutable => {
                        self.expect(value, &local.ty, "assignment changes the variable's type");
                    }
                    Some(local) => {
                        let hint = if local.param {
                            "parameters cannot be reassigned; copy it into a `var` first"
                        } else {
                            "declare it with `var` instead of `let` to reassign it"
                        };
                        self.err_hint(
                            Code::E0205,
                            name.span,
                            format!("`{}` cannot be assigned to", name.text),
                            hint,
                        );
                        self.expr(value);
                    }
                    None => {
                        if self.env.consts.contains_key(&name.text)
                            || self.env.fns.contains_key(&name.text)
                        {
                            self.err(
                                Code::E0205,
                                name.span,
                                format!(
                                    "`{}` is a top-level item and cannot be assigned to",
                                    name.text
                                ),
                            );
                        } else {
                            self.err_hint(
                                Code::E0201,
                                name.span,
                                format!("unknown variable `{}`", name.text),
                                "declare it first with `var`",
                            );
                        }
                        self.expr(value);
                    }
                }
                false
            }
            StmtKind::Expr { expr, .. } => {
                let t = self.expr(expr);
                let r = self.subst.resolve(&t);
                self.last_expr_stmt = Some((expr.span, r.clone()));
                if !self.unit_like(&r) {
                    let hint = match r {
                        Ty::Result(_, _) => {
                            "this Result may hold an error: handle it with `?` or `match`, or discard it on purpose with `let _ = ...;`"
                        }
                        _ => "use the value, or discard it on purpose with `let _ = ...;`",
                    };
                    self.err_hint(
                        Code::E0204,
                        expr.span,
                        format!("this {r} value is not used"),
                        hint,
                    );
                }
                r == Ty::Never
            }
            StmtKind::While { cond, body } => {
                self.expect(cond, &Ty::Bool, "a `while` condition must be Bool");
                self.loops += 1;
                let t = self.block(body);
                self.loops -= 1;
                if !self.unit_like(&t) {
                    let shown = self.show(&t);
                    self.err(
                        Code::E0202,
                        body.span,
                        format!("a loop body must be Unit, found {shown}"),
                    );
                }
                false
            }
            StmtKind::For { var, iter, body } => {
                let it = self.expr(iter);
                let elem = self.subst.fresh();
                let elem_ty = if self.subst.unify(&it, &Ty::list(elem.clone())) {
                    self.subst.resolve(&elem)
                } else {
                    let shown = self.show(&it);
                    let hint = if matches!(self.subst.resolve(&it), Ty::Map(_, _)) {
                        "iterate over `map.keys(m)` instead"
                    } else {
                        "use `list.range(from, to)` to loop over numbers"
                    };
                    self.err_hint(
                        Code::E0202,
                        iter.span,
                        format!("`for` loops iterate over a List, found {shown}"),
                        hint,
                    );
                    Ty::Unknown
                };
                self.scopes.push(HashMap::new());
                self.bind(&var.text, elem_ty, false, var.span);
                self.loops += 1;
                let t = self.block(body);
                self.loops -= 1;
                self.scopes.pop();
                if !self.unit_like(&t) {
                    let shown = self.show(&t);
                    self.err(
                        Code::E0202,
                        body.span,
                        format!("a loop body must be Unit, found {shown}"),
                    );
                }
                false
            }
            StmtKind::Return { value } => {
                let ret = self.ret.clone();
                self.expect(
                    value,
                    &ret,
                    "the returned value does not match the function's return type",
                );
                true
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loops == 0 {
                    self.err(
                        Code::E0202,
                        s.span,
                        "`break` and `continue` can only be used inside a loop",
                    );
                }
                true
            }
        }
    }

    fn hinted_fn_ref(&mut self, n: &str, span: Span, hint: &Option<Ty>) -> Option<Ty> {
        let Ty::Fn(h) = self.subst.resolve(hint.as_ref()?) else {
            return None;
        };
        if self.lookup(n).is_some() {
            return None;
        }
        let sig = self.env.fns.get(n)?.clone();
        let extra = kavach_perm::missing(&sig.needs, &h.needs);
        if !extra.is_empty() {
            self.fn_ref_exceeds(n, span, &extra, &h);
            return Some(Ty::Unknown);
        }
        Some(Ty::Fn(Box::new(FnTy {
            params: sig.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: sig.ret.clone(),
            needs: h.needs.clone(),
        })))
    }

    fn expr(&mut self, e: &Expr) -> Ty {
        let hint = self.hint.take();
        match &e.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Dec(_) => Ty::dec(),
            ExprKind::Str(_) => Ty::Str,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Unit => Ty::Unit,
            ExprKind::Paren(inner) => {
                self.hint = hint;
                self.expr(inner)
            }
            ExprKind::Name(n) => match self.hinted_fn_ref(n, e.span, &hint) {
                Some(t) => t,
                None => self.name(n, e.span),
            },
            ExprKind::TypeName(n) => self.type_name_value(n, e.span),
            ExprKind::List(items) => {
                let elem = self.subst.fresh();
                for item in items {
                    self.expect(item, &elem, "list elements must all have the same type");
                }
                Ty::list(elem)
            }
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, e.span),
            ExprKind::Unary { op, expr } => match op {
                UnOp::Neg => {
                    let t = self.expr(expr);
                    if self.subst.resolve(&t) == Ty::dec() {
                        self.note_type(e.span, &Ty::dec());
                        Ty::dec()
                    } else {
                        if !self.subst.unify(&t, &Ty::Int) && self.subst.shallow(&t) != Ty::Never {
                            self.mismatch(expr.span, &Ty::Int, &t, "`-` needs an Int or a Dec");
                        }
                        Ty::Int
                    }
                }
                UnOp::Not => {
                    self.expect(expr, &Ty::Bool, "`not` needs a Bool");
                    Ty::Bool
                }
            },
            ExprKind::Call { callee, args } => self.call(callee, args, e.span),
            ExprKind::Field { expr, name } => self.field(expr, name),
            ExprKind::Try(inner) => self.try_op(inner, e.span),
            ExprKind::If { cond, then, els } => {
                self.expect(cond, &Ty::Bool, "an `if` condition must be Bool");
                self.hint = hint.clone();
                let t1 = self.block(then);
                match els {
                    None => {
                        if !self.unit_like(&t1) {
                            let shown = self.show(&t1);
                            self.err_hint(
                                Code::E0202,
                                e.span,
                                format!("an `if` without `else` must be Unit, but this branch is {shown}"),
                                "add an `else` branch",
                            );
                            return Ty::Unknown;
                        }
                        Ty::Unit
                    }
                    Some(Else::Block(b)) => {
                        self.hint = hint;
                        let t2 = self.block(b);
                        self.join(
                            t1,
                            t2,
                            b.span,
                            "both branches of an `if` must have the same type",
                        )
                    }
                    Some(Else::If(nested)) => {
                        self.hint = hint;
                        let t2 = self.expr(nested);
                        self.join(
                            t1,
                            t2,
                            nested.span,
                            "both branches of an `if` must have the same type",
                        )
                    }
                }
            }
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, e.span, hint),
            ExprKind::Block(b) => {
                self.hint = hint;
                self.block(b)
            }
        }
    }

    fn join(&mut self, t1: Ty, t2: Ty, span: Span, context: &str) -> Ty {
        let a = self.subst.shallow(&t1);
        let b = self.subst.shallow(&t2);
        if a == Ty::Never {
            return t2;
        }
        if b == Ty::Never {
            return t1;
        }
        if !self.subst.unify(&t1, &t2) {
            self.mismatch(span, &t1, &t2, context);
            return Ty::Unknown;
        }
        t1
    }

    fn name(&mut self, n: &str, span: Span) -> Ty {
        if let Some(l) = self.lookup(n) {
            return l.ty.clone();
        }
        if let Some(t) = self.env.consts.get(n) {
            return t.clone();
        }
        if let Some(sig) = self.env.fns.get(n) {
            return Ty::Fn(Box::new(FnTy {
                params: sig.params.iter().map(|(_, t)| t.clone()).collect(),
                ret: sig.ret.clone(),
                needs: sig.needs.clone(),
            }));
        }
        if MODULES.contains(&n) {
            self.err_hint(
                Code::E0201,
                span,
                format!("`{n}` is a module, not a value"),
                format!(
                    "call one of its functions, for example `{n}.{}(...)`",
                    module_functions(n)[0]
                ),
            );
            return Ty::Unknown;
        }
        let mut candidates: Vec<String> =
            self.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
        candidates.extend(self.env.fns.keys().cloned());
        candidates.extend(self.env.consts.keys().cloned());
        let mut d = Diagnostic::new(Code::E0201, span, format!("unknown name `{n}`"));
        if let Some(c) = closest(n, candidates.iter().map(String::as_str)) {
            d = d.with_suggestion(format!("did you mean `{c}`?"));
        }
        self.diags.push(d);
        Ty::Unknown
    }

    fn variant_info(&mut self, n: &str) -> Option<(Ty, Vec<Ty>)> {
        match n {
            "Some" => {
                let t = self.subst.fresh();
                Some((Ty::option(t.clone()), vec![t]))
            }
            "None" => {
                let t = self.subst.fresh();
                Some((Ty::option(t), vec![]))
            }
            "Ok" | "Err" => {
                let t = self.subst.fresh();
                let e = self.subst.fresh();
                let payload = if n == "Ok" { t.clone() } else { e.clone() };
                Some((Ty::result(t, e), vec![payload]))
            }
            _ if ERROR_VARIANTS.contains(&n) => Some((Ty::error(), vec![Ty::Str])),
            _ => self
                .env
                .variants
                .get(n)
                .map(|(en, tys)| (Ty::Named(en.clone()), tys.clone())),
        }
    }

    fn unknown_ctor(&mut self, n: &str, span: Span) {
        let mut candidates: Vec<String> = BUILTIN_VARIANTS.iter().map(|s| s.to_string()).collect();
        candidates.extend(self.env.variants.keys().cloned());
        candidates.extend(self.env.structs.keys().cloned());
        let mut d = Diagnostic::new(
            Code::E0201,
            span,
            format!("unknown variant or struct `{n}`"),
        );
        if let Some(c) = closest(n, candidates.iter().map(String::as_str)) {
            d = d.with_suggestion(format!("did you mean `{c}`?"));
        }
        self.diags.push(d);
    }

    fn type_name_value(&mut self, n: &str, span: Span) -> Ty {
        if let Some((ty, fields)) = self.variant_info(n) {
            if fields.is_empty() {
                return ty;
            }
            self.err_hint(
                Code::E0202,
                span,
                format!(
                    "`{n}` needs {} argument{}",
                    fields.len(),
                    if fields.len() == 1 { "" } else { "s" }
                ),
                format!("write `{n}(...)`"),
            );
            return Ty::Unknown;
        }
        if let Some(fields) = self.env.structs.get(n) {
            let example: Vec<String> = fields.iter().map(|(f, _)| format!("{f}: ...")).collect();
            self.err_hint(
                Code::E0202,
                span,
                format!("struct `{n}` must be built with its fields"),
                format!("write `{n}({})`", example.join(", ")),
            );
            return Ty::Unknown;
        }
        self.unknown_ctor(n, span);
        Ty::Unknown
    }

    fn binary(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr, span: Span) -> Ty {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let ctx = format!("`{}` works on Int only", op.text());
                let l = self.expr(lhs);
                if self.subst.resolve(&l) == Ty::Str && op == BinOp::Add {
                    self.err_hint(
                        Code::E0202,
                        span,
                        "`+` works on Int only",
                        "join strings with `++`",
                    );
                    self.expr(rhs);
                    return Ty::Unknown;
                }
                if self.subst.resolve(&l) == Ty::date() {
                    self.err_hint(
                        Code::E0202,
                        span,
                        format!("`{}` does not work on Date values", op.text()),
                        "move a date with `date.add_days(d, n)` or `date.add_months(d, n)`, and count the days between two dates with `date.days_between(a, b)`",
                    );
                    self.expr(rhs);
                    return Ty::Unknown;
                }
                if self.subst.resolve(&l) == Ty::dec() {
                    if matches!(op, BinOp::Div | BinOp::Rem) {
                        self.err_hint(
                            Code::E0202,
                            span,
                            format!("`{}` does not work on Dec values", op.text()),
                            "divide with `dec.div(a, b, places)`, which rounds to the number of decimal places you choose",
                        );
                        self.expr(rhs);
                        return Ty::Unknown;
                    }
                    let ctx = format!("`{}` on a Dec needs a Dec on the right", op.text());
                    self.expect(rhs, &Ty::dec(), &ctx);
                    self.note_type(span, &Ty::dec());
                    return Ty::dec();
                }
                if !self.subst.unify(&l, &Ty::Int) && self.subst.shallow(&l) != Ty::Never {
                    self.mismatch(lhs.span, &Ty::Int, &l, &ctx);
                }
                self.expect(rhs, &Ty::Int, &ctx);
                Ty::Int
            }
            BinOp::Concat => {
                let ctx = "`++` joins Str values only";
                self.expect(lhs, &Ty::Str, ctx);
                self.expect(rhs, &Ty::Str, ctx);
                Ty::Str
            }
            BinOp::And | BinOp::Or => {
                let ctx = format!("`{}` needs Bool values", op.text());
                self.expect(lhs, &Ty::Bool, &ctx);
                self.expect(rhs, &Ty::Bool, &ctx);
                Ty::Bool
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let l = self.expr(lhs);
                let lt = self.subst.resolve(&l);
                if lt == Ty::dec() {
                    let ctx = format!("`{}` compares a Dec with another Dec", op.text());
                    self.expect(rhs, &lt, &ctx);
                    self.note_type(span, &lt);
                    return Ty::Bool;
                }
                if lt == Ty::date() {
                    let ctx = format!("`{}` compares a Date with another Date", op.text());
                    self.expect(rhs, &lt, &ctx);
                    return Ty::Bool;
                }
                let ctx = format!("`{}` compares two Int, Dec or Date values", op.text());
                if !self.subst.unify(&l, &Ty::Int) && self.subst.shallow(&l) != Ty::Never {
                    self.mismatch(lhs.span, &Ty::Int, &l, &ctx);
                }
                self.expect(rhs, &Ty::Int, &ctx);
                Ty::Bool
            }
            BinOp::Eq | BinOp::Ne => {
                let l = self.expr(lhs);
                let r = self.expr(rhs);
                self.note_type(span, &l);
                if !self.subst.unify(&l, &r) {
                    let ls = self.show(&l);
                    let rs = self.show(&r);
                    self.err(
                        Code::E0202,
                        span,
                        format!(
                            "`{}` compares values of the same type, found {ls} and {rs}",
                            op.text()
                        ),
                    );
                    return Ty::Bool;
                }
                let t = self.subst.resolve(&l);
                if !matches!(t, Ty::Int | Ty::Bool | Ty::Str | Ty::Unknown | Ty::Never)
                    && t != Ty::dec()
                    && t != Ty::date()
                {
                    let hint = match t {
                        Ty::Option(_) | Ty::Result(_, _) | Ty::Named(_) => {
                            "use `match` to inspect the value"
                        }
                        _ => "compare the parts you need, for example with `list.len`",
                    };
                    self.err_hint(
                        Code::E0202,
                        span,
                        format!(
                            "`{}` compares Int, Bool, Str, Dec or Date only, found {t}",
                            op.text()
                        ),
                        hint,
                    );
                }
                Ty::Bool
            }
        }
    }

    fn args_positional(&mut self, args: &[Arg], params: &[Ty], what: &str, span: Span) {
        for a in args {
            if let Some(l) = &a.label {
                self.err(
                    Code::E0202,
                    l.span,
                    format!(
                        "named arguments are only used to build structs; remove `{}:`",
                        l.text
                    ),
                );
            }
        }
        if args.len() != params.len() {
            self.err(
                Code::E0202,
                span,
                format!(
                    "{what} takes {} argument{}, found {}",
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    args.len()
                ),
            );
            for a in args {
                self.expr(&a.value);
            }
            return;
        }
        for (i, (a, p)) in args.iter().zip(params).enumerate() {
            self.expect(&a.value, p, &format!("argument {} of {what}", i + 1));
        }
    }

    fn call(&mut self, callee: &Expr, args: &[Arg], span: Span) -> Ty {
        match &callee.kind {
            ExprKind::Field { expr: target, name } => {
                if let ExprKind::Name(m) = &target.kind
                    && MODULES.contains(&m.as_str())
                    && self.lookup(m).is_none()
                {
                    return self.builtin_call(m, name, callee.span, args, span);
                }
                let t = self.expr(target);
                let r = self.subst.resolve(&t);
                self.note_type(name.span, &r);
                if let Ty::Named(sname) = &r
                    && let Some(fields) = self.env.structs.get(sname)
                    && let Some((_, fty)) = fields.iter().find(|(f, _)| f == &name.text)
                {
                    let fty = fty.clone();
                    return self.call_value(
                        &fty,
                        args,
                        &format!("field `{}`", name.text),
                        &name.text,
                        span,
                    );
                }
                let mut d = Diagnostic::new(
                    Code::E0201,
                    name.span,
                    format!("{r} has no method `{}`: Kavach has no methods", name.text),
                );
                if let Some(m) = method_module(&r) {
                    let subject = match &target.kind {
                        ExprKind::Name(v) => v.clone(),
                        _ => "value".to_string(),
                    };
                    let rest = if args.is_empty() { "" } else { ", ..." };
                    let known = crate::builtins::module_functions(m).contains(&name.text.as_str());
                    let hint = if known {
                        format!(
                            "call the module function instead: `{m}.{}({subject}{rest})`",
                            name.text
                        )
                    } else {
                        match (m, name.text.as_str()) {
                            ("map", "is_empty") => {
                                format!("there is no `map.is_empty`; use `list.len(map.keys({subject})) == 0`")
                            }
                            ("str" | "list", "is_empty") => {
                                format!("there is no `{m}.is_empty`; use `{m}.len({subject}) == 0`")
                            }
                            ("str", "to_string" | "clone" | "to_owned" | "as_str") => {
                                format!("`{subject}` is already a Str; use it directly")
                            }
                            ("str", "push_str") => format!("strings are immutable; write `{subject} = {subject} ++ more;` with `var`"),
                            ("str", "chars" | "bytes") => "there is no character iteration; use `str.slice`, `str.split` or `str.words`".to_string(),
                            ("str", "parse") => format!("use `int.parse({subject})`, which returns `Result<Int, Error>`"),
                            ("list" | "str", "iter" | "into_iter") => format!("loop directly: `for x in {subject} {{ ... }}`"),
                            ("list", "first") => format!("use `list.get({subject}, 0)`"),
                            ("map", "insert") => format!("use `{subject} = map.set({subject}, key, value);`"),
                            ("map", "contains_key") => format!("use `map.has({subject}, key)`"),
                            ("int", "to_string") => format!("use `int.to_str({subject})`"),
                            _ => format!(
                                "there is no `{m}.{}`; the {m} functions are: {}",
                                name.text,
                                crate::builtins::module_functions(m).join(", ")
                            ),
                        }
                    };
                    d = d.with_suggestion(hint);
                }
                self.diags.push(d);
                for a in args {
                    self.expr(&a.value);
                }
                Ty::Unknown
            }
            ExprKind::Name(n) => {
                if let Some(local) = self.lookup(n).cloned() {
                    return self.call_value(&local.ty, args, &format!("`{n}`"), n, span);
                }
                if let Some(sig) = self.env.fns.get(n).cloned() {
                    let params: Vec<Ty> = sig.params.iter().map(|(_, t)| t.clone()).collect();
                    self.args_positional(args, &params, &format!("`{n}`"), span);
                    let extra = kavach_perm::missing(&sig.needs, &self.cur_needs);
                    if !extra.is_empty() {
                        let cur = self.cur_fn.clone();
                        let list = kavach_perm::render_list(&extra);
                        let it = if extra.len() == 1 { "it" } else { "them" };
                        self.diags.push(
                            Diagnostic::new(
                                Code::E0302,
                                span,
                                format!("{cur} calls {n}, which needs {list}, but the needs clause of {cur} does not cover {it}"),
                            )
                            .with_missing(extra.iter().map(ToString::to_string).collect())
                            .with_chain(vec![cur.clone(), n.clone()])
                            .with_suggestion(format!(
                                "add {list} to the needs clause of {cur}, or remove the call"
                            )),
                        );
                    }
                    return sig.ret;
                }
                let t = self.name(n, callee.span);
                self.call_value(&t, args, &format!("`{n}`"), n, span)
            }
            ExprKind::TypeName(n) => {
                if let Some(fields) = self.env.structs.get(n).cloned() {
                    return self.struct_ctor(n, &fields, args, span);
                }
                if n == "HttpResponse" {
                    let fields = crate::builtins::http_response_fields();
                    return self.struct_ctor(n, &fields, args, span);
                }
                if let Some((ty, params)) = self.variant_info(n) {
                    if params.is_empty() {
                        self.err_hint(
                            Code::E0202,
                            span,
                            format!("`{n}` takes no arguments"),
                            format!("write `{n}` without parentheses"),
                        );
                        for a in args {
                            self.expr(&a.value);
                        }
                        return ty;
                    }
                    self.args_positional(args, &params, &format!("`{n}`"), span);
                    return ty;
                }
                self.unknown_ctor(n, callee.span);
                for a in args {
                    self.expr(&a.value);
                }
                Ty::Unknown
            }
            _ => {
                let t = self.expr(callee);
                self.call_value(&t, args, "this expression", "(function value)", span)
            }
        }
    }

    fn call_value(&mut self, t: &Ty, args: &[Arg], what: &str, chain: &str, span: Span) -> Ty {
        match self.subst.resolve(t) {
            Ty::Fn(f) => {
                self.args_positional(args, &f.params, what, span);
                let extra = kavach_perm::missing(&f.needs, &self.cur_needs);
                if !extra.is_empty() {
                    let cur = self.cur_fn.clone();
                    let list = kavach_perm::render_list(&extra);
                    let it = if extra.len() == 1 { "it" } else { "them" };
                    self.diags.push(
                        Diagnostic::new(
                            Code::E0304,
                            span,
                            format!(
                                "{cur} calls {what}, which needs {list} (its type is {}), but the needs clause of {cur} does not cover {it}",
                                Ty::Fn(f.clone())
                            ),
                        )
                        .with_missing(extra.iter().map(ToString::to_string).collect())
                        .with_chain(vec![cur.clone(), chain.to_string()])
                        .with_suggestion(format!(
                            "add {list} to the needs clause of {cur}, or remove the call"
                        )),
                    );
                }
                f.ret.clone()
            }
            Ty::Unknown => {
                for a in args {
                    self.expr(&a.value);
                }
                Ty::Unknown
            }
            other => {
                self.err(
                    Code::E0202,
                    span,
                    format!("{what} is {other}, which cannot be called"),
                );
                for a in args {
                    self.expr(&a.value);
                }
                Ty::Unknown
            }
        }
    }

    fn struct_ctor(&mut self, n: &str, fields: &[(String, Ty)], args: &[Arg], span: Span) -> Ty {
        let expected: Vec<String> = fields.iter().map(|(f, _)| format!("{f}: ...")).collect();
        let hint = format!(
            "write `{n}({})` with every field, in declaration order",
            expected.join(", ")
        );
        let labels_ok = args.len() == fields.len()
            && args
                .iter()
                .zip(fields)
                .all(|(a, (f, _))| a.label.as_ref().map(|l| &l.text) == Some(f));
        if !labels_ok {
            self.err_hint(
                Code::E0202,
                span,
                format!("struct `{n}` must be built with all of its fields, named and in order"),
                hint,
            );
            for a in args {
                self.expr(&a.value);
            }
            return Ty::Named(n.to_string());
        }
        for (a, (f, t)) in args.iter().zip(fields) {
            self.expect(&a.value, t, &format!("field `{f}` of `{n}`"));
        }
        Ty::Named(n.to_string())
    }

    fn builtin_call(
        &mut self,
        module: &str,
        name: &Name,
        callee_span: Span,
        args: &[Arg],
        span: Span,
    ) -> Ty {
        let sig = match builtins::lookup(module, &name.text, &mut self.subst) {
            Some(s) => s,
            None => {
                let fns = module_functions(module);
                let mut d = Diagnostic::new(
                    Code::E0201,
                    name.span,
                    format!("module `{module}` has no function `{}`", name.text),
                );
                d = match closest(&name.text, fns.iter().copied()) {
                    Some(c) => d.with_suggestion(format!("did you mean `{module}.{c}`?")),
                    None => d.with_suggestion(format!("`{module}` provides: {}", fns.join(", "))),
                };
                self.diags.push(d);
                for a in args {
                    self.expr(&a.value);
                }
                return Ty::Unknown;
            }
        };
        self.args_positional(
            args,
            &sig.params,
            &format!("`{module}.{}`", name.text),
            span,
        );
        if let Some(kind) = sig.permission {
            let literal =
                sig.checked_arg
                    .and_then(|i| args.get(i))
                    .and_then(|a| match &a.value.kind {
                        ExprKind::Str(s) => Some((s.clone(), a.value.span)),
                        _ => None,
                    });
            self.check_operation(
                kind,
                &format!("{module}.{}", name.text),
                callee_span,
                literal,
            );
        }
        for (c, t) in &sig.constraints {
            self.note_type(span, t);
            let r = self.subst.resolve(t);
            let ok = matches!(r, Ty::Int | Ty::Str | Ty::Unknown | Ty::Var(_))
                || r == Ty::date()
                || (*c == Constraint::Sortable && r == Ty::dec());
            if !ok {
                let msg = match c {
                    Constraint::Sortable => {
                        format!(
                            "`list.sort` sorts lists of Int, Str, Dec or Date only, found List<{r}>"
                        )
                    }
                    Constraint::MapKey => format!("map keys must be Int, Str or Date, found {r}"),
                };
                self.err(Code::E0202, span, msg);
            }
        }
        sig.ret
    }

    fn field(&mut self, target: &Expr, name: &Name) -> Ty {
        if let ExprKind::Name(m) = &target.kind
            && MODULES.contains(&m.as_str())
            && self.lookup(m).is_none()
        {
            self.err_hint(
                Code::E0201,
                name.span,
                format!(
                    "`{m}.{}` is a module function and must be called",
                    name.text
                ),
                format!("write `{m}.{}(...)`", name.text),
            );
            return Ty::Unknown;
        }
        let t = self.expr(target);
        let r = self.subst.resolve(&t);
        self.note_type(name.span, &r);
        let fields = match &r {
            Ty::Named(n) if n == "HttpResponse" => crate::builtins::http_response_fields(),
            Ty::Named(n) => match self.env.structs.get(n) {
                Some(f) => f.clone(),
                None => Vec::new(),
            },
            Ty::Unknown => return Ty::Unknown,
            _ => Vec::new(),
        };
        if let Some((_, t)) = fields.iter().find(|(f, _)| f == &name.text) {
            return t.clone();
        }
        let mut d = Diagnostic::new(
            Code::E0201,
            name.span,
            format!("{r} has no field `{}`", name.text),
        );
        if let Some(c) = closest(&name.text, fields.iter().map(|(f, _)| f.as_str())) {
            d = d.with_suggestion(format!("did you mean `{c}`?"));
        } else if r == Ty::json() {
            d = d.with_suggestion(format!(
                "read a JSON field with `json.get(value, \"{}\")?`",
                name.text
            ));
        } else if let Some(m) = method_module(&r) {
            d = d.with_suggestion(format!(
                "Kavach has no methods; use `{m}.{}(value)` if that function exists",
                name.text
            ));
        }
        self.diags.push(d);
        Ty::Unknown
    }

    fn try_op(&mut self, inner: &Expr, span: Span) -> Ty {
        let t = self.expr(inner);
        let r = self.subst.resolve(&t);
        let ret = self.subst.resolve(&self.ret);
        match (&r, &ret) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => Ty::Unknown,
            (Ty::Result(ok, e1), Ty::Result(_, e2)) => {
                if !self.subst.unify(e1, e2) {
                    self.err_hint(
                        Code::E0202,
                        span,
                        format!("`?` here would return an error of type {}, but the function's error type is {}", self.show(e1), self.show(e2)),
                        "handle the error with `match` and convert it",
                    );
                }
                (**ok).clone()
            }
            (Ty::Option(inner_t), Ty::Option(_)) => (**inner_t).clone(),
            (Ty::Result(_, _), _) | (Ty::Option(_), _) => {
                let kind = if matches!(r, Ty::Result(_, _)) {
                    "Result"
                } else {
                    "Option"
                };
                self.err_hint(
                    Code::E0202,
                    span,
                    format!("`?` on a {kind} can only be used in a function that returns a {kind}; this one returns {ret}"),
                    if kind == "Result" {
                        "change the return type to `Result<..., Error>` or handle the error with `match`"
                    } else {
                        "handle `None` with `match`"
                    },
                );
                Ty::Unknown
            }
            _ => {
                self.err(
                    Code::E0202,
                    span,
                    format!("`?` needs a Result or Option, found {r}"),
                );
                Ty::Unknown
            }
        }
    }

    fn pattern(&mut self, p: &Pattern, ty: &Ty, bound: &mut HashMap<String, Span>) {
        let check_lit = |c: &mut Checker, lit: Ty| {
            if !c.subst.unify(ty, &lit) {
                let shown = c.show(ty);
                c.err(
                    Code::E0202,
                    p.span,
                    format!("this pattern is {lit}, but the value being matched is {shown}"),
                );
            }
        };
        match &p.kind {
            PatternKind::Wildcard => {}
            PatternKind::Bind(n) => {
                if bound.insert(n.clone(), p.span).is_some() {
                    self.err(
                        Code::E0207,
                        p.span,
                        format!("`{n}` is bound more than once in this pattern"),
                    );
                }
                let t = self.subst.resolve(ty);
                self.bind(n, t, false, p.span);
            }
            PatternKind::Int(_) => check_lit(self, Ty::Int),
            PatternKind::Str(_) => check_lit(self, Ty::Str),
            PatternKind::Bool(_) => check_lit(self, Ty::Bool),
            PatternKind::Unit => check_lit(self, Ty::Unit),
            PatternKind::Variant { name, args } => {
                let (vty, fields) = match self.variant_info(&name.text) {
                    Some(x) => x,
                    None => {
                        self.unknown_ctor(&name.text, name.span);
                        for a in args {
                            self.pattern(a, &Ty::Unknown, bound);
                        }
                        return;
                    }
                };
                if !self.subst.unify(ty, &vty) {
                    let shown = self.show(ty);
                    let vshown = self.show(&vty);
                    self.err(
                        Code::E0202,
                        name.span,
                        format!(
                            "`{}` belongs to {vshown}, but the value being matched is {shown}",
                            name.text
                        ),
                    );
                    for a in args {
                        self.pattern(a, &Ty::Unknown, bound);
                    }
                    return;
                }
                if args.len() != fields.len() {
                    self.err(
                        Code::E0202,
                        p.span,
                        format!(
                            "`{}` has {} field{}, but the pattern has {}",
                            name.text,
                            fields.len(),
                            if fields.len() == 1 { "" } else { "s" },
                            args.len()
                        ),
                    );
                    for a in args {
                        self.pattern(a, &Ty::Unknown, bound);
                    }
                    return;
                }
                for (a, f) in args.iter().zip(&fields) {
                    self.pattern(a, f, bound);
                }
            }
        }
    }

    fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm], span: Span, hint: Option<Ty>) -> Ty {
        let st = self.expr(scrutinee);
        let mut result: Option<Ty> = None;
        for arm in arms {
            self.scopes.push(HashMap::new());
            let mut bound = HashMap::new();
            self.pattern(&arm.pattern, &st, &mut bound);
            self.hint = hint.clone();
            let t = self.expr(&arm.body);
            self.scopes.pop();
            result = Some(match result {
                None => t,
                Some(prev) => self.join(
                    prev,
                    t,
                    arm.body.span,
                    "all arms of a `match` must have the same type",
                ),
            });
        }
        let resolved = self.subst.resolve(&st);
        if !resolved.has_unknown() && !resolved.has_vars() {
            let pats: Vec<exhaust::Pat> = arms.iter().map(|a| exhaust::lower(&a.pattern)).collect();
            if let Some(missing) = exhaust::missing(self, &pats, &resolved) {
                self.err_hint(
                    Code::E0203,
                    Span {
                        start: span.start,
                        end: scrutinee.span.end,
                    },
                    format!("this `match` on {resolved} does not cover {missing}"),
                    "add the missing arms, or a final `_ => ...` arm",
                );
            }
        }
        result.unwrap_or(Ty::Never)
    }
}

fn json_builder(t: &Ty) -> Option<&'static str> {
    match t {
        Ty::Int => Some("int"),
        Ty::Bool => Some("bool"),
        Ty::Str => Some("string"),
        t if *t == Ty::dec() => Some("dec"),
        _ => None,
    }
}
