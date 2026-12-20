use crate::types::{Subst, Ty};

pub const MODULES: &[&str] = &[
    "fs", "net", "env", "clock", "random", "stdout", "stdin", "str", "list", "map", "int",
];

pub const BUILTIN_TYPES: &[&str] = &[
    "Int",
    "Bool",
    "Str",
    "Unit",
    "List",
    "Map",
    "Option",
    "Result",
    "Error",
    "HttpResponse",
    "Never",
];

pub const ERROR_VARIANTS: &[&str] = &["NotFound", "Denied", "IoError", "NetError", "BadInput"];

pub const BUILTIN_VARIANTS: &[&str] = &[
    "Some", "None", "Ok", "Err", "NotFound", "Denied", "IoError", "NetError", "BadInput",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Constraint {
    Sortable,
    MapKey,
}

pub struct BuiltinSig {
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub permission: Option<&'static str>,
    pub checked_arg: Option<usize>,
    pub constraints: Vec<(Constraint, Ty)>,
}

pub fn module_functions(module: &str) -> &'static [&'static str] {
    match module {
        "str" => &[
            "len",
            "concat",
            "contains",
            "starts_with",
            "ends_with",
            "split",
            "lines",
            "words",
            "trim",
            "upper",
            "lower",
            "join",
            "slice",
        ],
        "int" => &["to_str", "parse"],
        "list" => &["len", "get", "push", "concat", "range", "sort", "reverse"],
        "map" => &["empty", "get", "set", "has", "remove", "keys"],
        "fs" => &[
            "read_text",
            "exists",
            "is_dir",
            "list_dir",
            "write_text",
            "append_text",
            "create_dir",
            "remove_file",
        ],
        "net" => &["http_get", "http_post"],
        "env" => &["get"],
        "clock" => &["now_ms", "monotonic_ms"],
        "random" => &["int"],
        "stdout" => &["print", "println"],
        "stdin" => &["read_line", "read_all"],
        _ => &[],
    }
}

fn sig(params: Vec<Ty>, ret: Ty) -> BuiltinSig {
    BuiltinSig {
        params,
        ret,
        permission: None,
        checked_arg: None,
        constraints: Vec::new(),
    }
}

fn effect(
    params: Vec<Ty>,
    ret: Ty,
    permission: &'static str,
    checked_arg: Option<usize>,
) -> BuiltinSig {
    BuiltinSig {
        params,
        ret,
        permission: Some(permission),
        checked_arg,
        constraints: Vec::new(),
    }
}

pub fn lookup(module: &str, name: &str, subst: &mut Subst) -> Option<BuiltinSig> {
    use Ty::*;
    let io = |t: Ty| Ty::result(t, Ty::error());
    let s = match (module, name) {
        ("str", "len") => sig(vec![Str], Int),
        ("str", "concat") => sig(vec![Str, Str], Str),
        ("str", "contains" | "starts_with" | "ends_with") => sig(vec![Str, Str], Bool),
        ("str", "split") => sig(vec![Str, Str], Ty::list(Str)),
        ("str", "lines" | "words") => sig(vec![Str], Ty::list(Str)),
        ("str", "trim" | "upper" | "lower") => sig(vec![Str], Str),
        ("str", "join") => sig(vec![Ty::list(Str), Str], Str),
        ("str", "slice") => sig(vec![Str, Int, Int], Ty::option(Str)),
        ("int", "to_str") => sig(vec![Int], Str),
        ("int", "parse") => sig(vec![Str], io(Int)),
        ("list", _) => {
            let t = subst.fresh();
            match name {
                "len" => sig(vec![Ty::list(t)], Int),
                "get" => sig(vec![Ty::list(t.clone()), Int], Ty::option(t)),
                "push" => sig(vec![Ty::list(t.clone()), t.clone()], Ty::list(t)),
                "concat" => sig(vec![Ty::list(t.clone()), Ty::list(t.clone())], Ty::list(t)),
                "range" => sig(vec![Int, Int], Ty::list(Int)),
                "sort" => {
                    let mut s = sig(vec![Ty::list(t.clone())], Ty::list(t.clone()));
                    s.constraints.push((Constraint::Sortable, t));
                    s
                }
                "reverse" => sig(vec![Ty::list(t.clone())], Ty::list(t)),
                _ => return None,
            }
        }
        ("map", _) => {
            let k = subst.fresh();
            let v = subst.fresh();
            let m = Ty::map(k.clone(), v.clone());
            let mut s = match name {
                "empty" => sig(vec![], m),
                "get" => sig(vec![m, k.clone()], Ty::option(v)),
                "set" => sig(vec![m.clone(), k.clone(), v], m),
                "has" => sig(vec![m, k.clone()], Bool),
                "remove" => sig(vec![m.clone(), k.clone()], m),
                "keys" => sig(vec![m], Ty::list(k.clone())),
                _ => return None,
            };
            s.constraints.push((Constraint::MapKey, k));
            s
        }
        ("fs", "read_text") => effect(vec![Str], io(Str), "fs.read", Some(0)),
        ("fs", "exists" | "is_dir") => effect(vec![Str], io(Bool), "fs.read", Some(0)),
        ("fs", "list_dir") => effect(vec![Str], io(Ty::list(Str)), "fs.read", Some(0)),
        ("fs", "write_text" | "append_text") => {
            effect(vec![Str, Str], io(Unit), "fs.write", Some(0))
        }
        ("fs", "create_dir" | "remove_file") => effect(vec![Str], io(Unit), "fs.write", Some(0)),
        ("net", "http_get") => effect(
            vec![Str],
            io(Ty::Named("HttpResponse".into())),
            "net.connect",
            Some(0),
        ),
        ("net", "http_post") => effect(
            vec![Str, Str],
            io(Ty::Named("HttpResponse".into())),
            "net.connect",
            Some(0),
        ),
        ("env", "get") => effect(vec![Str], Ty::option(Str), "env.read", Some(0)),
        ("clock", "now_ms" | "monotonic_ms") => effect(vec![], Int, "clock", None),
        ("random", "int") => effect(vec![Int, Int], Int, "random", None),
        ("stdout", "print" | "println") => effect(vec![Str], Unit, "stdout", None),
        ("stdin", "read_line") => effect(vec![], Ty::option(Str), "stdin", None),
        ("stdin", "read_all") => effect(vec![], Str, "stdin", None),
        _ => return None,
    };
    Some(s)
}

pub fn method_module(t: &Ty) -> Option<&'static str> {
    match t {
        Ty::Str => Some("str"),
        Ty::Int => Some("int"),
        Ty::List(_) => Some("list"),
        Ty::Map(_, _) => Some("map"),
        _ => None,
    }
}
