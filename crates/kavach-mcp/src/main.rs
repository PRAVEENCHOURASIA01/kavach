use kavach_check::Report;
use kavach_check::approval::{
    Ledger, add_grants, describe_list, digest, parse_permission, write_atomically,
};
use kavach_check::project::check_project;
use kavach_check::{explain::explain, parse_manifest};
use kavach_perm::{Manifest, missing};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PROTOCOL: &str = "2025-06-18";
const MAX_SOURCE: usize = 256 * 1024;
const MAX_OUTPUT: usize = 64 * 1024;
const MAX_REASON: usize = 500;
const REFERENCE: &str = include_str!("../../../docs/llm-reference.md");
const STARTER: &str = "[package]\nname = \"workspace\"\n\n[permissions]\nstdout = true\n";

const USAGE: &str = "usage: kavach-mcp [--root <dir>] | --version | --help

A Model Context Protocol server over stdio. It lets an AI assistant check and run
Kavach programs with only the permissions you approved.

  --root <dir>   the default project folder (or set KAVACH_ROOT). If it has no
                 kavach.toml, one is created that only allows printing output.

Approve a folder's permissions with `kavach approve <dir>`, or in your MCP client
when it supports elicitation. Approvals are kept in ~/.config/kavach/approvals and
every run is logged to ~/.cache/kavach/mcp-audit.jsonl.
";

const WORKFLOW: &str = "How to use Kavach through these tools:

1. Write a complete Kavach program with `fn main`, following the reference below. Kavach is not Rust or Python: read the \"Not in Kavach\" list.
2. Add an `example` block for each function you write, including edge cases. Call kavach_check with the program as `source`; it also runs the examples. Fix every diagnostic until it returns []. For E0501, fix the code, not the example, unless the example itself was wrong; then tell the user.
3. Call kavach_run with the same `source`. File paths are relative to the project folder, such as \"./data/in.csv\". Every function declares the permissions it uses in `needs`.
4. If a diagnostic says the project does not grant a permission (E0307, E0308), decide whether the user's request needs it. If it does, call kavach_request_permissions with the permissions from `missing_permissions` and a one-line reason. The user decides. Never edit kavach.toml, and never work around a refusal.
5. kavach_permissions shows what programs in the project may do.";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut v = self.0.lock().expect("capture lock");
        let room = MAX_OUTPUT.saturating_sub(v.len());
        v.extend_from_slice(&buf[..buf.len().min(room)]);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Capture {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("capture lock")).into_owned()
    }
}

fn tools() -> Value {
    let project = json!({"type": "string", "description": "Project folder holding kavach.toml. Defaults to the folder kavach-mcp was started with."});
    let source = json!({"type": "string", "description": "The complete Kavach program."});
    let file = json!({"type": "string", "description": "Instead of source: a .kv file inside the project folder."});
    json!([
        {"name": "kavach_reference",
         "description": "Return the Kavach language reference and how to use these tools. Read it before writing your first Kavach program.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "kavach_check",
         "description": "Type- and permission-check a Kavach program against the project's permissions without running it. Returns a JSON list of diagnostics; [] means it checks.",
         "inputSchema": {"type": "object", "properties": {"source": source, "file": file, "project": project}}},
        {"name": "kavach_run",
         "description": "Check, compile and run a Kavach program in the project folder with exactly the permissions the user approved. Returns the exit code, stdout, and every file, network and environment access with ok or denied. If the user has not approved the project's permissions, they are asked first.",
         "inputSchema": {"type": "object", "properties": {"source": source, "file": file, "project": project, "stdin": {"type": "string"}, "seed": {"type": "integer"}}}},
        {"name": "kavach_permissions",
         "description": "Show, in plain words, what programs in the project may do, and whether the user approved it.",
         "inputSchema": {"type": "object", "properties": {"project": project}}},
        {"name": "kavach_request_permissions",
         "description": "Ask the user for more permissions, written like fs.read(\"./reports\") or net.connect(\"api.example.com:80\"). Use the permissions from missing_permissions, and only when the user's request needs them. Only the user can approve.",
         "inputSchema": {"type": "object", "properties": {"permissions": {"type": "array", "items": {"type": "string"}}, "reason": {"type": "string", "description": "One sentence on why the user's request needs them."}, "project": project}, "required": ["permissions", "reason"]}},
        {"name": "kavach_explain",
         "description": "Explain a Kavach diagnostic code such as E0307.",
         "inputSchema": {"type": "object", "properties": {"code": {"type": "string"}}, "required": ["code"]}}
    ])
}

fn text(s: impl Into<String>, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": s.into()}], "isError": is_error})
}

fn expand_home(p: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match (p.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) => h.join(rest),
        (None, Some(h)) if p == "~" => h,
        _ => PathBuf::from(p),
    }
}

fn shell_word(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:=@%,".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn kavach_command(exe: Option<PathBuf>) -> String {
    exe.as_deref()
        .and_then(Path::parent)
        .map(|d| d.join("kavach"))
        .filter(|k| k.is_file())
        .map(|k| shell_word(&k.display().to_string()))
        .unwrap_or_else(|| "kavach".to_string())
}

fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("KAVACH_CACHE_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".cache")
        .join("kavach")
}

fn prepare_root(root: &Path, ledger: &Ledger) -> Result<PathBuf, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("cannot create {}: {e}", root.display()))?;
    let root = std::fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let manifest = root.join("kavach.toml");
    if !manifest.exists() {
        write_atomically(&manifest, STARTER)
            .map_err(|e| format!("cannot write {}: {e}", manifest.display()))?;
        ledger
            .approve(&root, STARTER)
            .map_err(|e| format!("cannot record the approval: {e}"))?;
    }
    Ok(root)
}

struct Project {
    dir: PathBuf,
    text: String,
    manifest: Manifest,
}

fn diagnostics(reports: &[Report]) -> String {
    let items: Vec<Value> = reports
        .iter()
        .map(|r| serde_json::from_str(&r.to_json()).unwrap_or(Value::Null))
        .collect();
    let mut out = serde_json::to_string_pretty(&items).unwrap_or_default();
    let mut needed: Vec<&String> = Vec::new();
    for m in reports
        .iter()
        .flat_map(|r| &r.diagnostic.missing_permissions)
    {
        if !needed.contains(&m) {
            needed.push(m);
        }
    }
    if !needed.is_empty() {
        let list: Vec<&str> = needed.iter().map(|s| s.as_str()).collect();
        out.push_str(&format!(
            "\n\nThe program needs permissions this project does not grant: {}. If the user's request really needs them, call kavach_request_permissions with exactly these permissions and a one-line reason. Otherwise change the program.",
            list.join(", ")
        ));
    }
    out
}

fn program(args: &Value, dir: &Path) -> Result<(String, String), String> {
    match (args["source"].as_str(), args["file"].as_str()) {
        (Some(_), Some(_)) => Err("pass either `source` or `file`, not both".into()),
        (Some(s), None) if s.len() > MAX_SOURCE => Err("the program is too large".into()),
        (Some(s), None) => Ok(("main.kv".into(), s.to_string())),
        (None, Some(f)) => {
            let outside = || format!("`{f}` must be a .kv file inside the project folder");
            if !f.ends_with(".kv") || Path::new(f).is_absolute() || f.split('/').any(|c| c == "..")
            {
                return Err(outside());
            }
            let real =
                std::fs::canonicalize(dir.join(f)).map_err(|e| format!("cannot read {f}: {e}"))?;
            if !real.starts_with(dir) {
                return Err(outside());
            }
            let source =
                std::fs::read_to_string(&real).map_err(|e| format!("cannot read {f}: {e}"))?;
            Ok((f.to_string(), source))
        }
        (None, None) => Err("pass the program text as `source`".into()),
    }
}

fn clean(s: &str, limit: usize) -> String {
    s.trim()
        .chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

struct Server<R, W> {
    input: std::io::Lines<R>,
    output: W,
    root: Option<PathBuf>,
    ledger: Ledger,
    audit: Option<PathBuf>,
    elicitation: bool,
    queued: VecDeque<Value>,
    current: Option<Value>,
    next_id: u64,
    kavach: String,
}

impl<R: BufRead, W: Write> Server<R, W> {
    fn send(&mut self, v: &Value) {
        let _ = writeln!(self.output, "{v}");
        let _ = self.output.flush();
    }

    fn receive(&mut self) -> Option<Value> {
        loop {
            let line = self.input.next()?.ok()?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line) {
                Ok(v) => return Some(v),
                Err(e) => self.send(&json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}})),
            }
        }
    }

    fn serve(&mut self) {
        loop {
            let msg = match self.queued.pop_front() {
                Some(m) => m,
                None => match self.receive() {
                    Some(m) => m,
                    None => return,
                },
            };
            if let Some(reply) = self.handle(&msg) {
                self.send(&reply);
            }
        }
    }

    fn instructions(&self) -> String {
        let place = match &self.root {
            Some(r) => format!(
                " The default project folder is {}; paths in programs are relative to it, such as \"./data/in.csv\".",
                r.display()
            ),
            None => String::new(),
        };
        format!(
            "Kavach runs small programs with only the permissions the user approved for a project folder. Call kavach_reference before writing your first Kavach program; the language is not Rust or Python.{place} Never edit kavach.toml: ask for more permissions with kavach_request_permissions, and the user decides."
        )
    }

    fn handle(&mut self, msg: &Value) -> Option<Value> {
        let method = msg.get("method")?.as_str().unwrap_or("");
        let id = msg.get("id").cloned();
        let result = match method {
            "initialize" => {
                self.elicitation = msg["params"]["capabilities"]["elicitation"].is_object();
                Ok(json!({
                    "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "kavach-mcp", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": self.instructions()
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("").to_string();
                let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
                self.current = id.clone();
                let r = self.call(&name, &args);
                self.current = None;
                Ok(r)
            }
            _ if id.is_none() => return None,
            other => Err(json!({"code": -32601, "message": format!("method not found: {other}")})),
        };
        let id = id?;
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        })
    }

    fn call(&mut self, name: &str, args: &Value) -> Value {
        let r = match name {
            "kavach_reference" => Ok(format!("{WORKFLOW}\n\n{REFERENCE}")),
            "kavach_check" => self.check(args),
            "kavach_run" => return self.run(args),
            "kavach_permissions" => self.permissions(args),
            "kavach_request_permissions" => self.request(args),
            "kavach_explain" => {
                let code = args["code"].as_str().unwrap_or("");
                explain(code)
                    .map(str::to_string)
                    .ok_or(format!("unknown code `{code}`"))
            }
            other => Err(format!("unknown tool `{other}`")),
        };
        match r {
            Ok(t) => text(t, false),
            Err(e) => text(e, true),
        }
    }

    fn project(&self, args: &Value) -> Result<Project, String> {
        let dir = match (args["project"].as_str(), &self.root) {
            (Some(p), Some(root)) => root.join(expand_home(p)),
            (Some(p), None) => expand_home(p),
            (None, Some(root)) => root.clone(),
            (None, None) => {
                return Err("no project folder: pass `project`, or ask the user to start kavach-mcp with --root <dir>".into());
            }
        };
        let dir = std::fs::canonicalize(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let text = std::fs::read_to_string(dir.join("kavach.toml")).map_err(|_| {
            format!(
                "{} has no kavach.toml; ask the user to create one",
                dir.display()
            )
        })?;
        let manifest = parse_manifest(&text).map_err(|errs| {
            let rendered: Vec<String> = errs
                .iter()
                .map(|d| d.render("kavach.toml", &text))
                .collect();
            format!(
                "kavach.toml in {} is not valid:\n{}",
                dir.display(),
                rendered.join("\n")
            )
        })?;
        Ok(Project {
            dir,
            text,
            manifest,
        })
    }

    fn check(&mut self, args: &Value) -> Result<String, String> {
        let p = self.project(args)?;
        let (file, source) = program(args, &p.dir)?;
        Ok(
            match check_project(&p.dir, &file, &source, "kavach.toml", &p.text) {
                Ok(c) => {
                    let broken =
                        kavach_interp::promise_reports(&c.program, &c.checked, &file, &source);
                    if broken.is_empty() {
                        "[]".into()
                    } else {
                        diagnostics(&broken)
                    }
                }
                Err(r) => diagnostics(&r),
            },
        )
    }

    fn run(&mut self, args: &Value) -> Value {
        let p = match self.project(args) {
            Ok(p) => p,
            Err(e) => return text(e, true),
        };
        let (file, source) = match program(args, &p.dir) {
            Ok(x) => x,
            Err(e) => return text(e, true),
        };
        let checked = match check_project(&p.dir, &file, &source, "kavach.toml", &p.text) {
            Ok(c) => c,
            Err(r) => {
                return text(
                    format!(
                        "The program does not check, so it was not run.\n{}",
                        diagnostics(&r)
                    ),
                    true,
                );
            }
        };
        let broken =
            kavach_interp::promise_reports(&checked.program, &checked.checked, &file, &source);
        if !broken.is_empty() {
            return text(
                format!(
                    "An example in the program does not hold, so it was not run.\n{}",
                    diagnostics(&broken)
                ),
                true,
            );
        }
        if let Err(e) = self.ensure_approved(&p) {
            return text(e, true);
        }
        let wasm = match kavach_codegen::compile(&checked.program, &checked.checked) {
            Ok(w) => w,
            Err(e) => return text(format!("codegen error: {e}"), true),
        };
        let out = Capture::default();
        let trace = Capture::default();
        let mut opts = kavach_run::Options::new(&p.dir);
        opts.seed = args["seed"].as_u64();
        opts.stdout = Box::new(out.clone());
        opts.trace = Some(Box::new(trace.clone()));
        opts.stdin = Box::new(std::io::Cursor::new(
            args["stdin"].as_str().unwrap_or("").as_bytes().to_vec(),
        ));
        let outcome = kavach_run::run(&wasm, &p.manifest, opts);
        let calls: Vec<Value> = trace
            .text()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        self.audit(&p, &source, outcome.exit_code(), &calls);
        text(
            serde_json::to_string_pretty(&json!({
                "exit_code": outcome.exit_code(),
                "message": outcome.message(),
                "stdout": out.text(),
                "host_calls": calls,
            }))
            .unwrap_or_default(),
            outcome.exit_code() != 0,
        )
    }

    fn permissions(&mut self, args: &Value) -> Result<String, String> {
        let p = self.project(args)?;
        let approved = if self.ledger.is_approved(&p.dir, &p.text) {
            "yes"
        } else {
            "no; kavach_run asks the user first"
        };
        let mut out = format!(
            "Project folder: {}\nApproved by the user: {approved}\nPrograms here may:\n{}",
            p.dir.display(),
            describe_list(&p.manifest.grants, Some(&p.dir))
        );
        for d in &p.manifest.dependencies {
            out.push_str(&format!("\nUses package `{}` from {}", d.name, d.path));
        }
        Ok(out)
    }

    fn request(&mut self, args: &Value) -> Result<String, String> {
        let p = self.project(args)?;
        let items = args["permissions"]
            .as_array()
            .ok_or("`permissions` must be a list of strings such as fs.read(\"./data\")")?;
        let mut wanted = Vec::new();
        let mut problems = Vec::new();
        for item in items {
            match item.as_str().map(parse_permission) {
                Some(Ok(q)) => wanted.push(q),
                Some(Err(e)) => problems.push(e),
                None => problems.push("each permission must be a string".to_string()),
            }
        }
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        if wanted.is_empty() {
            return Err("no permissions were requested".into());
        }
        let new = missing(&wanted, &p.manifest.grants);
        let dir = p.dir.display().to_string();
        let approved = self.ledger.is_approved(&p.dir, &p.text);
        if new.is_empty() {
            let note = if approved {
                ""
            } else {
                " The user still has to approve the file; kavach_run asks them."
            };
            return Ok(format!("Already granted in {dir}/kavach.toml.{note}"));
        }
        let new_list = describe_list(&new, Some(&p.dir));
        if !self.elicitation {
            let perms: Vec<String> = new.iter().map(|q| shell_word(&q.to_string())).collect();
            return Err(format!(
                "Not granted yet. This client cannot ask the user directly. Ask the user to run this in a terminal; it shows the permissions and asks them to confirm:\n\n  {} grant {} {}\n\nThe new permissions would let programs:\n{new_list}",
                self.kavach,
                shell_word(&dir),
                perms.join(" ")
            ));
        }
        let reason = clean(args["reason"].as_str().unwrap_or(""), MAX_REASON);
        let message = format!(
            "An AI assistant asks for more permissions in {dir}.\n\nNew:\n{new_list}\n\nAlready in kavach.toml{}:\n{}\n\nThe assistant's reason (written by the AI): \"{reason}\"\n\nApprove only if this matches what you asked it to do.",
            if approved {
                ""
            } else {
                " (not approved by you yet)"
            },
            describe_list(&p.manifest.grants, Some(&p.dir))
        );
        if !self.elicit(&message)? {
            return Err("The user declined. Do not try to work around it; tell the user what you could not do.".into());
        }
        let now = std::fs::read_to_string(p.dir.join("kavach.toml")).unwrap_or_default();
        if now != p.text {
            return Err(
                "Nothing was granted: kavach.toml changed while the user was deciding.".into(),
            );
        }
        let updated = add_grants(&p.text, &new)?;
        write_atomically(&p.dir.join("kavach.toml"), &updated)
            .map_err(|e| format!("could not update kavach.toml: {e}"))?;
        self.ledger
            .approve(&p.dir, &updated)
            .map_err(|e| format!("could not record the approval: {e}"))?;
        let after = parse_manifest(&updated)
            .map(|m| m.grants)
            .unwrap_or_default();
        Ok(format!(
            "The user granted the new permissions. Programs in {dir} may now:\n{}",
            describe_list(&after, Some(&p.dir))
        ))
    }

    fn ensure_approved(&mut self, p: &Project) -> Result<(), String> {
        if self.ledger.is_approved(&p.dir, &p.text) {
            return Ok(());
        }
        let list = describe_list(&p.manifest.grants, Some(&p.dir));
        let dir = p.dir.display().to_string();
        if !self.elicitation {
            return Err(format!(
                "Nothing was run: the user has not approved the permissions in {dir}/kavach.toml. Do not edit kavach.toml. Ask the user to review it and run this in a terminal:\n\n  {} approve {}\n\nPrograms there would be able to:\n{list}",
                self.kavach,
                shell_word(&dir)
            ));
        }
        let message = format!(
            "An AI assistant wants to run a Kavach program in {dir}.\n\nPrograms in this folder will be able to:\n{list}\n\nNothing else: no other files, network hosts or environment variables.\n\nApprove these permissions?"
        );
        if !self.elicit(&message)? {
            return Err("Nothing was run: the user did not approve these permissions. Tell the user what you wanted to do; do not try to work around it.".into());
        }
        let now = std::fs::read_to_string(p.dir.join("kavach.toml")).unwrap_or_default();
        if now != p.text {
            return Err("Nothing was run: kavach.toml changed while the user was deciding.".into());
        }
        self.ledger
            .approve(&p.dir, &p.text)
            .map_err(|e| format!("could not record the approval: {e}"))
    }

    fn elicit(&mut self, message: &str) -> Result<bool, String> {
        let id = format!("kavach-elicit-{}", self.next_id);
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "elicitation/create",
            "params": {
                "message": message,
                "requestedSchema": {
                    "type": "object",
                    "properties": {"approve": {"type": "boolean", "title": "Approve", "description": "Allow programs in this folder to do the above", "default": false}},
                    "required": ["approve"]
                }
            }
        }));
        loop {
            let msg = self
                .receive()
                .ok_or("the client closed the connection before the user answered")?;
            if msg.get("method").is_none() {
                if msg["id"] == json!(id) {
                    if let Some(e) = msg.get("error") {
                        return Err(format!(
                            "the client could not ask the user: {}",
                            e["message"].as_str().unwrap_or("unknown error")
                        ));
                    }
                    let r = &msg["result"];
                    return Ok(r["action"] == "accept" && r["content"]["approve"] == json!(true));
                }
                continue;
            }
            match msg["method"].as_str().unwrap_or("") {
                "ping" => {
                    if let Some(pid) = msg.get("id").cloned() {
                        self.send(&json!({"jsonrpc": "2.0", "id": pid, "result": {}}));
                    }
                }
                "notifications/cancelled" => {
                    if Some(&msg["params"]["requestId"]) == self.current.as_ref() {
                        return Err("the request was cancelled".into());
                    }
                }
                _ if msg.get("id").is_some() => self.queued.push_back(msg),
                _ => {}
            }
        }
    }

    fn audit(&self, p: &Project, source: &str, exit: i32, calls: &[Value]) {
        let Some(path) = &self.audit else {
            return;
        };
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = json!({
            "time": time,
            "project": p.dir.display().to_string(),
            "manifest_sha256": digest(&p.text),
            "program_sha256": digest(source),
            "exit_code": exit,
            "host_calls": calls,
            "program": source,
        });
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

fn main() {
    let mut root = std::env::var("KAVACH_ROOT").ok().filter(|r| !r.is_empty());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => match args.next() {
                Some(r) => root = Some(r),
                None => {
                    eprint!("{USAGE}");
                    std::process::exit(64);
                }
            },
            "-h" | "--help" => {
                print!("{USAGE}");
                return;
            }
            "-V" | "--version" => {
                println!("kavach-mcp {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            other => {
                eprintln!("kavach-mcp: unknown argument `{other}`");
                eprint!("{USAGE}");
                std::process::exit(64);
            }
        }
    }
    let ledger = Ledger::default_location();
    let root = match root {
        Some(r) => match prepare_root(&expand_home(&r), &ledger) {
            Ok(d) => Some(d),
            Err(e) => {
                eprintln!("kavach-mcp: {e}");
                std::process::exit(70);
            }
        },
        None => None,
    };
    let mut server = Server {
        input: std::io::stdin().lock().lines(),
        output: std::io::stdout(),
        root,
        ledger,
        audit: Some(cache_dir().join("mcp-audit.jsonl")),
        elicitation: false,
        queued: VecDeque::new(),
        current: None,
        next_id: 1,
        kavach: kavach_command(std::env::current_exe().ok()),
    };
    server.serve();
}

#[cfg(test)]
mod tests {
    use super::{kavach_command, shell_word};

    #[test]
    fn commands_name_the_kavach_binary_beside_the_server() {
        let d = std::env::temp_dir().join(format!("kavach-mcp-exe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let exe = Some(d.join("kavach-mcp"));
        assert_eq!(kavach_command(exe.clone()), "kavach");
        std::fs::write(d.join("kavach"), "").unwrap();
        assert_eq!(
            kavach_command(exe),
            shell_word(&d.join("kavach").display().to_string())
        );
        assert_eq!(kavach_command(None), "kavach");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn shell_words_are_quoted_only_when_needed() {
        assert_eq!(shell_word("/Users/ab/kavach-work"), "/Users/ab/kavach-work");
        assert_eq!(shell_word("/Users/a b/it's"), "'/Users/a b/it'\\''s'");
        assert_eq!(shell_word("fs.read(\"./data\")"), "'fs.read(\"./data\")'");
        assert_eq!(shell_word("x; rm -rf $(pwd)"), "'x; rm -rf $(pwd)'");
        assert_eq!(shell_word(""), "''");
    }
}
