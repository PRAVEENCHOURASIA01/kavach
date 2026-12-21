use kavach_perm::Permission;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    Str,
    Unit,
    Never,
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Named(String),
    Fn(Box<FnTy>),
    Var(u32),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnTy {
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub needs: Vec<Permission>,
}

impl Ty {
    pub fn list(t: Ty) -> Ty {
        Ty::List(Box::new(t))
    }
    pub fn map(k: Ty, v: Ty) -> Ty {
        Ty::Map(Box::new(k), Box::new(v))
    }
    pub fn option(t: Ty) -> Ty {
        Ty::Option(Box::new(t))
    }
    pub fn result(t: Ty, e: Ty) -> Ty {
        Ty::Result(Box::new(t), Box::new(e))
    }
    pub fn error() -> Ty {
        Ty::Named("Error".to_string())
    }
    pub fn dec() -> Ty {
        Ty::Named("Dec".to_string())
    }
    pub fn date() -> Ty {
        Ty::Named("Date".to_string())
    }
    pub fn json() -> Ty {
        Ty::Named("Json".to_string())
    }

    pub fn has_vars(&self) -> bool {
        match self {
            Ty::Var(_) => true,
            Ty::List(t) | Ty::Option(t) => t.has_vars(),
            Ty::Map(a, b) | Ty::Result(a, b) => a.has_vars() || b.has_vars(),
            Ty::Fn(f) => f.params.iter().any(Ty::has_vars) || f.ret.has_vars(),
            _ => false,
        }
    }

    pub fn has_unknown(&self) -> bool {
        match self {
            Ty::Unknown => true,
            Ty::List(t) | Ty::Option(t) => t.has_unknown(),
            Ty::Map(a, b) | Ty::Result(a, b) => a.has_unknown() || b.has_unknown(),
            Ty::Fn(f) => f.params.iter().any(Ty::has_unknown) || f.ret.has_unknown(),
            _ => false,
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int => write!(f, "Int"),
            Ty::Bool => write!(f, "Bool"),
            Ty::Str => write!(f, "Str"),
            Ty::Unit => write!(f, "Unit"),
            Ty::Never => write!(f, "Never"),
            Ty::List(t) => write!(f, "List<{t}>"),
            Ty::Map(k, v) => write!(f, "Map<{k}, {v}>"),
            Ty::Option(t) => write!(f, "Option<{t}>"),
            Ty::Result(t, e) => write!(f, "Result<{t}, {e}>"),
            Ty::Named(n) => write!(f, "{n}"),
            Ty::Fn(func) => {
                let params: Vec<String> = func.params.iter().map(|p| p.to_string()).collect();
                write!(f, "fn({}) -> {}", params.join(", "), func.ret)?;
                if !func.needs.is_empty() {
                    let needs: Vec<String> = func.needs.iter().map(ToString::to_string).collect();
                    write!(f, " needs {}", needs.join(", "))?;
                }
                Ok(())
            }
            Ty::Var(_) => write!(f, "_"),
            Ty::Unknown => write!(f, "?"),
        }
    }
}

#[derive(Default)]
pub struct Subst {
    bindings: Vec<Option<Ty>>,
}

impl Subst {
    pub fn fresh(&mut self) -> Ty {
        self.bindings.push(None);
        Ty::Var((self.bindings.len() - 1) as u32)
    }

    pub fn clear(&mut self) {
        self.bindings.clear();
    }

    pub fn shallow(&self, t: &Ty) -> Ty {
        let mut t = t.clone();
        while let Ty::Var(v) = t {
            match &self.bindings[v as usize] {
                Some(b) => t = b.clone(),
                None => return t,
            }
        }
        t
    }

    pub fn resolve(&self, t: &Ty) -> Ty {
        match self.shallow(t) {
            Ty::List(a) => Ty::list(self.resolve(&a)),
            Ty::Option(a) => Ty::option(self.resolve(&a)),
            Ty::Map(a, b) => Ty::map(self.resolve(&a), self.resolve(&b)),
            Ty::Result(a, b) => Ty::result(self.resolve(&a), self.resolve(&b)),
            Ty::Fn(f) => Ty::Fn(Box::new(FnTy {
                params: f.params.iter().map(|p| self.resolve(p)).collect(),
                ret: self.resolve(&f.ret),
                needs: f.needs.clone(),
            })),
            other => other,
        }
    }

    fn occurs(&self, v: u32, t: &Ty) -> bool {
        match self.shallow(t) {
            Ty::Var(w) => v == w,
            Ty::List(a) | Ty::Option(a) => self.occurs(v, &a),
            Ty::Map(a, b) | Ty::Result(a, b) => self.occurs(v, &a) || self.occurs(v, &b),
            Ty::Fn(f) => f.params.iter().any(|p| self.occurs(v, p)) || self.occurs(v, &f.ret),
            _ => false,
        }
    }

    pub fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let a = self.shallow(a);
        let b = self.shallow(b);
        match (&a, &b) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => true,
            (Ty::Var(x), Ty::Var(y)) if x == y => true,
            (Ty::Var(x), t) | (t, Ty::Var(x)) => {
                if self.occurs(*x, t) {
                    return false;
                }
                self.bindings[*x as usize] = Some(t.clone());
                true
            }
            (Ty::List(x), Ty::List(y)) | (Ty::Option(x), Ty::Option(y)) => self.unify(x, y),
            (Ty::Map(a1, b1), Ty::Map(a2, b2)) | (Ty::Result(a1, b1), Ty::Result(a2, b2)) => {
                self.unify(a1, a2) && self.unify(b1, b2)
            }
            (Ty::Fn(f), Ty::Fn(g)) => {
                f.params.len() == g.params.len()
                    && f.params
                        .iter()
                        .zip(&g.params)
                        .all(|(x, y)| self.unify(x, y))
                    && self.unify(&f.ret, &g.ret)
                    && kavach_perm::equivalent(&f.needs, &g.needs)
            }
            (x, y) => x == y,
        }
    }
}
