//! Checks names and types, and explains mistakes.

use crate::ast::*;
use num_traits::ToPrimitive;
use std::collections::HashMap;

pub fn check(functions: &[Function]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut seen: HashMap<&str, &Function> = HashMap::new();
    for f in functions {
        if let Some(first) = seen.insert(&f.name, f) {
            problems.push(Problem {
                file: f.file.clone(),
                line: f.pos.line,
                column: f.pos.col,
                message: format!("There are two functions named `{}` (the other is at {}:{})", f.name, first.file, first.pos.line),
                fix: "rename one of them".into(),
            });
        }
    }
    for f in functions {
        let mut c = Checker { f, functions: &seen, vars: Vec::new(), problems: &mut problems, place: Place::Code };
        c.function();
    }
    problems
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
    f: &'a Function,
    functions: &'a HashMap<&'a str, &'a Function>,
    vars: Vec<Var>,
    problems: &'a mut Vec<Problem>,
    place: Place,
}

/// `None` means a problem was already reported, so nothing more is said about it.
type Checked = Option<Type>;

impl Checker<'_> {
    fn report(&mut self, pos: Pos, message: impl Into<String>, fix: impl Into<String>) {
        self.problems.push(Problem {
            file: self.f.file.clone(),
            line: pos.line,
            column: pos.col,
            message: message.into(),
            fix: fix.into(),
        });
    }

    fn function(&mut self) {
        let f = self.f;
        for p in &f.params {
            self.declare(Var { name: p.name.clone(), ty: p.ty, mutable: false, param: true }, p.pos);
        }
        for (place, rules) in [(Place::Requires, &f.requires), (Place::Ensures, &f.ensures)] {
            self.place = place;
            for rule in rules {
                self.expect(&rule.expr, Type::Bool, "A rule must be true or false");
            }
        }
        self.place = Place::Code;
        if let Some(body) = &f.body
            && !self.block(body)
        {
            self.report(f.pos, format!("`{}` can reach its end without returning a value", f.name), "add a `return` that covers the remaining cases");
        }
    }

    fn declare(&mut self, var: Var, pos: Pos) {
        if self.vars.iter().any(|v| v.name == var.name) {
            self.report(pos, format!("The name `{}` is already used here", var.name), "choose another name; in Kavach no name can hide another");
        } else if self.functions.contains_key(var.name.as_str()) {
            self.report(pos, format!("`{}` is already the name of a function", var.name), "choose another name; in Kavach no name can hide another");
        }
        self.vars.push(var);
    }

    /// Returns whether every path through the block returns a value.
    fn block(&mut self, stmts: &[Stmt]) -> bool {
        let outer = self.vars.len();
        let mut returns = false;
        for stmt in stmts {
            let pos = match stmt {
                Stmt::Declare { pos, .. } | Stmt::Assign { pos, .. } | Stmt::If { pos, .. } | Stmt::Return { pos, .. } => *pos,
            };
            if returns {
                self.report(pos, "This code can never run, because the function has already returned", "remove it, or move the `return` below it");
                break;
            }
            returns = self.stmt(stmt);
        }
        self.vars.truncate(outer);
        returns
    }

    fn stmt(&mut self, stmt: &Stmt) -> bool {
        match stmt {
            Stmt::Declare { name, mutable, ty, value, pos } => {
                let found = match ty {
                    Some(ty) => self.expect(value, *ty, &format!("`{name}` is declared as {ty}")).or(Some(*ty)),
                    None => self.expr(value),
                };
                // On an error, carry on with a guess so later lines are still checked.
                self.declare(Var { name: name.clone(), ty: found.unwrap_or(Type::Int), mutable: *mutable, param: false }, *pos);
                false
            }
            Stmt::Assign { name, value, pos } => {
                match self.vars.iter().find(|v| v.name == *name) {
                    None => {
                        self.unknown(name, *pos, &format!("to create it, write `var {name} = ...`"));
                        self.expr(value);
                    }
                    Some(v) => {
                        let (ty, mutable, param) = (v.ty, v.mutable, v.param);
                        if param {
                            self.report(*pos, format!("`{name}` is an input, and inputs never change"), format!("copy it first, like `var new_{name} = {name}`"));
                        } else if !mutable {
                            self.report(*pos, format!("`{name}` was made with `let`, so it never changes"), format!("declare it with `var {name} = ...` instead"));
                        }
                        self.expect(value, ty, &format!("`{name}` holds {ty}"));
                    }
                }
                false
            }
            Stmt::If { cond, then, otherwise, .. } => {
                self.expect(cond, Type::Bool, "An `if` condition must be true or false");
                let first = self.block(then);
                let second = otherwise.as_ref().is_some_and(|b| self.block(b));
                first && second
            }
            Stmt::Return { value, .. } => {
                let ty = self.f.returns;
                self.expect(value, ty, &format!("`{}` returns {ty}", self.f.name));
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

    fn expect(&mut self, e: &Expr, wanted: Type, why: &str) -> Checked {
        let found = self.expr(e)?;
        if found != wanted {
            let fix = match wanted {
                Type::Bool => "compare it with something, like `x > 0`",
                Type::Int => "use a number here",
            };
            self.report(e.pos, format!("{why}, but `{e}` is {found}"), fix);
            return None;
        }
        Some(found)
    }

    fn expr(&mut self, e: &Expr) -> Checked {
        match &e.kind {
            ExprKind::Int(n) => {
                if self.place == Place::Code && n.to_i64().is_none() {
                    self.report(e.pos, format!("`{n}` does not fit in Int"), format!("Int goes from {} to {}", i64::MIN, i64::MAX));
                    return None;
                }
                Some(Type::Int)
            }
            ExprKind::Bool(_) => Some(Type::Bool),
            ExprKind::Name(name) => match self.vars.iter().find(|v| v.name == *name) {
                Some(v) => Some(v.ty),
                None => {
                    self.unknown(name, e.pos, "");
                    None
                }
            },
            ExprKind::Result => {
                if self.place != Place::Ensures {
                    self.report(e.pos, "`result` is only known after the function returns", "use it only in `ensures`");
                    return None;
                }
                Some(self.f.returns)
            }
            ExprKind::Neg(a) => self.expect(a, Type::Int, "`-` needs a number"),
            ExprKind::Not(a) => self.expect(a, Type::Bool, "`not` needs true or false"),
            ExprKind::Arith(op, a, b) => {
                let why = format!("`{op}` needs numbers");
                let (a, b) = (self.expect(a, Type::Int, &why), self.expect(b, Type::Int, &why));
                a.and(b)
            }
            ExprKind::Compare(first, rest) => {
                let ty = self.expr(first);
                let mut ok = ty.is_some();
                for (op, right) in rest {
                    let equality = matches!(op, Cmp::Eq | Cmp::Ne);
                    ok &= match ty {
                        Some(Type::Bool) if !equality => {
                            self.report(e.pos, format!("`{op}` needs numbers, but `{first}` is Bool"), "use `==` or `!=` to compare true and false");
                            false
                        }
                        Some(ty) => self.expect(right, ty, &format!("Both sides of `{op}` must have the same type, and the other side is {ty}")).is_some(),
                        None => self.expr(right).is_some(),
                    };
                }
                ok.then_some(Type::Bool)
            }
            ExprKind::And(a, b) | ExprKind::Or(a, b) | ExprKind::Implies(a, b) => {
                let word = match e.kind {
                    ExprKind::And(..) => "and",
                    ExprKind::Or(..) => "or",
                    _ => "implies",
                };
                if word == "implies" && self.place == Place::Code {
                    self.report(e.pos, "`implies` is only for rules", "in code, use `if`");
                    return None;
                }
                let why = format!("`{word}` needs true or false on both sides");
                let (a, b) = (self.expect(a, Type::Bool, &why), self.expect(b, Type::Bool, &why));
                a.and(b)
            }
        }
    }
}
