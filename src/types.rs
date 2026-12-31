//! Checks names and types, explains mistakes, and works out the type of every
//! expression so that later stages do not have to.

use crate::ast::*;
use num_traits::ToPrimitive;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

type DataTypes = HashMap<String, Arc<DataType>>;

fn resolve(ty: &mut Type, lookup: &mut impl FnMut(&str) -> Result<Arc<DataType>, String>) -> Result<(), String> {
    match ty {
        Type::Named(name) => *ty = Type::Data(lookup(name)?),
        Type::List(element) => resolve(element, lookup)?,
        _ => {}
    }
    Ok(())
}

fn collect_types(ty: &Type, found: &mut Vec<Arc<DataType>>) {
    match ty {
        Type::List(element) => collect_types(element, found),
        Type::Data(data) if !found.iter().any(|d| d.name == data.name) => {
            for dependency in data.dependencies() { collect_types(dependency, found); }
            found.push(data.clone());
        }
        _ => {}
    }
}

fn resolve_data(name: &str, definitions: &HashMap<String, &DataType>, ready: &mut DataTypes, path: &mut Vec<String>) -> Result<Arc<DataType>, String> {
    if let Some(data) = ready.get(name) { return Ok(data.clone()); }
    let mut data = (*definitions.get(name).ok_or_else(|| format!("`{name}` is not a type"))?).clone();
    if path.len() >= 48 || path.iter().any(|n| n == name) {
        return Err(format!("`{name}` is part of a recursive or deeply nested data type"));
    }
    path.push(name.into());
    let mut names = HashSet::new();
    let mut fields = |fields: &mut [Param]| {
        let mut names = HashSet::new();
        for field in fields {
            if !field.name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') || !names.insert(field.name.clone()) {
                return Err(format!("`{}` must be a unique field name beginning with a lowercase letter or `_`", field.name));
            }
            resolve(&mut field.ty, &mut |dependency| resolve_data(dependency, definitions, ready, path))?;
        }
        Ok(())
    };
    match &mut data.kind {
        DataKind::Struct(members) if !members.is_empty() => fields(members)?,
        DataKind::Enum(variants) if !variants.is_empty() => {
            for variant in variants {
                if !variant.name.starts_with(|c: char| c.is_ascii_uppercase()) || !names.insert(variant.name.clone()) {
                    return Err(format!("`{}` must be a unique variant beginning with an uppercase letter", variant.name));
                }
                fields(&mut variant.fields)?;
            }
        }
        _ => return Err(format!("`{name}` must have at least one member")),
    }
    path.pop();
    let data = Arc::new(data);
    ready.insert(name.into(), data.clone());
    Ok(data)
}

fn data_types(project: &Project) -> Result<DataTypes, Problem> {
    let mut definitions = HashMap::new();
    let problem = |data: &DataType, message| Problem {
        file: data.file.clone(), line: data.pos.line, column: data.pos.col, message,
        fix: "use unique, defined, non-recursive types and member names".into(),
    };
    for data in &project.data_types {
        if matches!(data.name.as_str(), "Int" | "Bool" | "Decimal" | "List" | "Text") || definitions.insert(data.name.clone(), data).is_some() {
            return Err(problem(data, format!("The type name `{}` is already used", data.name)));
        }
    }
    let mut ready = HashMap::new();
    for data in &project.data_types {
        resolve_data(&data.name, &definitions, &mut ready, &mut Vec::new()).map_err(|message| problem(data, message))?;
    }
    Ok(ready)
}

/// Check a whole project, and put called functions before their callers.
pub fn check(project: &mut Project) -> Vec<Problem> {
    let mut problems = Vec::new();
    let data_types = match data_types(project) {
        Ok(types) => types,
        Err(problem) => return vec![problem],
    };
    let mut lookup = |name: &str| data_types.get(name).cloned().ok_or_else(|| format!("`{name}` is not a type"));
    for f in &mut project.functions {
        for (ty, pos) in f.params.iter_mut().map(|p| (&mut p.ty, p.pos)).chain([(&mut f.returns, f.pos)]) {
            if let Err(message) = resolve(ty, &mut lookup) {
                problems.push(Problem { file: f.file.clone(), line: pos.line, column: pos.col, message,
                    fix: "use a defined type, `Int`, `Decimal(2)`, `Bool` or `List(Int)`".into() });
            }
        }
        if data_types.contains_key(&f.name) {
            problems.push(Problem { file: f.file.clone(), line: f.pos.line, column: f.pos.col,
                message: format!("`{}` is already used by a type", f.name), fix: "rename the function".into() });
        }
    }
    if !problems.is_empty() { return problems; }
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
            data_types: &data_types,
            used_types: Vec::new(),
            vars: Vec::new(),
            calls: Vec::new(),
            collection_rules: false,
            uses_text: f.returns.contains_text() || f.params.iter().any(|param| param.ty.contains_text()),
            problems: &mut problems,
            place: Place::Code,
        };
        c.function(f);
        f.collection_rules = c.collection_rules;
        f.uses_text = c.uses_text;
        f.used_types = c.used_types;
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
    Invariant,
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
    data_types: &'a DataTypes,
    used_types: Vec<Arc<DataType>>,
    vars: Vec<Var>,
    calls: Vec<String>,
    collection_rules: bool,
    uses_text: bool,
    problems: &'a mut Vec<Problem>,
    place: Place,
}

/// Give a number more places, if it needs them.
fn widen(e: &mut Expr, ty: &Type) {
    if e.ty != *ty {
        let pos = e.pos;
        let inner = std::mem::replace(e, Expr::new(ExprKind::Bool(false), pos));
        *e = Expr { kind: ExprKind::Widen(Box::new(inner)), pos, ty: ty.clone() };
    }
}

/// Check one value on its own, such as an input on the command line.
pub fn check_value(value: &mut Expr, ty: &Type) -> Result<(), Problem> {
    let mut problems = Vec::new();
    let functions = HashMap::new();
    let mut visible = Vec::new();
    collect_types(ty, &mut visible);
    let data_types = visible.into_iter().map(|data| (data.name.clone(), data)).collect();
    let mut c = Checker {
        name: String::new(),
        file: "input".into(),
        returns: Type::Int,
        functions: &functions,
        data_types: &data_types,
        used_types: Vec::new(),
        vars: Vec::new(),
        calls: Vec::new(),
        collection_rules: false,
        uses_text: false,
        problems: &mut problems,
        place: Place::Requires,
    };
    c.expect(value, ty, &format!("This must be {ty}"));
    problems.into_iter().next().map_or(Ok(()), Err)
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
        collect_types(&f.returns, &mut self.used_types);
        for p in &f.params {
            collect_types(&p.ty, &mut self.used_types);
            self.declare(Var { name: p.name.clone(), ty: p.ty.clone(), mutable: false, param: true }, p.pos);
        }
        for (place, rules) in [(Place::Requires, &mut f.requires), (Place::Ensures, &mut f.ensures)] {
            self.place = place;
            for rule in rules {
                self.expect(&mut rule.expr, &Type::Bool, "A rule must be true or false");
            }
        }
        f.contract_types = self.used_types.clone();
        f.contract_types.sort_by(|a, b| a.name.cmp(&b.name));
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
        } else if self.data_types.contains_key(&var.name) {
            self.report(pos, format!("`{}` is already the name of a type", var.name), "choose another name");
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
                    Some(ty) => match resolve(ty, &mut |n| self.data_types.get(n).cloned().ok_or_else(|| format!("`{n}` is not a type"))) {
                        Ok(()) => self.expect(value, ty, &format!("`{name}` is declared as {ty}")).or(Some(ty.clone())),
                        Err(message) => {
                            self.report(*pos, message, "use a type defined in this project");
                            self.expr(value)
                        }
                    },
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
            Stmt::Loop { range, invariants, body, pos } => {
                let outer = self.vars.len();
                match range {
                    LoopRange::While(cond) => {
                        self.expect(cond, &Type::Bool, "A `while` condition must be true or false");
                    }
                    LoopRange::For { name, start, end } => {
                        self.expect(start, &Type::Int, "A range bound must be an Int");
                        self.expect(end, &Type::Int, "A range bound must be an Int");
                        self.declare(Var { name: name.clone(), ty: Type::Int, mutable: false, param: false }, *pos);
                    }
                }
                self.place = Place::Invariant;
                for rule in invariants {
                    self.expect(&mut rule.expr, &Type::Bool, "An invariant must be true or false");
                }
                self.place = Place::Code;
                self.block(body);
                self.vars.truncate(outer);
                false
            }
            Stmt::Match { value, arms, pos } => self.match_arms(value, arms, *pos),
            Stmt::Return { value, .. } => {
                let ty = self.returns.clone();
                self.expect(value, &ty, &format!("`{}` returns {ty}", self.name));
                true
            }
        }
    }

    fn match_arms(&mut self, value: &mut Expr, arms: &mut [Arm], pos: Pos) -> bool {
        let Some(ty) = self.expr(value) else { return false };
        let Type::Data(data) = ty else {
            self.report(pos, format!("`match` needs an enum value, but `{value}` is {ty}"), "use `if` to check other values");
            return false;
        };
        let DataKind::Enum(variants) = &data.kind else {
            self.report(pos, format!("`{}` is a struct", data.name), "match an enum value or read the struct's fields");
            return false;
        };
        let mut seen = HashSet::new();
        let mut returns = true;
        for arm in arms {
            let Some((tag, variant)) = variants.iter().enumerate().find(|(_, v)| v.name == arm.variant && data.name == arm.enum_name) else {
                self.report(arm.pos, format!("`{}.{}` is not a variant of `{}`", arm.enum_name, arm.variant, data.name), "use a variant declared by this enum");
                continue;
            };
            arm.tag = tag;
            if !seen.insert(tag) {
                self.report(arm.pos, format!("`{}.{}` is already matched", data.name, arm.variant), "remove the duplicate arm");
            }
            if arm.bindings.len() != variant.fields.len() {
                self.report(arm.pos, format!("`{}.{}` has {} fields", data.name, arm.variant, variant.fields.len()), "give each field a name in this arm");
            }
            let outer = self.vars.len();
            arm.types = variant.fields.iter().map(|f| f.ty.clone()).collect();
            for (binding, ty) in arm.bindings.iter().zip(&arm.types) {
                self.declare(Var { name: binding.clone(), ty: ty.clone(), mutable: false, param: false }, arm.pos);
            }
            returns &= self.block(&mut arm.body);
            self.vars.truncate(outer);
        }
        if let Some((_, missing)) = variants.iter().enumerate().find(|(tag, _)| !seen.contains(tag)) {
            self.report(pos, format!("`match` is missing `{}.{}`", data.name, missing.name), "add one arm for every variant");
            return false;
        }
        returns
    }

    fn unknown(&mut self, name: &str, pos: Pos, extra: &str) {
        let known: Vec<String> = self.vars.iter().map(|v| format!("`{}`", v.name)).collect();
        let known = if known.is_empty() { "no names are available here".into() } else { format!("names available here: {}", known.join(", ")) };
        let fix = if extra.is_empty() { known } else { format!("{extra}; {known}") };
        self.report(pos, format!("There is nothing named `{name}` here"), fix);
    }

    fn expect(&mut self, e: &mut Expr, wanted: &Type, why: &str) -> Checked {
        if let (Type::List(element), ExprKind::List(items)) = (wanted, &mut e.kind) {
            let mut ok = true;
            for item in items {
                ok &= self.expect(item, element, why).is_some();
            }
            e.ty = wanted.clone();
            self.uses_text |= wanted.contains_text();
            collect_types(wanted, &mut self.used_types);
            return ok.then(|| wanted.clone());
        }
        let found = self.expr(e)?;
        self.convert(e, &found, wanted, why)
    }

    /// Adding places to a number is exact, so it happens by itself. Every other
    /// difference in type is a mistake.
    fn convert(&mut self, e: &mut Expr, found: &Type, wanted: &Type, why: &str) -> Checked {
        if found == wanted {
            return Some(wanted.clone());
        }
        let fix = match (found.places(), wanted.places()) {
            (Some(from), Some(to)) if from < to => {
                widen(e, wanted);
                return Some(wanted.clone());
            }
            (Some(_), Some(to)) => format!("this would lose digits, so say how to round: `round({e}, {to}, half_up)`, or use `down` or `half_even`"),
            _ if *wanted == Type::Bool => "compare it with something, like `x > 0`".into(),
            _ => format!("use a value of type {wanted} here"),
        };
        self.report(e.pos, format!("{why}, but `{e}` is {found}"), fix);
        None
    }

    /// Check that something is a number, and return its places.
    fn number(&mut self, e: &mut Expr, why: &str) -> Option<u32> {
        let found = self.expr(e)?;
        if found.places().is_none() {
            self.report(e.pos, format!("{why}, but `{e}` is {found}"), "use a number here");
        }
        found.places()
    }

    fn expr(&mut self, e: &mut Expr) -> Checked {
        let ty = self.type_of(e)?;
        self.uses_text |= ty.contains_text();
        collect_types(&ty, &mut self.used_types);
        e.ty = ty.clone();
        Some(ty)
    }

    fn list_element(&mut self, e: &mut Expr, why: &str) -> Checked {
        match self.expr(e)? {
            Type::List(element) => Some(*element),
            found => {
                self.report(e.pos, format!("{why}, but `{e}` is {found}"), "use a list here");
                None
            }
        }
    }

    fn type_of(&mut self, e: &mut Expr) -> Checked {
        let (pos, shown) = (e.pos, e.to_string());
        match &mut e.kind {
            ExprKind::MakeRecord(name, args) => {
                let Some(data) = self.data_types.get(name).cloned() else {
                    self.report(pos, format!("There is no struct named `{name}`"), "use a declared struct type");
                    return None;
                };
                let DataKind::Struct(fields) = &data.kind else {
                    self.report(pos, format!("`{name}` is an enum"), "name a variant, like `Plan.Pro`");
                    return None;
                };
                let names: Vec<_> = fields.iter().map(|p| p.name.as_str()).collect();
                if !args.iter().map(|(name, _)| name.as_str()).eq(names.iter().copied()) {
                    self.report(pos, format!("`{name}` needs fields in this order: {}", names.join(", ")), "supply every named field in declaration order");
                    return None;
                }
                let mut ok = true;
                for ((_, arg), field) in args.iter_mut().zip(fields) {
                    ok &= self.expect(arg, &field.ty, &format!("`{name}.{}` must be {}", field.name, field.ty)).is_some();
                }
                ok.then_some(Type::Data(data))
            }
            ExprKind::MakeVariant(name, variant, args, tag) => {
                let data = self.data_types.get(name).cloned();
                let variant_def = data.as_ref().and_then(|d| match &d.kind {
                    DataKind::Enum(variants) => variants.iter().enumerate().find(|(_, v)| v.name == *variant),
                    _ => None,
                });
                let Some((index, variant_def)) = variant_def else {
                    self.report(pos, format!("There is no enum variant `{name}.{variant}`"), "use an enum variant exactly as declared");
                    return None;
                };
                *tag = index;
                if args.len() != variant_def.fields.len() {
                    self.report(pos, format!("`{name}.{variant}` takes {} fields", variant_def.fields.len()), "supply the fields in declaration order");
                    return None;
                }
                let mut ok = true;
                for (arg, field) in args.iter_mut().zip(&variant_def.fields) {
                    ok &= self.expect(arg, &field.ty, &format!("`{name}.{variant}` needs {} for `{}`", field.ty, field.name)).is_some();
                }
                ok.then(|| Type::Data(data.expect("variant has an enum type")))
            }
            ExprKind::Field(record, member, index) => {
                let ty = self.expr(record)?;
                if let Type::Data(data) = &ty
                    && let DataKind::Struct(fields) = &data.kind
                    && let Some((i, field)) = fields.iter().enumerate().find(|(_, field)| field.name == *member) {
                    *index = i;
                    return Some(field.ty.clone());
                }
                self.report(pos, format!("`{ty}` has no field `{member}`"), "choose a declared struct field or use `match` for enum variants");
                None
            }
            ExprKind::Int(n) => {
                if self.place == Place::Code && n.to_i64().is_none() {
                    let message = format!("`{n}` does not fit in Int");
                    self.report(pos, message, format!("Int goes from {} to {}", i64::MIN, i64::MAX));
                    return None;
                }
                Some(Type::Int)
            }
            ExprKind::Decimal(units, places) => {
                if self.place == Place::Code && (*places > MAX_PLACES || units.to_i64().is_none()) {
                    self.report(pos, format!("`{shown}` does not fit in a decimal"), format!("use at most {MAX_PLACES} digits after the point, and at most 18 digits in all"));
                    return None;
                }
                Some(Type::Decimal(*places))
            }
            ExprKind::Widen(_) => unreachable!("only the type checker adds these"),
            ExprKind::List(items) => {
                let Some((first, rest)) = items.split_first_mut() else {
                    self.report(pos, "The type of an empty list is unclear", "give the list a type, like `var items: List(Int) = []`");
                    return None;
                };
                let ty = self.expr(first)?;
                let mut ok = true;
                for item in rest {
                    ok &= self.expect(item, &ty, "All list items must have the same type").is_some();
                }
                ok.then(|| Type::List(Box::new(ty)))
            }
            ExprKind::Text(_) => Some(Type::Text),
            ExprKind::Len(list) => match self.expr(list)? {
                Type::List(_) | Type::Text => Some(Type::Int),
                ty => {
                    self.report(pos, format!("`len` needs a list or Text, but `{list}` is {ty}"), "supply a list or text value");
                    None
                }
            },
            ExprKind::Index(list, index) => {
                let element = match self.expr(list)? {
                    Type::List(element) => Some(*element),
                    Type::Text => Some(Type::Text),
                    ty => {
                        self.report(pos, format!("`{list}` is {ty}, which cannot be indexed"), "index a list or a text value");
                        None
                    }
                };
                self.expect(index, &Type::Int, "A list index must be an Int")?;
                element
            }
            ExprKind::Append(list, item) => {
                let element = self.list_element(list, "`push` needs a list variable")?;
                self.expect(item, &element, "The new item must fit the list")?;
                Some(Type::List(Box::new(element)))
            }
            ExprKind::Across { kind, name, list, body } => {
                if self.place == Place::Code {
                    self.report(pos, format!("`{}` is only for rules", kind.word()), "use a loop in the function body");
                    return None;
                }
                self.collection_rules |= self.place != Place::Invariant;
                let element = self.list_element(list, "This rule needs a list")?;
                self.declare(Var { name: name.clone(), ty: element, mutable: false, param: false }, pos);
                let ty = match kind {
                    Across::All | Across::Any => self.expect(body, &Type::Bool, "This rule needs a true or false condition"),
                    Across::Sum => self.number(body, "`sum` needs numbers").map(Type::number),
                };
                self.vars.pop();
                ty
            }
            ExprKind::Round(value, places, _) => {
                // A division straight inside `round` is exact until it is rounded.
                if let ExprKind::Arith(Arith::Div, a, b) = &mut value.kind {
                    let (a, b) = (self.number(a, "`/` needs numbers"), self.number(b, "`/` needs numbers"));
                    a.and(b)?;
                } else {
                    self.number(value, "`round` needs a number")?;
                }
                Some(Type::number(*places))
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
            ExprKind::Neg(a) => self.number(a, "`-` needs a number").map(Type::number),
            ExprKind::Not(a) => self.expect(a, &Type::Bool, "`not` needs true or false"),
            ExprKind::Arith(op, a, b) => {
                let why = format!("`{op}` needs numbers");
                let (p, q) = (self.number(a, &why), self.number(b, &why));
                let (p, q) = (p?, q?);
                match op {
                    Arith::Add | Arith::Sub => {
                        let ty = Type::number(p.max(q));
                        widen(a, &ty);
                        widen(b, &ty);
                        Some(ty)
                    }
                    Arith::Mul if self.place == Place::Code && p + q > MAX_PLACES => {
                        self.report(pos, format!("`{shown}` would have {} places, and the most is {MAX_PLACES}", p + q), "round one of the two numbers first");
                        None
                    }
                    Arith::Mul => Some(Type::number(p + q)),
                    Arith::Div | Arith::Rem if (p, q) == (0, 0) => Some(Type::Int),
                    Arith::Div => {
                        self.report(pos, format!("Dividing decimals is rarely exact, so `{shown}` must be rounded"), format!("write `round({shown}, 2, half_up)`, with `/` straight inside `round`"));
                        None
                    }
                    Arith::Rem => {
                        self.report(pos, "`%` needs whole numbers", "use Int values here");
                        None
                    }
                }
            }
            ExprKind::Compare(first, rest) => {
                let ty = self.expr(first);
                // Numbers are compared with as many places as the longest one.
                if let Some(mut most) = ty.as_ref().and_then(Type::places) {
                    let mut all = Some(());
                    for (op, right) in rest.iter_mut() {
                        match self.number(right, &format!("Both sides of `{op}` must have the same type, and the other side is a number")) {
                            Some(places) => most = most.max(places),
                            None => all = None,
                        }
                    }
                    widen(first, &Type::number(most));
                    rest.iter_mut().for_each(|(_, right)| widen(right, &Type::number(most)));
                    return all.map(|()| Type::Bool);
                }
                let mut ok = ty.is_some();
                for (op, right) in rest {
                    let equality = matches!(op, Cmp::Eq | Cmp::Ne);
                    ok &= match &ty {
                        Some(ty) if !equality => {
                            self.report(pos, format!("`{op}` needs numbers, but `{first}` is {ty}"), "use `==` or `!=` to compare these values");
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
