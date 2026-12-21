use kavach_perm::{Kind, Manifest, Permission, covered};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use toml_edit::{Array, DocumentMut, value};

pub fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("KAVACH_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(d).join("kavach");
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
        .join("kavach")
}

pub struct Ledger {
    file: PathBuf,
}

impl Ledger {
    pub fn default_location() -> Ledger {
        Ledger::at(config_dir())
    }

    pub fn at(dir: impl Into<PathBuf>) -> Ledger {
        Ledger {
            file: dir.into().join("approvals"),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    fn entries(&self) -> Vec<(String, String)> {
        std::fs::read_to_string(&self.file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(d, p)| (d.to_string(), p.to_string()))
            .collect()
    }

    fn key(project: &Path) -> io::Result<String> {
        let canonical = std::fs::canonicalize(project)?;
        let key = canonical
            .to_str()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the project path is not valid UTF-8",
                )
            })?
            .to_string();
        if key.contains('\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the project path contains a line break",
            ));
        }
        Ok(key)
    }

    pub fn approved_digest(&self, project: &Path) -> Option<String> {
        let key = Ledger::key(project).ok()?;
        self.entries()
            .into_iter()
            .rev()
            .find(|(_, p)| *p == key)
            .map(|(d, _)| d)
    }

    pub fn is_approved(&self, project: &Path, manifest_text: &str) -> bool {
        self.approved_digest(project)
            .is_some_and(|d| d == digest(manifest_text))
    }

    pub fn approve(&self, project: &Path, manifest_text: &str) -> io::Result<()> {
        let key = Ledger::key(project)?;
        let mut lines: Vec<String> = self
            .entries()
            .into_iter()
            .filter(|(_, p)| *p != key)
            .map(|(d, p)| format!("{d} {p}"))
            .collect();
        lines.push(format!("{} {key}", digest(manifest_text)));
        let dir = self.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("approvals.tmp-{}", std::process::id()));
        std::fs::write(&tmp, lines.join("\n") + "\n")?;
        std::fs::rename(&tmp, &self.file)
    }
}

pub fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

fn unescape(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                _ => return Err("only \\\" and \\\\ escapes are allowed".into()),
            },
            '"' => return Err("unescaped quote".into()),
            c => out.push(c),
        }
    }
    Ok(out)
}

pub fn parse_permission(text: &str) -> Result<Permission, String> {
    let t = text.trim();
    let shape = || {
        format!(
            "`{t}` is not a permission; write it like fs.read(\"./data\"), net.connect(\"example.com:80\") or stdout"
        )
    };
    let (kind, arg) = match (t.find('('), t.ends_with(')')) {
        (Some(i), true) => {
            let inner = t[i + 1..t.len() - 1].trim();
            let quoted = inner
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or_else(shape)?;
            let arg = unescape(quoted).map_err(|e| format!("`{t}`: {e}"))?;
            (t[..i].trim(), Some(arg))
        }
        (None, false) => (t, None),
        _ => return Err(shape()),
    };
    Permission::parse_parts(kind, arg.as_deref()).map_err(|e| match e.suggestion {
        Some(s) => format!("`{t}`: {}; {s}", e.message),
        None => format!("`{t}`: {}", e.message),
    })
}

pub fn describe(p: &Permission, project: Option<&Path>) -> String {
    let arg = p.arg.as_deref().unwrap_or("");
    let place = |a: &str| match (project, a.strip_prefix("./"), a) {
        (Some(dir), Some(rel), _) => format!("{a} ({})", dir.join(rel).display()),
        (Some(dir), None, ".") => format!(". ({})", dir.display()),
        _ => a.to_string(),
    };
    match p.kind {
        Kind::FsRead => format!("read files under {}", place(arg)),
        Kind::FsWrite => format!("create, change and delete files under {}", place(arg)),
        Kind::NetConnect => format!("send HTTP requests to {arg}"),
        Kind::EnvRead => format!("read the environment variable {arg}"),
        Kind::Clock => "read the current time".into(),
        Kind::Random => "use random numbers".into(),
        Kind::Stdout => "print output".into(),
        Kind::Stdin => "read standard input".into(),
    }
}

pub fn describe_list(perms: &[Permission], project: Option<&Path>) -> String {
    if perms.is_empty() {
        return "- nothing: no files, network, environment or output".into();
    }
    perms
        .iter()
        .map(|p| format!("- {}", describe(p, project)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn same_dependencies(a: &Manifest, b: &Manifest) -> bool {
    let names = |m: &Manifest| -> Vec<(String, String)> {
        m.dependencies
            .iter()
            .map(|d| (d.name.clone(), d.path.clone()))
            .collect()
    };
    names(a) == names(b)
}

pub fn add_grants(manifest_text: &str, add: &[Permission]) -> Result<String, String> {
    let current = Manifest::parse(manifest_text)
        .map_err(|_| "kavach.toml is not valid; fix it before granting more".to_string())?;
    let mut doc: DocumentMut = manifest_text
        .parse()
        .map_err(|e| format!("kavach.toml is not valid TOML: {e}"))?;
    let mut grants = current.grants.clone();
    let item = doc
        .as_table_mut()
        .entry("permissions")
        .or_insert(toml_edit::table());
    let table = item
        .as_table_like_mut()
        .ok_or("[permissions] in kavach.toml is not a table")?;
    for p in add {
        if covered(p, &grants) {
            continue;
        }
        let key = p.kind.manifest_key();
        match &p.arg {
            None => {
                table.insert(key, value(true));
            }
            Some(a) => match table.get_mut(key) {
                Some(existing) => existing
                    .as_array_mut()
                    .ok_or(format!("`{key}` in kavach.toml is not a list"))?
                    .push(a.as_str()),
                None => {
                    let mut list = Array::new();
                    list.push(a.as_str());
                    table.insert(key, value(list));
                }
            },
        }
        grants.push(p.clone());
    }
    let out = doc.to_string();
    let after = Manifest::parse(&out)
        .map_err(|_| "granting produced an invalid kavach.toml; nothing was changed".to_string())?;
    let complete = add
        .iter()
        .chain(current.grants.iter())
        .all(|p| covered(p, &after.grants))
        && after.grants.iter().all(|g| covered(g, &grants))
        && same_dependencies(&after, &current)
        && after.name == current.name;
    if !complete {
        return Err(
            "granting did not produce the expected kavach.toml; nothing was changed".into(),
        );
    }
    Ok(out)
}
