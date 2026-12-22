use crate::{Report, check_library, check_program_with, parse_manifest};
use kavach_perm::Manifest;
use kavach_syntax::ast::*;
use kavach_syntax::{Code, Diagnostic, Span, parse};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;

pub const LOCK_FILE: &str = "kavach.lock";
pub const LIB_FILE: &str = "lib.kv";

pub struct Package {
    pub name: String,
    pub path: String,
    pub hash: String,
    pub manifest_text: String,
    pub source: String,
}

pub struct LockEntry {
    pub name: String,
    pub path: String,
    pub sha256: String,
}

pub struct Project {
    pub program: Program,
    pub checked: crate::CheckResult,
}

fn problem(file: &str, text: &str, span: Span, message: String, help: &str) -> Report {
    Report {
        diagnostic: Diagnostic::new(Code::E0401, span, message).with_suggestion(help),
        file: file.to_string(),
        text: text.to_string(),
    }
}

pub fn package_hash(manifest_text: &str, source: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"kavach.toml\0");
    h.update(manifest_text.as_bytes());
    h.update(b"\0lib.kv\0");
    h.update(source.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn read_package(dir: &Path, name: &str, path: &str) -> Result<Package, String> {
    let root = dir.join(path);
    let manifest_text = std::fs::read_to_string(root.join("kavach.toml"))
        .map_err(|e| format!("dependency `{name}`: cannot read {path}/kavach.toml: {e}"))?;
    let source = std::fs::read_to_string(root.join(LIB_FILE))
        .map_err(|e| format!("dependency `{name}`: cannot read {path}/{LIB_FILE}: {e}"))?;
    Ok(Package {
        name: name.to_string(),
        path: path.to_string(),
        hash: package_hash(&manifest_text, &source),
        manifest_text,
        source,
    })
}

pub fn render_lock(packages: &[Package]) -> String {
    let mut out = String::from("# kavach.lock: written by `kavach lock`. Do not edit by hand.\n");
    for p in packages {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{}\"\npath = \"{}\"\nsha256 = \"{}\"\n",
            p.name, p.path, p.hash
        ));
    }
    out
}

pub fn parse_lock(text: &str) -> Result<Vec<LockEntry>, String> {
    let mut entries = Vec::new();
    let mut cur: Option<LockEntry> = None;
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            if let Some(e) = cur.take() {
                entries.push(e);
            }
            cur = Some(LockEntry {
                name: String::new(),
                path: String::new(),
                sha256: String::new(),
            });
            continue;
        }
        let (k, v) = line.split_once('=').ok_or(format!(
            "kavach.lock line {}: expected key = \"value\"",
            i + 1
        ))?;
        let v = v
            .trim()
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .ok_or(format!("kavach.lock line {}: values must be quoted", i + 1))?;
        let e = cur.as_mut().ok_or(format!(
            "kavach.lock line {}: entry outside [[package]]",
            i + 1
        ))?;
        match k.trim() {
            "name" => e.name = v.to_string(),
            "path" => e.path = v.to_string(),
            "sha256" => e.sha256 = v.to_string(),
            other => return Err(format!("kavach.lock line {}: unknown key `{other}`", i + 1)),
        }
    }
    if let Some(e) = cur {
        entries.push(e);
    }
    Ok(entries)
}

fn walk_block(b: &mut Block, f: &mut dyn FnMut(&mut Expr)) {
    for st in &mut b.stmts {
        match &mut st.kind {
            StmtKind::Let { value, .. }
            | StmtKind::Var { value, .. }
            | StmtKind::Assign { value, .. }
            | StmtKind::Return { value } => walk(value, f),
            StmtKind::Expr { expr, .. } => walk(expr, f),
            StmtKind::While { cond, body } => {
                walk(cond, f);
                walk_block(body, f);
            }
            StmtKind::For { iter, body, .. } => {
                walk(iter, f);
                walk_block(body, f);
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }
    if let Some(t) = &mut b.tail {
        walk(t, f);
    }
}

fn walk(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match &mut e.kind {
        ExprKind::Paren(x) | ExprKind::Try(x) | ExprKind::Unary { expr: x, .. } => walk(x, f),
        ExprKind::Field { expr, .. } => walk(expr, f),
        ExprKind::List(xs) => xs.iter_mut().for_each(|x| walk(x, f)),
        ExprKind::Binary { lhs, rhs, .. } => {
            walk(lhs, f);
            walk(rhs, f);
        }
        ExprKind::Call { callee, args } => {
            walk(callee, f);
            for a in args {
                walk(&mut a.value, f);
            }
        }
        ExprKind::If { cond, then, els } => {
            walk(cond, f);
            walk_block(then, f);
            match els {
                Some(Else::Block(b)) => walk_block(b, f),
                Some(Else::If(x)) => walk(x, f),
                None => {}
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            walk(scrutinee, f);
            for a in arms {
                walk(&mut a.body, f);
            }
        }
        ExprKind::Block(b) => walk_block(b, f),
        _ => {}
    }
    f(e);
}

pub fn walk_items(program: &mut Program, f: &mut dyn FnMut(&mut Expr)) {
    for item in &mut program.items {
        match item {
            Item::Fn(d) => walk_block(&mut d.body, f),
            Item::Example(d) => walk_block(&mut d.body, f),
            _ => {}
        }
    }
}

struct Region {
    start: u32,
    end: u32,
    file: String,
    text: String,
}

fn attribute(d: Diagnostic, regions: &[Region], main_file: &str, main: &str) -> Report {
    for r in regions {
        if d.span.start >= r.start && d.span.start <= r.end {
            let mut d = d;
            d.span = Span::new(
                (d.span.start - r.start) as usize,
                (d.span.end.min(r.end) - r.start) as usize,
            );
            return Report {
                diagnostic: d,
                file: r.file.clone(),
                text: r.text.clone(),
            };
        }
    }
    Report {
        diagnostic: d,
        file: main_file.to_string(),
        text: main.to_string(),
    }
}

pub fn check_project(
    dir: &Path,
    main_file: &str,
    source: &str,
    manifest_name: &str,
    manifest_text: &str,
) -> Result<Project, Vec<Report>> {
    let manifest: Manifest = match parse_manifest(manifest_text) {
        Ok(m) => m,
        Err(errs) => {
            return Err(errs
                .into_iter()
                .map(|d| Report {
                    diagnostic: d,
                    file: manifest_name.into(),
                    text: manifest_text.into(),
                })
                .collect());
        }
    };
    let parsed = parse(source);
    if !parsed.diagnostics.is_empty() {
        return Err(parsed
            .diagnostics
            .into_iter()
            .map(|d| Report {
                diagnostic: d,
                file: main_file.into(),
                text: source.into(),
            })
            .collect());
    }
    let mut program = parsed.program;
    let mut reports = Vec::new();
    let mut regions = Vec::new();
    let mut offset = source.len() + 1;
    let mut deps: Vec<(String, HashSet<String>)> = Vec::new();
    if !manifest.dependencies.is_empty() {
        let lock_text = std::fs::read_to_string(dir.join(LOCK_FILE)).unwrap_or_default();
        let lock = match parse_lock(&lock_text) {
            Ok(l) => l,
            Err(e) => {
                return Err(vec![problem(
                    LOCK_FILE,
                    &lock_text,
                    Span::new(0, 0),
                    e,
                    "run `kavach lock` to regenerate it",
                )]);
            }
        };
        for dep in &manifest.dependencies {
            let span = Span::new(dep.span.start, dep.span.end);
            let Some(entry) = lock
                .iter()
                .find(|e| e.name == dep.name && e.path == dep.path)
            else {
                reports.push(problem(manifest_name, manifest_text, span,
                    format!("dependency `{}` is not in kavach.lock; dependencies resolve only through the lockfile", dep.name),
                    "review the package, then run `kavach lock`"));
                continue;
            };
            let pkg = match read_package(dir, &dep.name, &dep.path) {
                Ok(p) => p,
                Err(e) => {
                    reports.push(problem(
                        manifest_name,
                        manifest_text,
                        span,
                        e,
                        "check the dependency path",
                    ));
                    continue;
                }
            };
            if pkg.hash != entry.sha256 {
                reports.push(problem(manifest_name, manifest_text, span,
                    format!("dependency `{}` changed since it was locked: sha256 {} does not match kavach.lock", dep.name, pkg.hash),
                    "review the change, then run `kavach lock` to accept it"));
                continue;
            }
            let pfile = format!("{}/{LIB_FILE}", dep.path);
            let pman_file = format!("{}/kavach.toml", dep.path);
            let pman = match parse_manifest(&pkg.manifest_text) {
                Ok(m) => m,
                Err(errs) => {
                    reports.extend(errs.into_iter().map(|d| Report {
                        diagnostic: d,
                        file: pman_file.clone(),
                        text: pkg.manifest_text.clone(),
                    }));
                    continue;
                }
            };
            if pman.name != dep.name || !pman.dependencies.is_empty() {
                reports.push(problem(
                    &pman_file,
                    &pkg.manifest_text,
                    Span::new(0, 0),
                    format!(
                        "package at {} must be named `{}` and may not have dependencies of its own",
                        dep.path, dep.name
                    ),
                    "fix the package's [package] name, or rename the dependency",
                ));
                continue;
            }
            let padded = format!("{}{}", " ".repeat(offset), pkg.source);
            let pparsed = parse(&padded);
            let region = Region {
                start: offset as u32,
                end: (offset + pkg.source.len()) as u32,
                file: pfile.clone(),
                text: pkg.source.clone(),
            };
            if !pparsed.diagnostics.is_empty() {
                reports.extend(
                    pparsed
                        .diagnostics
                        .into_iter()
                        .map(|d| attribute(d, std::slice::from_ref(&region), &pfile, &pkg.source)),
                );
                continue;
            }
            let lib_check = check_library(&pparsed.program, &pman);
            if !lib_check.diagnostics.is_empty() {
                reports.extend(
                    lib_check
                        .diagnostics
                        .into_iter()
                        .map(|d| attribute(d, std::slice::from_ref(&region), &pfile, &pkg.source)),
                );
                continue;
            }
            let mut lib = pparsed.program;
            lib.items.retain(|i| !matches!(i, Item::Example(_)));
            let mut names = HashSet::new();
            let mut ok = true;
            for item in &lib.items {
                match item {
                    Item::Fn(f) => {
                        names.insert(f.name.text.clone());
                    }
                    other => {
                        ok = false;
                        let mut d = Diagnostic::new(
                            Code::E0401,
                            other.span(),
                            "a package may only define functions in this version",
                        );
                        d = d.with_suggestion(
                            "move structs, enums, aliases and constants into the main program",
                        );
                        reports.push(attribute(
                            d,
                            std::slice::from_ref(&region),
                            &pfile,
                            &pkg.source,
                        ));
                    }
                }
            }
            if !ok {
                continue;
            }
            let prefix = dep.name.clone();
            for item in &mut lib.items {
                if let Item::Fn(f) = item {
                    f.name.text = format!("{prefix}__{}", f.name.text);
                }
            }
            walk_items(&mut lib, &mut |e| {
                if let ExprKind::Name(n) = &mut e.kind
                    && names.contains(n.as_str())
                {
                    *n = format!("{prefix}__{n}");
                }
            });
            program.items.extend(lib.items);
            regions.push(region);
            offset += pkg.source.len() + 1;
            deps.push((dep.name.clone(), names));
        }
    }
    if !reports.is_empty() {
        return Err(reports);
    }
    let mut unknown = Vec::new();
    walk_items(&mut program, &mut |e| {
        if let ExprKind::Field { expr, name } = &e.kind
            && let ExprKind::Name(m) = &expr.kind
            && let Some((pkg, names)) = deps.iter().find(|(p, _)| p == m)
        {
            if names.contains(&name.text) {
                let span = e.span;
                *e = Expr {
                    kind: ExprKind::Name(format!("{pkg}__{}", name.text)),
                    span,
                };
            } else {
                unknown.push(
                    Diagnostic::new(
                        Code::E0201,
                        name.span,
                        format!("package `{pkg}` has no function `{}`", name.text),
                    )
                    .with_suggestion(format!("its functions are: {}", {
                        let mut v: Vec<&String> = names.iter().collect();
                        v.sort();
                        v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                    })),
                );
            }
        }
    });
    if !unknown.is_empty() {
        return Err(unknown
            .into_iter()
            .map(|d| Report {
                diagnostic: d,
                file: main_file.into(),
                text: source.into(),
            })
            .collect());
    }
    let checked = check_program_with(&program, Some(&manifest));
    if !checked.diagnostics.is_empty() {
        return Err(checked
            .diagnostics
            .clone()
            .into_iter()
            .map(|d| attribute(d, &regions, main_file, source))
            .collect());
    }
    Ok(Project { program, checked })
}
