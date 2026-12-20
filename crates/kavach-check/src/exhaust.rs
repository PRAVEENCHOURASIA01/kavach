use crate::types::Ty;
use kavach_syntax::ast::{Pattern, PatternKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pat {
    Wild,
    Ctor(String, Vec<Pat>),
}

pub fn lower(p: &Pattern) -> Pat {
    match &p.kind {
        PatternKind::Wildcard | PatternKind::Bind(_) => Pat::Wild,
        PatternKind::Int(n) => Pat::Ctor(format!("#int:{n}"), vec![]),
        PatternKind::Str(s) => Pat::Ctor(format!("#str:{s}"), vec![]),
        PatternKind::Bool(b) => Pat::Ctor(b.to_string(), vec![]),
        PatternKind::Unit => Pat::Ctor("()".to_string(), vec![]),
        PatternKind::Variant { name, args } => {
            Pat::Ctor(name.text.clone(), args.iter().map(lower).collect())
        }
    }
}

pub trait CtorInfo {
    fn ctors(&self, ty: &Ty) -> Option<Vec<(String, Vec<Ty>)>>;
}

fn arity_tys(info: &dyn CtorInfo, ty: &Ty, ctor: &str, arity: usize) -> Vec<Ty> {
    info.ctors(ty)
        .and_then(|cs| cs.into_iter().find(|(c, _)| c == ctor).map(|(_, t)| t))
        .unwrap_or_else(|| vec![Ty::Unknown; arity])
}

fn specialize(rows: &[Vec<Pat>], ctor: &str, arity: usize) -> Vec<Vec<Pat>> {
    let mut out = Vec::new();
    for row in rows {
        match &row[0] {
            Pat::Ctor(c, args) if c == ctor => {
                let mut r = args.clone();
                r.resize(arity, Pat::Wild);
                r.extend_from_slice(&row[1..]);
                out.push(r);
            }
            Pat::Ctor(_, _) => {}
            Pat::Wild => {
                let mut r = vec![Pat::Wild; arity];
                r.extend_from_slice(&row[1..]);
                out.push(r);
            }
        }
    }
    out
}

fn default_rows(rows: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
    rows.iter()
        .filter(|r| r[0] == Pat::Wild)
        .map(|r| r[1..].to_vec())
        .collect()
}

pub fn useful(info: &dyn CtorInfo, rows: &[Vec<Pat>], q: &[Pat], tys: &[Ty]) -> bool {
    if q.is_empty() {
        return rows.is_empty();
    }
    let ty = &tys[0];
    match &q[0] {
        Pat::Ctor(c, args) => {
            let arg_tys = arity_tys(info, ty, c, args.len());
            let mut nq = args.clone();
            nq.resize(arg_tys.len(), Pat::Wild);
            nq.extend_from_slice(&q[1..]);
            let mut ntys = arg_tys.clone();
            ntys.extend_from_slice(&tys[1..]);
            useful(info, &specialize(rows, c, arg_tys.len()), &nq, &ntys)
        }
        Pat::Wild => {
            let complete = info.ctors(ty).filter(|cs| {
                cs.iter().all(|(c, _)| {
                    rows.iter()
                        .any(|r| matches!(&r[0], Pat::Ctor(rc, _) if rc == c))
                })
            });
            match complete {
                Some(cs) => cs.iter().any(|(c, arg_tys)| {
                    let mut nq = vec![Pat::Wild; arg_tys.len()];
                    nq.extend_from_slice(&q[1..]);
                    let mut ntys = arg_tys.clone();
                    ntys.extend_from_slice(&tys[1..]);
                    useful(info, &specialize(rows, c, arg_tys.len()), &nq, &ntys)
                }),
                None => useful(info, &default_rows(rows), &q[1..], &tys[1..]),
            }
        }
    }
}

pub fn missing(info: &dyn CtorInfo, arms: &[Pat], ty: &Ty) -> Option<String> {
    let names = missing_list(info, arms, ty)?;
    let quoted: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    Some(quoted.join(", "))
}

fn missing_list(info: &dyn CtorInfo, arms: &[Pat], ty: &Ty) -> Option<Vec<String>> {
    let rows: Vec<Vec<Pat>> = arms.iter().map(|p| vec![p.clone()]).collect();
    if !useful(info, &rows, &[Pat::Wild], std::slice::from_ref(ty)) {
        return None;
    }
    let mut names = Vec::new();
    if let Some(cs) = info.ctors(ty) {
        for (c, args) in cs {
            let probe = Pat::Ctor(c.clone(), vec![Pat::Wild; args.len()]);
            if !useful(info, &rows, &[probe], std::slice::from_ref(ty)) {
                continue;
            }
            if args.is_empty() {
                names.push(c);
                continue;
            }
            let sub: Vec<Pat> = arms
                .iter()
                .filter_map(|p| match p {
                    Pat::Ctor(pc, a) if pc == &c && a.len() == 1 => Some(a[0].clone()),
                    Pat::Wild => Some(Pat::Wild),
                    _ => None,
                })
                .collect();
            let nested = if args.len() == 1 && !sub.is_empty() {
                missing_list(info, &sub, &args[0])
            } else {
                None
            };
            match nested {
                Some(inner) => names.extend(inner.into_iter().map(|i| format!("{c}({i})"))),
                None => names.push(format!("{c}({})", vec!["_"; args.len()].join(", "))),
            }
        }
    }
    if names.is_empty() {
        names.push("_".to_string());
    }
    Some(names)
}
