use crate::{ErrorClass, PermError, quote};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    Relative,
    Absolute,
}

fn split(s: &str) -> Result<(Root, &str), PermError> {
    if s == "." {
        return Ok((Root::Relative, ""));
    }
    if let Some(rest) = s.strip_prefix("./") {
        return Ok((Root::Relative, rest));
    }
    if let Some(rest) = s.strip_prefix('/') {
        return Ok((Root::Absolute, rest));
    }
    if s == ".." || s.starts_with("../") {
        return Err(PermError::new(
            ErrorClass::EscapesRoot,
            format!("{} climbs above the project root", quote(s)),
        )
        .suggest("name a path inside the project, starting with `./`"));
    }
    let err = PermError::new(
        ErrorClass::NonCanonical,
        format!("path {} must start with `./` or `/`", quote(s)),
    );
    if s.is_empty() {
        return Err(err.suggest("write \".\" for the project root"));
    }
    Err(err.suggest(format!("write {}", quote(&format!("./{s}")))))
}

pub fn normalize_path(s: &str) -> Result<String, PermError> {
    if let Some(c) = s.chars().find(|c| *c == '\\' || c.is_control()) {
        let what = match c {
            '\\' => "a backslash".to_string(),
            '\0' => "a NUL character".to_string(),
            c => format!("the control character U+{:04X}", c as u32),
        };
        return Err(PermError::new(
            ErrorClass::NonCanonical,
            format!("path {} contains {what}, which is not allowed", quote(s)),
        )
        .suggest("separate path segments with `/` and use only printable characters"));
    }
    let (root, rest) = split(s)?;
    let mut parts: Vec<&str> = Vec::new();
    for comp in rest.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    let base = if root == Root::Relative {
                        "the project root"
                    } else {
                        "`/`"
                    };
                    return Err(PermError::new(
                        ErrorClass::EscapesRoot,
                        format!("{} climbs above {base}", quote(s)),
                    )
                    .suggest("name a path inside the project, starting with `./`"));
                }
            }
            c => parts.push(c),
        }
    }
    let joined = parts.join("/");
    Ok(match (root, parts.is_empty()) {
        (Root::Relative, true) => ".".to_string(),
        (Root::Relative, false) => format!("./{joined}"),
        (Root::Absolute, _) => format!("/{joined}"),
    })
}

pub fn check_canonical_path(s: &str) -> Result<(), PermError> {
    let n = normalize_path(s)?;
    if n == s {
        return Ok(());
    }
    Err(PermError::new(
        ErrorClass::NonCanonical,
        format!("path {} is not in canonical form", quote(s)),
    )
    .suggest(format!("write {}", quote(&n))))
}

fn components(s: &str) -> Option<(Root, Vec<&str>)> {
    let (root, rest) = split(s).ok()?;
    let comps = rest.split('/').filter(|c| !c.is_empty()).collect();
    Some((root, comps))
}

pub fn path_covers(prefix: &str, path: &str) -> bool {
    match (components(prefix), components(path)) {
        (Some((r1, p)), Some((r2, q))) => r1 == r2 && q.len() >= p.len() && q[..p.len()] == p[..],
        _ => false,
    }
}
