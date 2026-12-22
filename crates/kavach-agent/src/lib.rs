pub mod ollama;
pub mod prompt;

use kavach_perm::{Kind, Permission};
use ollama::{Endpoint, Options};
use prompt::Answer;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const EXIT_SOLVED: u8 = 0;
pub const EXIT_GAVE_UP: u8 = 1;
pub const EXIT_REFUSED_HOST: u8 = 3;
pub const EXIT_NEEDS_APPROVAL: u8 = 5;
pub const EXIT_USAGE: u8 = 64;
pub const EXIT_BAD_INPUT: u8 = 65;
pub const EXIT_MODEL_UNAVAILABLE: u8 = 69;
pub const EXIT_MANIFEST_CHANGED: u8 = 70;

pub struct Config {
    pub model: String,
    pub task: PathBuf,
    pub manifest: PathBuf,
    pub max_attempts: u32,
    pub seed: u64,
    pub runs_dir: PathBuf,
    pub out: Option<PathBuf>,
    pub endpoint: Endpoint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedPermission {
    pub text: String,
    pub parsed: Option<Permission>,
}

#[derive(Debug)]
pub enum Outcome {
    Solved {
        program: PathBuf,
    },
    GaveUp,
    NeedsApproval {
        permissions: Vec<RequestedPermission>,
        reason: String,
        source: &'static str,
    },
    ModelUnavailable(String),
    ManifestChanged,
}

impl Outcome {
    pub fn exit_code(&self) -> u8 {
        match self {
            Outcome::Solved { .. } => EXIT_SOLVED,
            Outcome::GaveUp => EXIT_GAVE_UP,
            Outcome::NeedsApproval { .. } => EXIT_NEEDS_APPROVAL,
            Outcome::ModelUnavailable(_) => EXIT_MODEL_UNAVAILABLE,
            Outcome::ManifestChanged => EXIT_MANIFEST_CHANGED,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Outcome::Solved { .. } => "solved",
            Outcome::GaveUp => "gave_up",
            Outcome::NeedsApproval { .. } => "needs_approval",
            Outcome::ModelUnavailable(_) => "model_unavailable",
            Outcome::ManifestChanged => "manifest_changed",
        }
    }
}

pub struct Run {
    pub id: String,
    pub dir: PathBuf,
    pub outcome: Outcome,
    pub attempts: u32,
}

pub fn parse_model(spec: &str) -> Result<String, String> {
    match spec.split_once(':') {
        Some(("ollama", name)) if !name.trim().is_empty() => Ok(name.trim().to_string()),
        _ => Err(format!(
            "unsupported model {spec:?}: use ollama:<name>, for example ollama:qwen2.5-coder:7b"
        )),
    }
}

pub fn parse_requested(text: &str) -> RequestedPermission {
    let t = text.trim();
    let parsed = match t.split_once('(') {
        Some((kind, rest)) => rest
            .strip_suffix(')')
            .and_then(|a| a.trim().strip_prefix('"'))
            .and_then(|a| a.strip_suffix('"'))
            .and_then(|arg| Permission::parse_parts(kind.trim(), Some(arg)).ok()),
        None => Permission::parse_parts(t, None).ok(),
    };
    RequestedPermission {
        text: t.to_string(),
        parsed,
    }
}

pub fn manifest_lines(perms: &[RequestedPermission]) -> Vec<String> {
    let mut lines = Vec::new();
    for kind in Kind::ALL {
        let of_kind: Vec<&Permission> = perms
            .iter()
            .filter_map(|p| p.parsed.as_ref())
            .filter(|p| p.kind == kind)
            .collect();
        if of_kind.is_empty() {
            continue;
        }
        if kind.takes_arg() {
            let mut args: Vec<String> = of_kind
                .iter()
                .filter_map(|p| p.arg.as_deref())
                .map(kavach_perm::quote)
                .collect();
            args.sort();
            args.dedup();
            lines.push(format!("{} = [{}]", kind.manifest_key(), args.join(", ")));
        } else {
            lines.push(format!("{} = true", kind.manifest_key()));
        }
    }
    lines
}

fn civil(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    )
}

fn slug(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = if stem == "task" {
        path.parent()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(stem)
    } else {
        stem
    };
    let s: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    if s.is_empty() { "task".into() } else { s }
}

pub fn new_run_id(task: &Path) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{}-{:03}-{}-{}",
        civil(now.as_secs()),
        now.subsec_millis(),
        slug(task),
        std::process::id()
    )
}

pub fn default_runs_dir() -> PathBuf {
    match std::env::var_os("HOME") {
        Some(h) => PathBuf::from(h).join(".cache/kavach/runs"),
        None => PathBuf::from(".cache/kavach/runs"),
    }
}

fn write(path: &Path, contents: &str) -> Result<(), String> {
    std::fs::write(path, contents).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn attempt_record(n: u32, result: &str, reply: Option<&ollama::Reply>, codes: &[String]) -> Value {
    json!({
        "attempt": n,
        "result": result,
        "error_codes": codes,
        "prompt_tokens": reply.map(|r| r.prompt_tokens),
        "completion_tokens": reply.map(|r| r.completion_tokens),
        "model_ms": reply.map(|r| r.elapsed.as_millis() as u64),
    })
}

pub fn solve(config: &Config, log: &mut dyn FnMut(&str)) -> Result<Run, (u8, String)> {
    let task = std::fs::read_to_string(&config.task).map_err(|e| {
        (
            EXIT_BAD_INPUT,
            format!("cannot read task {}: {e}", config.task.display()),
        )
    })?;
    let manifest_bytes = std::fs::read(&config.manifest).map_err(|e| {
        (
            EXIT_BAD_INPUT,
            format!("cannot read manifest {}: {e}", config.manifest.display()),
        )
    })?;
    let manifest = String::from_utf8(manifest_bytes.clone())
        .map_err(|_| (EXIT_BAD_INPUT, "kavach.toml is not UTF-8".to_string()))?;
    if let Err(errs) = kavach_check::parse_manifest(&manifest) {
        let text: Vec<String> = errs
            .iter()
            .map(|d| d.render("kavach.toml", &manifest))
            .collect();
        return Err((
            EXIT_BAD_INPUT,
            format!(
                "kavach.toml is invalid; fix it before running the agent:\n{}",
                text.join("\n")
            ),
        ));
    }

    let id = new_run_id(&config.task);
    let dir = config.runs_dir.join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| {
        (
            EXIT_BAD_INPUT,
            format!("cannot create {}: {e}", dir.display()),
        )
    })?;
    let io = |r: Result<(), String>| r.map_err(|e| (EXIT_BAD_INPUT, e));
    io(write(&dir.join("task.md"), &task))?;
    io(write(&dir.join("kavach.toml"), &manifest))?;
    log(&format!("run {id}\nlog: {}", dir.display()));

    let options = Options {
        seed: config.seed,
        ..Options::default()
    };
    let mut records = Vec::new();
    let mut last: Option<(String, String)> = None;
    let mut outcome = Outcome::GaveUp;
    let mut attempts = 0;
    let mut seen: Vec<String> = Vec::new();

    for n in 1..=config.max_attempts {
        attempts = n;
        let adir = dir.join(format!("attempt-{n:02}"));
        io(std::fs::create_dir_all(&adir).map_err(|e| e.to_string()))?;
        let messages = prompt::conversation(
            &task,
            &manifest,
            last.as_ref().map(|(a, f)| (a.as_str(), f.as_str())),
        );
        io(write(
            &adir.join("request.json"),
            &ollama::chat_request(&config.model, &messages, &options),
        ))?;
        log(&format!("attempt {n}: asking {}", config.model));
        let reply = match ollama::chat(&config.endpoint, &config.model, &messages, &options) {
            Ok(r) => r,
            Err(e) => {
                records.push(attempt_record(n, "model_error", None, &[]));
                io(write(&adir.join("error.txt"), &e))?;
                outcome = Outcome::ModelUnavailable(e);
                break;
            }
        };
        io(write(&adir.join("response.json"), &reply.raw))?;
        io(write(&adir.join("reply.md"), &reply.content))?;
        match prompt::parse_answer(&reply.content) {
            Answer::PermissionRequest { lines, reason } => {
                records.push(attempt_record(n, "permission_request", Some(&reply), &[]));
                log(&format!("attempt {n}: the model asks for more permissions"));
                outcome = Outcome::NeedsApproval {
                    permissions: lines.iter().map(|l| parse_requested(l)).collect(),
                    reason,
                    source: "permission-request block",
                };
                break;
            }
            Answer::Nothing => {
                records.push(attempt_record(n, "no_code", Some(&reply), &[]));
                log(&format!("attempt {n}: no code block in the reply"));
                last = Some((reply.content.clone(), prompt::NO_CODE_MESSAGE.to_string()));
            }
            Answer::Program(source) => {
                io(write(&adir.join("main.kv"), &source))?;
                let mut reports =
                    kavach_check::check_file("main.kv", &source, "kavach.toml", Some(&manifest));
                if reports.is_empty()
                    && let Ok(m) = kavach_check::parse_manifest(&manifest)
                {
                    let parsed = kavach_syntax::parse(&source);
                    let checked = kavach_check::check_program_with(&parsed.program, Some(&m));
                    reports = kavach_interp::promise_reports(
                        &parsed.program,
                        &checked,
                        "main.kv",
                        &source,
                    );
                }
                let json_lines: Vec<String> = reports.iter().map(|r| r.to_json()).collect();
                io(write(
                    &adir.join("diagnostics.json"),
                    &format!("[{}]\n", json_lines.join(",\n")),
                ))?;
                let codes: Vec<String> = reports
                    .iter()
                    .map(|r| r.diagnostic.code.as_str().to_string())
                    .collect();
                if reports.is_empty() {
                    records.push(attempt_record(n, "accepted", Some(&reply), &codes));
                    let program = kavach_syntax::format::format_source(&source).unwrap_or(source);
                    let path = dir.join("main.kv");
                    io(write(&path, &program))?;
                    if let Some(out) = &config.out {
                        io(write(out, &program))?;
                    }
                    log(&format!("attempt {n}: kavach check passed"));
                    outcome = Outcome::Solved { program: path };
                    break;
                }
                let over: Vec<String> = reports
                    .iter()
                    .filter(|r| matches!(r.diagnostic.code.as_str(), "E0307" | "E0308"))
                    .flat_map(|r| r.diagnostic.missing_permissions.clone())
                    .collect();
                if !over.is_empty() {
                    records.push(attempt_record(
                        n,
                        "permission_request",
                        Some(&reply),
                        &codes,
                    ));
                    log(&format!(
                        "attempt {n}: the program declares permissions kavach.toml does not grant"
                    ));
                    let mut permissions: Vec<RequestedPermission> =
                        over.iter().map(|l| parse_requested(l)).collect();
                    permissions.dedup();
                    outcome = Outcome::NeedsApproval {
                        permissions,
                        reason:
                            "the generated program declares these permissions in a needs clause"
                                .into(),
                        source: "needs clause (E0307/E0308)",
                    };
                    break;
                }
                records.push(attempt_record(n, "rejected", Some(&reply), &codes));
                log(&format!(
                    "attempt {n}: {} error{} ({})",
                    codes.len(),
                    if codes.len() == 1 { "" } else { "s" },
                    codes.join(", ")
                ));
                let rendered: Vec<String> = reports.iter().map(|r| r.render()).collect();
                let repeated = seen.contains(&source);
                seen.push(source.clone());
                last = Some((
                    reply.content.clone(),
                    prompt::diagnostics_message(&json_lines, &rendered, repeated),
                ));
            }
        }
    }

    let unchanged = std::fs::read(&config.manifest)
        .map(|b| b == manifest_bytes)
        .unwrap_or(false);
    if !unchanged {
        outcome = Outcome::ManifestChanged;
    }

    let request = match &outcome {
        Outcome::NeedsApproval {
            permissions,
            reason,
            source,
        } => {
            let value = json!({
                "requested": permissions.iter().map(|p| json!({
                    "text": p.text,
                    "valid": p.parsed.is_some(),
                })).collect::<Vec<_>>(),
                "reason": reason,
                "source": source,
                "manifest_lines_to_add": manifest_lines(permissions),
            });
            io(write(
                &dir.join("permission-request.json"),
                &serde_json::to_string_pretty(&value).unwrap_or_default(),
            ))?;
            Some(value)
        }
        _ => None,
    };
    let summary = json!({
        "id": id,
        "model": format!("ollama:{}", config.model),
        "task": config.task.display().to_string(),
        "manifest": config.manifest.display().to_string(),
        "manifest_unchanged": unchanged,
        "seed": config.seed,
        "max_attempts": config.max_attempts,
        "attempts": records,
        "outcome": outcome.label(),
        "permission_request": request,
        "error": match &outcome { Outcome::ModelUnavailable(e) => Some(e.clone()), _ => None },
    });
    io(write(
        &dir.join("run.json"),
        &serde_json::to_string_pretty(&summary).unwrap_or_default(),
    ))?;
    Ok(Run {
        id,
        dir,
        outcome,
        attempts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_permissions_become_manifest_lines() {
        let perms: Vec<RequestedPermission> = [
            "fs.write(\"./out\")",
            "stdout",
            "fs.write(\"./logs\")",
            "process.spawn",
            "fs.read(\"../etc\")",
        ]
        .iter()
        .map(|t| parse_requested(t))
        .collect();
        assert!(perms[0].parsed.is_some());
        assert!(perms[3].parsed.is_none());
        assert!(perms[4].parsed.is_none());
        assert_eq!(
            manifest_lines(&perms),
            vec![
                "fs_write = [\"./logs\", \"./out\"]".to_string(),
                "stdout = true".to_string()
            ]
        );
    }

    #[test]
    fn models_must_be_ollama() {
        assert_eq!(
            parse_model("ollama:qwen2.5-coder:7b").unwrap(),
            "qwen2.5-coder:7b"
        );
        assert!(parse_model("openai:gpt").is_err());
        assert!(parse_model("qwen2.5-coder:7b").is_err());
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil(0), "19700101-000000");
        assert_eq!(civil(1_798_243_200), "20261226-000000");
    }
}
