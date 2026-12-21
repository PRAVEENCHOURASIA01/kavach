use crate::{ErrorClass, Kind, PermError, Permission};
use std::ops::Range;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub grants: Vec<Permission>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub path: String,
    pub span: Range<usize>,
}

pub const RESERVED_NAMES: &[&str] = &[
    "fs", "net", "env", "clock", "random", "stdout", "stdin", "str", "list", "map", "int",
];

fn dependencies(
    value: &Spanned<DeValue<'_>>,
    deps: &mut Vec<Dependency>,
    errors: &mut Vec<ManifestError>,
) {
    let DeValue::Table(t) = value.get_ref() else {
        errors.push(invalid(value.span(), "[dependencies] must be a table"));
        return;
    };
    for (k, v) in t {
        let name = k.get_ref().to_string();
        let good_name = name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            && !RESERVED_NAMES.contains(&name.as_str());
        if !good_name {
            errors.push(invalid(
                k.span(),
                format!("dependency name `{name}` must be lower_snake_case and not a library module name"),
            ));
            continue;
        }
        let path = match v.get_ref() {
            DeValue::Table(inner) => {
                let mut path = None;
                for (ik, iv) in inner {
                    match (ik.get_ref().as_ref(), iv.get_ref()) {
                        ("path", DeValue::String(s)) => path = Some(s.to_string()),
                        (other, _) => errors.push(invalid(
                            ik.span(),
                            format!("unknown key `{other}` in dependency `{name}`; only `path` is allowed"),
                        )),
                    }
                }
                path
            }
            _ => None,
        };
        match path {
            Some(p) if crate::normalize_path(&p).is_ok_and(|n| n == p && n.starts_with("./")) => {
                deps.push(Dependency {
                    name,
                    path: p,
                    span: v.span(),
                })
            }
            _ => errors.push(ManifestError {
                suggestion: Some(format!("write `{name} = {{ path = \"./deps/{name}\" }}`")),
                ..invalid(
                    v.span(),
                    format!(
                        "dependency `{name}` needs a canonical relative `path` inside the project"
                    ),
                )
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    pub class: ErrorClass,
    pub span: Range<usize>,
    pub message: String,
    pub suggestion: Option<String>,
}

fn invalid(span: Range<usize>, message: impl Into<String>) -> ManifestError {
    ManifestError {
        class: ErrorClass::InvalidManifest,
        span,
        message: message.into(),
        suggestion: None,
    }
}

fn from_perm(span: Range<usize>, e: PermError) -> ManifestError {
    ManifestError {
        class: e.class,
        span,
        message: e.message,
        suggestion: e.suggestion,
    }
}

fn type_name(v: &DeValue<'_>) -> &'static str {
    match v {
        DeValue::String(_) => "a string",
        DeValue::Integer(_) => "an integer",
        DeValue::Float(_) => "a float",
        DeValue::Boolean(_) => "a boolean",
        DeValue::Datetime(_) => "a date",
        DeValue::Array(_) => "an array",
        DeValue::Table(_) => "a table",
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, Vec<ManifestError>> {
        let root = match DeTable::parse(text) {
            Ok(t) => t,
            Err(e) => {
                let span = e.span().unwrap_or(0..0);
                return Err(vec![invalid(
                    span,
                    format!("kavach.toml is not valid TOML: {}", e.message().trim()),
                )]);
            }
        };
        let mut errors = Vec::new();
        let mut name = None;
        let mut grants = Vec::new();
        let mut saw_package = false;
        let mut dependencies_list = Vec::new();
        for (key, value) in root.get_ref() {
            match key.get_ref().as_ref() {
                "package" => {
                    saw_package = true;
                    name = package(value, &mut errors);
                }
                "permissions" => permissions(value, &mut grants, &mut errors),
                "dependencies" => dependencies(value, &mut dependencies_list, &mut errors),
                other => errors.push(ManifestError {
                    suggestion: Some(
                        "kavach.toml has only [package], [permissions] and [dependencies]".into(),
                    ),
                    ..invalid(key.span(), format!("unknown section `{other}`"))
                }),
            }
        }
        if !saw_package {
            errors.push(ManifestError {
                suggestion: Some("add `[package]` with `name = \"...\"`".into()),
                ..invalid(0..0, "kavach.toml has no [package] section")
            });
        }
        if !errors.is_empty() {
            errors.sort_by_key(|e| (e.span.start, e.span.end));
            return Err(errors);
        }
        Ok(Manifest {
            name: name.unwrap_or_default(),
            grants,
            dependencies: dependencies_list,
        })
    }

    pub fn missing_key_line(kind: Kind, perms: &[Permission]) -> String {
        let args: Vec<&Permission> = perms.iter().filter(|p| p.kind == kind).collect();
        if !kind.takes_arg() {
            return format!("{} = true", kind.manifest_key());
        }
        let items: Vec<String> = args
            .iter()
            .filter_map(|p| p.arg.as_deref())
            .map(crate::quote)
            .collect();
        format!("{} = [{}]", kind.manifest_key(), items.join(", "))
    }
}

fn package(value: &Spanned<DeValue<'_>>, errors: &mut Vec<ManifestError>) -> Option<String> {
    let DeValue::Table(t) = value.get_ref() else {
        errors.push(invalid(value.span(), "[package] must be a table"));
        return None;
    };
    let mut name = None;
    for (k, v) in t {
        match (k.get_ref().as_ref(), v.get_ref()) {
            ("name", DeValue::String(s)) if !s.is_empty() => name = Some(s.to_string()),
            ("name", other) => errors.push(invalid(
                v.span(),
                format!(
                    "`name` must be a non-empty string, found {}",
                    type_name(other)
                ),
            )),
            (other, _) => errors.push(invalid(
                k.span(),
                format!(
                    "unknown key `{other}` in [package]; only `name` is allowed"
                ),
            )),
        }
    }
    if name.is_none() && !errors.iter().any(|e| e.span.start >= value.span().start) {
        errors.push(invalid(value.span(), "[package] has no `name`"));
    }
    name
}

fn permissions(
    value: &Spanned<DeValue<'_>>,
    grants: &mut Vec<Permission>,
    errors: &mut Vec<ManifestError>,
) {
    let DeValue::Table(t) = value.get_ref() else {
        errors.push(invalid(value.span(), "[permissions] must be a table"));
        return;
    };
    for (k, v) in t {
        let key = k.get_ref().as_ref();
        let Some(kind) = Kind::from_manifest_key(key) else {
            let keys: Vec<&str> = Kind::ALL.iter().map(|k| k.manifest_key()).collect();
            errors.push(ManifestError {
                suggestion: Some(format!("the permission keys are {}", keys.join(", "))),
                ..invalid(k.span(), format!("unknown permission key `{key}`"))
            });
            continue;
        };
        match (kind.takes_arg(), v.get_ref()) {
            (false, DeValue::Boolean(b)) => {
                if *b {
                    grants.push(Permission::nullary(kind));
                }
            }
            (false, other) => errors.push(invalid(
                v.span(),
                format!("`{key}` must be true or false, found {}", type_name(other)),
            )),
            (true, DeValue::Array(items)) => {
                for item in items {
                    match item.get_ref() {
                        DeValue::String(s) => match Permission::new(kind, Some(s)) {
                            Ok(p) => grants.push(p),
                            Err(e) => errors.push(from_perm(item.span(), e)),
                        },
                        other => errors.push(invalid(
                            item.span(),
                            format!(
                                "entries of `{key}` must be strings, found {}",
                                type_name(other)
                            ),
                        )),
                    }
                }
            }
            (true, other) => errors.push(ManifestError {
                suggestion: Some(format!("for example `{key} = [\"...\"]`")),
                ..invalid(
                    v.span(),
                    format!(
                        "`{key}` must be a list of strings, found {}",
                        type_name(other)
                    ),
                )
            }),
        }
    }
}
