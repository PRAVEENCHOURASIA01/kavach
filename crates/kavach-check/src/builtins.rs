use crate::types::{Subst, Ty};
use kavach_perm::Kind;

pub const MODULES: &[&str] = &[
    "fs", "net", "env", "clock", "random", "stdout", "stdin", "str", "list", "map", "int", "dec",
    "csv", "json", "date",
];

pub const BUILTIN_TYPES: &[&str] = &[
    "Int",
    "Bool",
    "Str",
    "Dec",
    "Json",
    "Date",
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
    pub permission: Option<Kind>,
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
        "dec" => &[
            "parse", "to_str", "from_int", "to_int", "round", "div", "abs",
        ],
        "csv" => &["parse", "parse_sep", "records", "records_sep", "to_str"],
        "date" => &[
            "parse",
            "to_str",
            "new",
            "year",
            "month",
            "day",
            "weekday",
            "add_days",
            "add_months",
            "days_between",
            "from_ms",
            "to_ms",
            "parse_datetime",
            "format_datetime",
        ],
        "json" => &[
            "parse", "to_str", "pretty", "get", "at", "has", "kind", "as_str", "as_int", "as_dec",
            "as_bool", "as_list", "as_map", "null", "bool", "int", "dec", "string", "array",
            "object",
        ],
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
        "net" => &["http_get", "http_post", "request"],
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

pub const HTTP_RESPONSE_FIELDS: [&str; 3] = ["status", "body", "headers"];

pub fn http_response_fields() -> Vec<(String, Ty)> {
    let types = [Ty::Int, Ty::Str, Ty::map(Ty::Str, Ty::Str)];
    HTTP_RESPONSE_FIELDS
        .iter()
        .zip(types)
        .map(|(f, t)| (f.to_string(), t))
        .collect()
}

fn effect(params: Vec<Ty>, ret: Ty, permission: Kind, checked_arg: Option<usize>) -> BuiltinSig {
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
        ("dec", "parse") => sig(vec![Str], io(Ty::dec())),
        ("dec", "to_str") => sig(vec![Ty::dec()], Str),
        ("dec", "from_int") => sig(vec![Int], Ty::dec()),
        ("dec", "to_int") => sig(vec![Ty::dec()], Int),
        ("dec", "round") => sig(vec![Ty::dec(), Int], Ty::dec()),
        ("dec", "div") => sig(vec![Ty::dec(), Ty::dec(), Int], Ty::dec()),
        ("dec", "abs") => sig(vec![Ty::dec()], Ty::dec()),
        ("csv", "parse") => sig(vec![Str], io(Ty::list(Ty::list(Str)))),
        ("csv", "parse_sep") => sig(vec![Str, Str], io(Ty::list(Ty::list(Str)))),
        ("csv", "records") => sig(vec![Str], io(Ty::list(Ty::map(Str, Str)))),
        ("csv", "records_sep") => sig(vec![Str, Str], io(Ty::list(Ty::map(Str, Str)))),
        ("csv", "to_str") => sig(vec![Ty::list(Ty::list(Str))], Str),
        ("date", "parse") => sig(vec![Str], io(Ty::date())),
        ("date", "to_str") => sig(vec![Ty::date()], Str),
        ("date", "new") => sig(vec![Int, Int, Int], io(Ty::date())),
        ("date", "year" | "month" | "day" | "weekday" | "to_ms") => sig(vec![Ty::date()], Int),
        ("date", "add_days" | "add_months") => sig(vec![Ty::date(), Int], Ty::date()),
        ("date", "days_between") => sig(vec![Ty::date(), Ty::date()], Int),
        ("date", "from_ms") => sig(vec![Int], Ty::date()),
        ("date", "parse_datetime") => sig(vec![Str], io(Int)),
        ("date", "format_datetime") => sig(vec![Int], Str),
        ("json", "parse") => sig(vec![Str], io(Ty::json())),
        ("json", "to_str" | "pretty" | "kind") => sig(vec![Ty::json()], Str),
        ("json", "get") => sig(vec![Ty::json(), Str], io(Ty::json())),
        ("json", "at") => sig(vec![Ty::json(), Int], io(Ty::json())),
        ("json", "has") => sig(vec![Ty::json(), Str], Bool),
        ("json", "as_str") => sig(vec![Ty::json()], io(Str)),
        ("json", "as_int") => sig(vec![Ty::json()], io(Int)),
        ("json", "as_dec") => sig(vec![Ty::json()], io(Ty::dec())),
        ("json", "as_bool") => sig(vec![Ty::json()], io(Bool)),
        ("json", "as_list") => sig(vec![Ty::json()], io(Ty::list(Ty::json()))),
        ("json", "as_map") => sig(vec![Ty::json()], io(Ty::map(Str, Ty::json()))),
        ("json", "null") => sig(vec![], Ty::json()),
        ("json", "bool") => sig(vec![Bool], Ty::json()),
        ("json", "int") => sig(vec![Int], Ty::json()),
        ("json", "dec") => sig(vec![Ty::dec()], Ty::json()),
        ("json", "string") => sig(vec![Str], Ty::json()),
        ("json", "array") => sig(vec![Ty::list(Ty::json())], Ty::json()),
        ("json", "object") => sig(vec![Ty::map(Str, Ty::json())], Ty::json()),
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
        ("fs", "read_text") => effect(vec![Str], io(Str), Kind::FsRead, Some(0)),
        ("fs", "exists" | "is_dir") => effect(vec![Str], io(Bool), Kind::FsRead, Some(0)),
        ("fs", "list_dir") => effect(vec![Str], io(Ty::list(Str)), Kind::FsRead, Some(0)),
        ("fs", "write_text" | "append_text") => {
            effect(vec![Str, Str], io(Unit), Kind::FsWrite, Some(0))
        }
        ("fs", "create_dir" | "remove_file") => effect(vec![Str], io(Unit), Kind::FsWrite, Some(0)),
        ("net", "http_get") => effect(
            vec![Str],
            io(Ty::Named("HttpResponse".into())),
            Kind::NetConnect,
            Some(0),
        ),
        ("net", "http_post") => effect(
            vec![Str, Str],
            io(Ty::Named("HttpResponse".into())),
            Kind::NetConnect,
            Some(0),
        ),
        ("net", "request") => effect(
            vec![Str, Str, Ty::map(Str, Str), Str],
            io(Ty::Named("HttpResponse".into())),
            Kind::NetConnect,
            Some(1),
        ),
        ("env", "get") => effect(vec![Str], Ty::option(Str), Kind::EnvRead, Some(0)),
        ("clock", "now_ms" | "monotonic_ms") => effect(vec![], Int, Kind::Clock, None),
        ("random", "int") => effect(vec![Int, Int], Int, Kind::Random, None),
        ("stdout", "print" | "println") => effect(vec![Str], Unit, Kind::Stdout, None),
        ("stdin", "read_line") => effect(vec![], Ty::option(Str), Kind::Stdin, None),
        ("stdin", "read_all") => effect(vec![], Str, Kind::Stdin, None),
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
        Ty::Named(n) if n == "Dec" => Some("dec"),
        Ty::Named(n) if n == "Json" => Some("json"),
        Ty::Named(n) if n == "Date" => Some("date"),
        _ => None,
    }
}
