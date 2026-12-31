//! Checks names and types, explains mistakes, and works out the type of every
//! expression so that later stages do not have to.

use crate::ast::*;
use num_traits::ToPrimitive;
use std::collections::HashMap;

/// Check a whole project, and put called functions before their callers.
pub fn check(project: &mut Project) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut functions: HashMap<String, Signature> = HashMap::new();
    for f in &project.functions {
        let signature = Signature { params: f.params.clone(), returns: f.returns.clone(), file: f.file.clone(), line: f.pos.line };
        if let Some(first) = functions.insert(f.name.clone(), signature) {
            problems.push(Problem {
                file: f.file.clone(),
                line: f.pos.line,
                column: f.pos.col,
                message: format!("There are two functions named `{}` (the other is at {}:{})", f.name, first.file, first.line),
                fix: "rename one of them".into(),
            });
        }
    }
    for f in &mut project.functions {
        let mut c = Checker {
            name: f.name.clone(),
            file: f.file.clone(),
            returns: f.returns.clone(),
            functions: &functions,
            vars: Vec::new(),
            calls: Vec::new(),
            problems: &mut problems,
            place: Place::Code,
        };
        c.function(f);
        f.calls = c.calls;
    }
    if problems.is_empty() {
        problems.extend(called_first(project).err());
    }
    problems
}

/// Sort functions so that each comes after the ones it calls.
fn called_first(project: &mut Project) -> Result<(), Problem> {
    let index: HashMap<&str, usize> = project.functions.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
    let mut order = Vec::new();
    // 0: not visited, 1: being visited, 2: done.
    let mut state = vec![0u8; project.functions.len()];
    for start in 0..project.functions.len() {
        // Each entry is a function and how many of its calls have been followed.
        let mut path = vec![(start, 0)];
        while let Some((i, next)) = path.pop() {
            let f = &project.functions[i];
            if next == 0 {
                if state[i] == 2 {
                    continue;
                }
                state[i] = 1;
            }
            let Some(called) = f.calls.get(next) else {
                state[i] = 2;
                order.push(i);
                continue;
            };
            path.push((i, next + 1));
            let called = index[called.as_str()];
            match state[called] {
                1 => {
                    let start = path.iter().position(|(i, _)| *i == called).expect("on the path");
                    let mut names: Vec<String> = path[start..].iter().map(|(i, _)| format!("`{}`", project.functions[*i].name)).collect();
                    names.push(names[0].clone());
                    let f = &project.functions[called];
                    return Err(Problem {
                        file: f.file.clone(),
                        line: f.pos.line,
                        column: f.pos.col,
                        message: format!("A function cannot call itself, directly or through others: {}", names.join(" calls ")),
                        fix: "use a loop, or move the shared part into another function".into(),
                    });
                }
                0 => path.push((called, 0)),
                _ => {}
            }
        }
    }
    let mut slots: Vec<Option<Function>> = std::mem::take(&mut project.functions).into_iter().map(Some).collect();
    project.functions = order.into_iter().map(|i| slots[i].take().expect("each function once")).collect();
    project.index = project.functions.iter().enumerate().map(|(i, f)| (f.name.clone(), i)).collect();
    for i in 0..project.functions.len() {
        let f = &project.functions[i];
        let own = f.body.is_none().then(|| f.name.clone());
        let missing = own.or_else(|| f.calls.iter().find_map(|name| project.get(name).missing_code.clone()));
        project.functions[i].missing_code = missing;
    }
    Ok(())
}

struct Signature {
    params: Vec<Param>,
    returns: Type,
    file: String,
    line: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Requires,
    Ensures,
    Code,
}

struct Var {
    name: String,
    ty: Type,
    mutable: bool,
    param: bool,
}

struct Checker<'a> {
    name: String,
    file: String,
    returns: Type,
    functions: &'a HashMap<String, Signature>,
    vars: Vec<Var>,
    calls: Vec<String>,
    problems: &'a mut Vec<Problem>,
    place: Place,
}

/// `None` means a problem was already reported, so nothing more is said about it.
type Checked = Option<Type>;

impl Checker<'_> {
    fn report(&mut self, pos: Pos, message: impl Into<String>, fix: impl Into<String>) {
        self.problems.push(Problem {
            file: self.file.clone(),
            line: pos.line,
            column: pos.col,
            message: message.into(),
            fix: fix.into(),
        });
    }

    fn function(&mut self, f: &mut Function) {
        for p in &f.params {
            self.declare(Var { name: p.name.clone(), ty: p.ty.clone(), mutable: false, param: true }, p.pos);
        }
        for (place, rules) in [(Place::Requires, &mut f.requires), (Place::Ensures, &mut f.ensures)] {
            self.place = place;
            for rule in rules {
                self.expect(&mut rule.expr, &Type::Bool, "A rule must be true or false");
            }
        }
        self.place = Place::Code;
        if let Some(body) = &mut f.body
            && !self.block(body)
        {
            self.report(f.pos, format!("`{}` can reach its end without returning a value", f.name), "add a `return` that covers the remaining cases");
        }
    }

    fn declare(&mut self, var: Var, pos: Pos) {
        if self.vars.iter().any(|v| v.name == var.name) {
            self.report(pos, format!("The name `{}` is already used here", var.name), "choose another name; in Kavach no name can hide another");
        } else if self.functions.contains_key(&var.name) {
            self.report(pos, format!("`{}` is already the name of a function", var.name), "choose another name; in Kavach no name can hide another");
        }
        self.vars.push(var);
    }

    /// Returns whether every path through the block returns a value.
    fn block(&mut self, stmts: &mut [Stmt]) -> bool {
        let outer = self.vars.len();
        let mut returns = false;
        for stmt in stmts {
            if returns {
                self.report(stmt.pos(), "This code can never run, because the function has already returned", "remove it, or move the `return` below it");
                break;
            }
            returns = self.stmt(stmt);
        }
        self.vars.truncate(outer);
        returns
    }

    fn stmt(&mut self, stmt: &mut Stmt) -> bool {
        match stmt {
            Stmt::Declare { name, mutable, ty, value, pos } => {
                let found = match ty {
                    Some(ty) => self.expect(value, ty, &format!("`{name}` is declared as {ty}")).or(Some(ty.clone())),
                    None => self.expr(value),
                };
                // On an error, carry on with a guess so later lines are still checked.
                self.declare(Var { name: name.clone(), ty: found.unwrap_or_default(), mutable: *mutable, param: false }, *pos);
                false
            }
            Stmt::Assign { name, value, pos } => {
                match self.vars.iter().find(|v| v.name == *name) {
                    None => {
                        self.unknown(name, *pos, &format!("to create it, write `var {name} = ...`"));
                        self.expr(value);
                    }
                    Some(v) => {
                        let (ty, mutable, param) = (v.ty.clone(), v.mutable, v.param);
                        if param {
                            self.report(*pos, format!("`{name}` is an input, and inputs never change"), format!("copy it first, like `var new_{name} = {name}`"));
                        } else if !mutable {
                            self.report(*pos, format!("`{name}` was made with `let`, so it never changes"), format!("declare it with `var {name} = ...` instead"));
                        }
                        self.expect(value, &ty, &format!("`{name}` holds {ty}"));
                    }
                }
                false
            }
            Stmt::If { cond, then, otherwise, .. } => {
                self.expect(cond, &Type::Bool, "An `if` condition must be true or false");
                let first = self.block(then);
                let second = otherwise.as_mut().is_some_and(|b| self.block(b));
                first && second
            }
            Stmt::Return { value, .. } => {
                let ty = self.returns.clone();
                self.expect(value, &ty, &format!("`{}` returns {ty}", self.name));
                true
            }
        }
    }

    fn unknown(&mut self, name: &str, pos: Pos, extra: &str) {
        let known: Vec<String> = self.vars.iter().map(|v| format!("`{}`", v.name)).collect();
        let known = if known.is_empty() { "no names are available here".into() } else { format!("names available here: {}", known.join(", ")) };
        let fix = if extra.is_empty() { known } else { format!("{extra}; {known}") };
        self.report(pos, format!("There is nothing named `{name}` here"), fix);
    }

    fn expect(&mut self, e: &mut Expr, wanted: &Type, why: &str) -> Checked {
        let found = self.expr(e)?;
        if found != *wanted {
            let fix = match wanted {
                Type::Bool => "compare it with something, like `x > 0`",
                Type::Int => "use a number here",
            };
            self.report(e.pos, format!("{why}, but `{e}` is {found}"), fix);
            return None;
        }
        Some(found)
    }

    fn expr(&mut self, e: &mut Expr) -> Checked {
        let ty = self.type_of(e)?;
        e.ty = ty.clone();
        Some(ty)
    }

    fn type_of(&mut self, e: &mut Expr) -> Checked {
        let (pos, shown) = (e.pos, e.to_string());
        match &mut e.kind {
            ExprKind::Int(n) => {
                if self.place == Place::Code && n.to_i64().is_none() {
                    let message = format!("`{n}` does not fit in Int");
                    self.report(pos, message, format!("Int goes from {} to {}", i64::MIN, i64::MAX));
                    return None;
                }
                Some(Type::Int)
            }
            ExprKind::Bool(_) => Some(Type::Bool),
            ExprKind::Name(name) => match self.vars.iter().find(|v| v.name == *name) {
                Some(v) => Some(v.ty.clone()),
                None => {
                    let name = name.clone();
                    self.unknown(&name, pos, "");
                    None
                }
            },
            ExprKind::Result => {
                if self.place != Place::Ensures {
                    self.report(pos, "`result` is only known after the function returns", "use it only in `ensures`");
                    return None;
                }
                Some(self.returns.clone())
            }
            ExprKind::Neg(a) => self.expect(a, &Type::Int, "`-` needs a number"),
            ExprKind::Not(a) => self.expect(a, &Type::Bool, "`not` needs true or false"),
            ExprKind::Arith(op, a, b) => {
                let why = format!("`{op}` needs numbers");
                let (a, b) = (self.expect(a, &Type::Int, &why), self.expect(b, &Type::Int, &why));
                a.and(b)
            }
            ExprKind::Compare(first, rest) => {
                let ty = self.expr(first);
                let mut ok = ty.is_some();
                for (op, right) in rest {
                    let equality = matches!(op, Cmp::Eq | Cmp::Ne);
                    ok &= match &ty {
                        Some(Type::Bool) if !equality => {
                            self.report(pos, format!("`{op}` needs numbers, but `{first}` is Bool"), "use `==` or `!=` to compare true and false");
                            false
                        }
                        Some(ty) => self.expect(right, ty, &format!("Both sides of `{op}` must have the same type, and the other side is {ty}")).is_some(),
                        None => self.expr(right).is_some(),
                    };
                }
                ok.then_some(Type::Bool)
            }
            ExprKind::Implies(..) if self.place == Place::Code => {
                self.report(pos, "`implies` is only for rules", "in code, use `if`");
                None
            }
            ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b) => {
                let why = "`and`, `or` and `implies` need true or false on both sides";
                let (a, b) = (self.expect(a, &Type::Bool, why), self.expect(b, &Type::Bool, why));
                a.and(b)
            }
            ExprKind::Call(name, args) => {
                if self.place != Place::Code {
                    self.report(pos, format!("A rule cannot call `{name}`"), "write the condition here; otherwise changing that function could quietly change this rule");
                    return None;
                }
                let functions = self.functions;
                let Some(f) = functions.get(name.as_str()) else {
                    self.report(pos, format!("There is no function named `{name}`"), "check the spelling, or write this function");
                    args.iter_mut().for_each(|a| drop(self.expr(a)));
                    return None;
                };
                if !self.calls.contains(name) {
                    self.calls.push(name.clone());
                }
                if args.len() != f.params.len() {
                    let params: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
                    self.report(pos, format!("`{shown}` gives {} input{}, but `{name}` takes {}", args.len(), if args.len() == 1 { "" } else { "s" }, f.params.len()), format!("its inputs are ({})", params.join(", ")));
                    return None;
                }
                let mut ok = true;
                for (a, p) in args.iter_mut().zip(&f.params) {
                    ok &= self.expect(a, &p.ty, &format!("`{name}` needs {} for `{}`", p.ty, p.name)).is_some();
                }
                ok.then(|| f.returns.clone())
            }
        }
    }
}
