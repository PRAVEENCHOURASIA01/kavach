pub mod abi;
mod manifest;
mod net;
mod path;

pub use manifest::{Dependency, Manifest, ManifestError, RESERVED_NAMES};
pub use net::{Url, check_host, check_host_port, parse_url};
pub use path::{check_canonical_path, normalize_path, path_covers};

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    FsRead,
    FsWrite,
    NetConnect,
    EnvRead,
    Clock,
    Random,
    Stdout,
    Stdin,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::FsRead,
        Kind::FsWrite,
        Kind::NetConnect,
        Kind::EnvRead,
        Kind::Clock,
        Kind::Random,
        Kind::Stdout,
        Kind::Stdin,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::FsRead => "fs.read",
            Kind::FsWrite => "fs.write",
            Kind::NetConnect => "net.connect",
            Kind::EnvRead => "env.read",
            Kind::Clock => "clock",
            Kind::Random => "random",
            Kind::Stdout => "stdout",
            Kind::Stdin => "stdin",
        }
    }

    pub fn manifest_key(self) -> &'static str {
        match self {
            Kind::FsRead => "fs_read",
            Kind::FsWrite => "fs_write",
            Kind::NetConnect => "net_connect",
            Kind::EnvRead => "env_read",
            Kind::Clock => "clock",
            Kind::Random => "random",
            Kind::Stdout => "stdout",
            Kind::Stdin => "stdin",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn from_manifest_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.manifest_key() == key)
    }

    pub fn takes_arg(self) -> bool {
        matches!(
            self,
            Kind::FsRead | Kind::FsWrite | Kind::NetConnect | Kind::EnvRead
        )
    }

    pub fn example(self) -> &'static str {
        match self {
            Kind::FsRead => "fs.read(\"./data\")",
            Kind::FsWrite => "fs.write(\"./out\")",
            Kind::NetConnect => "net.connect(\"localhost:8080\")",
            Kind::EnvRead => "env.read(\"APP_MODE\")",
            Kind::Clock => "clock",
            Kind::Random => "random",
            Kind::Stdout => "stdout",
            Kind::Stdin => "stdin",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    UnknownKind,
    NonCanonical,
    EscapesRoot,
    InvalidUrl,
    InvalidManifest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermError {
    pub class: ErrorClass,
    pub message: String,
    pub suggestion: Option<String>,
}

impl PermError {
    pub(crate) fn new(class: ErrorClass, message: impl Into<String>) -> PermError {
        PermError {
            class,
            message: message.into(),
            suggestion: None,
        }
    }

    pub(crate) fn suggest(mut self, s: impl Into<String>) -> PermError {
        self.suggestion = Some(s.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Permission {
    pub kind: Kind,
    pub arg: Option<String>,
}

pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.arg {
            Some(a) => write!(f, "{}({})", self.kind.name(), quote(a)),
            None => f.write_str(self.kind.name()),
        }
    }
}

impl Permission {
    pub fn nullary(kind: Kind) -> Permission {
        Permission { kind, arg: None }
    }

    pub fn new(kind: Kind, arg: Option<&str>) -> Result<Permission, PermError> {
        match (kind.takes_arg(), arg) {
            (false, None) => Ok(Permission::nullary(kind)),
            (false, Some(_)) => Err(PermError::new(
                ErrorClass::NonCanonical,
                format!("`{}` takes no argument", kind.name()),
            )
            .suggest(format!("write `{}`", kind.name()))),
            (true, None) => Err(PermError::new(
                ErrorClass::NonCanonical,
                format!("`{}` needs an argument", kind.name()),
            )
            .suggest(format!("for example `{}`", kind.example()))),
            (true, Some(a)) => {
                match kind {
                    Kind::FsRead | Kind::FsWrite => check_canonical_path(a)?,
                    Kind::NetConnect => check_host_port(a)?,
                    _ => check_env_name(a)?,
                }
                Ok(Permission {
                    kind,
                    arg: Some(a.to_string()),
                })
            }
        }
    }

    pub fn parse_parts(kind: &str, arg: Option<&str>) -> Result<Permission, PermError> {
        match Kind::from_name(kind) {
            Some(k) => Permission::new(k, arg),
            None => {
                let known: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
                Err(PermError::new(
                    ErrorClass::UnknownKind,
                    format!("`{kind}` is not a Kavach permission"),
                )
                .suggest(format!("the permissions are {}", known.join(", "))))
            }
        }
    }

    pub fn covers(&self, q: &Permission) -> bool {
        if self.kind != q.kind {
            return false;
        }
        match (&self.arg, &q.arg) {
            (None, None) => true,
            (Some(p), Some(r)) => match self.kind {
                Kind::FsRead | Kind::FsWrite => path_covers(p, r),
                _ => p == r,
            },
            _ => false,
        }
    }
}

pub fn check_env_name(name: &str) -> Result<(), PermError> {
    let mut chars = name.chars();
    let ok = match chars.next() {
        Some(c) if c.is_ascii_uppercase() || c == '_' => {
            chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        }
        _ => false,
    };
    if ok {
        return Ok(());
    }
    let mut err = PermError::new(
        ErrorClass::NonCanonical,
        format!(
            "{} is not a valid environment variable name: use A-Z, 0-9 and _, not starting with a digit",
            quote(name)
        ),
    );
    let upper = name.to_ascii_uppercase();
    if upper != name && check_env_name(&upper).is_ok() {
        err = err.suggest(format!("write {}", quote(&upper)));
    }
    Err(err)
}

pub fn covered(q: &Permission, set: &[Permission]) -> bool {
    set.iter().any(|p| p.covers(q))
}

pub fn missing(needed: &[Permission], granted: &[Permission]) -> Vec<Permission> {
    let mut out: Vec<Permission> = Vec::new();
    for q in needed {
        if !covered(q, granted) && !out.contains(q) {
            out.push(q.clone());
        }
    }
    out
}

pub fn equivalent(a: &[Permission], b: &[Permission]) -> bool {
    missing(a, b).is_empty() && missing(b, a).is_empty()
}

pub fn has_kind(set: &[Permission], kind: Kind) -> bool {
    set.iter().any(|p| p.kind == kind)
}

pub fn literal_resource(kind: Kind, literal: &str) -> Result<Permission, PermError> {
    let arg = match kind {
        Kind::FsRead | Kind::FsWrite => normalize_path(literal)?,
        Kind::NetConnect => {
            let url = parse_url(literal).map_err(|m| PermError::new(ErrorClass::InvalidUrl, m))?;
            format!("{}:{}", url.host, url.port)
        }
        Kind::EnvRead => {
            check_env_name(literal)?;
            literal.to_string()
        }
        _ => return Ok(Permission::nullary(kind)),
    };
    Ok(Permission {
        kind,
        arg: Some(arg),
    })
}

pub fn render_list(perms: &[Permission]) -> String {
    if perms.is_empty() {
        return "nothing".to_string();
    }
    perms
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
