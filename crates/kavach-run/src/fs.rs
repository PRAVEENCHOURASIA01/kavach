use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use kavach_perm::abi::{ERR_DENIED, ERR_IO, ERR_NOT_FOUND};
use kavach_perm::{Kind, Manifest, normalize_path, path_covers};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsOp {
    ReadText,
    Exists,
    IsDir,
    ListDir,
    WriteText,
    AppendText,
    CreateDir,
    RemoveFile,
}

impl FsOp {
    pub fn name(self) -> &'static str {
        match self {
            FsOp::ReadText => "fs.read_text",
            FsOp::Exists => "fs.exists",
            FsOp::IsDir => "fs.is_dir",
            FsOp::ListDir => "fs.list_dir",
            FsOp::WriteText => "fs.write_text",
            FsOp::AppendText => "fs.append_text",
            FsOp::CreateDir => "fs.create_dir",
            FsOp::RemoveFile => "fs.remove_file",
        }
    }
}

pub enum FsValue {
    Unit,
    Bool(bool),
    Text(String),
    Names(Vec<String>),
}

enum Target {
    Dir(Dir),
    File { parent: Dir, name: String },
}

pub struct FsGrant {
    kind: Kind,
    path: String,
    target: Target,
}

type Failure = (i64, String);

pub fn open_grants(manifest: &Manifest, root: &Path) -> Result<Vec<FsGrant>, String> {
    let mut out = Vec::new();
    for g in &manifest.grants {
        if !matches!(g.kind, Kind::FsRead | Kind::FsWrite) {
            continue;
        }
        let path = g.arg.clone().unwrap_or_default();
        let real: PathBuf = if path == "." {
            root.to_path_buf()
        } else if let Some(rel) = path.strip_prefix("./") {
            root.join(rel)
        } else {
            PathBuf::from(&path)
        };
        let missing = |e: io::Error| {
            format!(
                "kavach.toml grants {g}, but {} cannot be opened: {e}",
                real.display()
            )
        };
        let meta = std::fs::metadata(&real).map_err(missing)?;
        let target = if meta.is_dir() {
            Target::Dir(Dir::open_ambient_dir(&real, ambient_authority()).map_err(missing)?)
        } else if meta.is_file() {
            let parent = real.parent().unwrap_or(Path::new("/"));
            let name = real
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or_else(|| format!("kavach.toml grants {g}, which has no file name"))?;
            Target::File {
                parent: Dir::open_ambient_dir(parent, ambient_authority()).map_err(missing)?,
                name,
            }
        } else {
            return Err(format!(
                "kavach.toml grants {g}, but {} is neither a directory nor a regular file",
                real.display()
            ));
        };
        out.push(FsGrant {
            kind: g.kind,
            path,
            target,
        });
    }
    Ok(out)
}

fn components(p: &str) -> Vec<&str> {
    p.split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect()
}

fn suffix(prefix: &str, path: &str) -> String {
    let skip = components(prefix).len();
    components(path)[skip..].join("/")
}

fn io_failure(op: FsOp, p: &str, e: io::Error) -> Failure {
    match e.kind() {
        io::ErrorKind::NotFound => (ERR_NOT_FOUND, p.to_string()),
        io::ErrorKind::PermissionDenied => (ERR_DENIED, format!("{} {p}: {e}", op.name())),
        io::ErrorKind::InvalidData => (ERR_IO, format!("{p} is not valid UTF-8")),
        _ => (ERR_IO, format!("{p}: {e}")),
    }
}

pub fn perform(
    grants: &[FsGrant],
    kind: Kind,
    op: FsOp,
    p: &str,
    candidates: &[String],
    data: Option<&str>,
) -> Result<FsValue, Failure> {
    let denied = |why: &str| Err((ERR_DENIED, format!("{} {p}: {why}", op.name())));
    if p.is_empty() || p.contains('\\') || p.chars().any(char::is_control) {
        return denied("not a valid path");
    }
    if !(p == "." || p.starts_with("./") || p.starts_with('/')) {
        return denied("paths must start with ./ or /");
    }
    if p.split('/').any(|s| s == "..") {
        return denied("paths may not contain ..");
    }
    let Ok(n) = normalize_path(p) else {
        return denied("not a valid path");
    };
    let Some(cand) = candidates
        .iter()
        .filter(|c| path_covers(c, &n))
        .max_by_key(|c| c.len())
    else {
        return denied("not permitted");
    };
    let Some(grant) = grants
        .iter()
        .filter(|g| g.kind == kind && path_covers(&g.path, cand))
        .max_by_key(|g| g.path.len())
    else {
        return denied("not permitted");
    };
    let rel_grant = suffix(&grant.path, cand);
    let rel_path = suffix(cand, &n);
    let fail = |e| io_failure(op, &n, e);
    match &grant.target {
        Target::File { parent, name } => {
            if !rel_grant.is_empty() || !rel_path.is_empty() {
                return Err((ERR_NOT_FOUND, n.clone()));
            }
            file_op(parent, name, op, data).map_err(fail)
        }
        Target::Dir(d) if rel_path.is_empty() => dir_op(d, &rel_grant, op, data).map_err(fail),
        Target::Dir(d) => {
            let base = if rel_grant.is_empty() {
                d.try_clone()
            } else {
                d.open_dir(&rel_grant)
            }
            .map_err(fail)?;
            dir_op(&base, &rel_path, op, data).map_err(fail)
        }
    }
}

fn not_found_false(
    r: io::Result<cap_std::fs::Metadata>,
    f: fn(&cap_std::fs::Metadata) -> bool,
) -> io::Result<FsValue> {
    match r {
        Ok(m) => Ok(FsValue::Bool(f(&m))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(FsValue::Bool(false)),
        Err(e) => Err(e),
    }
}

fn dir_op(base: &Dir, rel: &str, op: FsOp, data: Option<&str>) -> io::Result<FsValue> {
    let target = if rel.is_empty() { "." } else { rel };
    let whole = || io::Error::other("the granted directory itself");
    match op {
        FsOp::ReadText => Ok(FsValue::Text(base.read_to_string(target)?)),
        FsOp::Exists => not_found_false(base.metadata(target), |_| true),
        FsOp::IsDir => not_found_false(base.metadata(target), |m| m.is_dir()),
        FsOp::ListDir => {
            let mut names = Vec::new();
            for entry in base.read_dir(target)? {
                names.push(entry?.file_name().to_string_lossy().into_owned());
            }
            names.sort();
            Ok(FsValue::Names(names))
        }
        FsOp::WriteText => {
            if rel.is_empty() {
                return Err(whole());
            }
            base.write(target, data.unwrap_or_default())?;
            Ok(FsValue::Unit)
        }
        FsOp::AppendText => {
            if rel.is_empty() {
                return Err(whole());
            }
            let mut o = OpenOptions::new();
            o.append(true).create(true);
            base.open_with(target, &o)?
                .write_all(data.unwrap_or_default().as_bytes())?;
            Ok(FsValue::Unit)
        }
        FsOp::CreateDir => {
            if rel.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "already exists",
                ));
            }
            base.create_dir(target)?;
            Ok(FsValue::Unit)
        }
        FsOp::RemoveFile => {
            if rel.is_empty() {
                return Err(whole());
            }
            base.remove_file(target)?;
            Ok(FsValue::Unit)
        }
    }
}

fn file_op(parent: &Dir, name: &str, op: FsOp, data: Option<&str>) -> io::Result<FsValue> {
    let open = |configure: fn(&mut OpenOptions)| {
        let mut o = OpenOptions::new();
        configure(&mut o);
        o.follow(FollowSymlinks::No);
        parent.open_with(name, &o)
    };
    match op {
        FsOp::ReadText => {
            let mut s = String::new();
            open(|o| {
                o.read(true);
            })?
            .read_to_string(&mut s)?;
            Ok(FsValue::Text(s))
        }
        FsOp::Exists => not_found_false(parent.symlink_metadata(name), |_| true),
        FsOp::IsDir => not_found_false(parent.symlink_metadata(name), |m| m.is_dir()),
        FsOp::ListDir => Err(io::Error::other("not a directory")),
        FsOp::WriteText => {
            open(|o| {
                o.write(true).create(true).truncate(true);
            })?
            .write_all(data.unwrap_or_default().as_bytes())?;
            Ok(FsValue::Unit)
        }
        FsOp::AppendText => {
            open(|o| {
                o.append(true).create(true);
            })?
            .write_all(data.unwrap_or_default().as_bytes())?;
            Ok(FsValue::Unit)
        }
        FsOp::CreateDir => {
            parent.create_dir(name)?;
            Ok(FsValue::Unit)
        }
        FsOp::RemoveFile => {
            parent.remove_file(name)?;
            Ok(FsValue::Unit)
        }
    }
}
