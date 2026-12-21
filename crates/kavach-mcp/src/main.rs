use kavach_check::project::check_project;
use kavach_check::{check_file, explain::explain, parse_manifest};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PROTOCOL: &str = "2025-06-18";
const MAX_SOURCE: usize = 256 * 1024;
const MAX_OUTPUT: usize = 64 * 1024;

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
    let project = json!({"type": "string", "description": "Path of a Kavach project directory (it holds kavach.toml)."});
    let file = json!({"type": "string", "description": "Program file inside the project, default main.kv."});
    json!([
        {"name": "kavach_check", "description": "Type- and permission-check a Kavach program against its project's kavach.toml and kavach.lock. Returns diagnostics as JSON objects; an empty list means it checks.",
         "inputSchema": {"type": "object", "properties": {"project": project, "file": file}, "required": ["project"]}},
        {"name": "kavach_check_source", "description": "Check Kavach source text against manifest text without touching disk. Use it to iterate before writing a file.",
         "inputSchema": {"type": "object", "properties": {"source": {"type": "string"}, "manifest": {"type": "string", "description": "kavach.toml text"}}, "required": ["source", "manifest"]}},
        {"name": "kavach_permissions", "description": "List the permissions a project's kavach.toml grants and its locked dependencies. The server never changes kavach.toml: only a human can grant permissions.",
         "inputSchema": {"type": "object", "properties": {"project": project}, "required": ["project"]}},
        {"name": "kavach_run", "description": "Compile and run a Kavach program in its project directory under exactly the permissions kavach.toml grants. Returns exit code, stdout, and a trace of every permissioned host call.",
         "inputSchema": {"type": "object", "properties": {"project": project, "file": file, "stdin": {"type": "string"}, "seed": {"type": "integer"}}, "required": ["project"]}},
        {"name": "kavach_explain", "description": "Explain a Kavach diagnostic code such as E0307.",
         "inputSchema": {"type": "object", "properties": {"code": {"type": "string"}}, "required": ["code"]}}
    ])
}

fn text(s: impl Into<String>, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": s.into()}], "isError": is_error})
}

fn project_paths(args: &Value) -> Result<(PathBuf, String), String> {
    let dir = args["project"].as_str().ok_or("`project` is required")?;
    let dir = PathBuf::from(dir);
    if !dir.join("kavach.toml").is_file() {
        return Err(format!("{} has no kavach.toml", dir.display()));
    }
    let file = args["file"].as_str().unwrap_or("main.kv").to_string();
    if file.contains("..") || Path::new(&file).is_absolute() {
        return Err("`file` must be a relative path inside the project".into());
    }
    Ok((dir, file))
}

struct Loaded {
    dir: PathBuf,
    file: String,
    source: String,
    manifest_text: String,
}

fn load(args: &Value) -> Result<Loaded, String> {
    let (dir, file) = project_paths(args)?;
    let source =
        std::fs::read_to_string(dir.join(&file)).map_err(|e| format!("cannot read {file}: {e}"))?;
    let manifest_text = std::fs::read_to_string(dir.join("kavach.toml"))
        .map_err(|e| format!("cannot read kavach.toml: {e}"))?;
    Ok(Loaded {
        dir,
        file,
        source,
        manifest_text,
    })
}

fn diagnostics_json(reports: &[kavach_check::Report]) -> String {
    let items: Vec<Value> = reports
        .iter()
        .map(|r| serde_json::from_str(&r.to_json()).unwrap_or(Value::Null))
        .collect();
    serde_json::to_string_pretty(&items).unwrap_or_default()
}

fn call(name: &str, args: &Value) -> Value {
    match name {
        "kavach_check" => match load(args) {
            Err(e) => text(e, true),
            Ok(l) => match check_project(&l.dir, &l.file, &l.source, "kavach.toml", &l.manifest_text) {
                Ok(_) => text("[]", false),
                Err(r) => text(diagnostics_json(&r), false),
            },
        },
        "kavach_check_source" => {
            let (Some(src), Some(man)) = (args["source"].as_str(), args["manifest"].as_str()) else {
                return text("`source` and `manifest` are required", true);
            };
            if src.len() > MAX_SOURCE {
                return text("source is too large", true);
            }
            text(diagnostics_json(&check_file("main.kv", src, "kavach.toml", Some(man))), false)
        }
        "kavach_permissions" => match load(&json!({"project": args["project"], "file": "kavach.toml"})) {
            Err(e) => text(e, true),
            Ok(l) => match parse_manifest(&l.manifest_text) {
                Err(_) => text("kavach.toml is invalid; run kavach_check", true),
                Ok(m) => text(
                    serde_json::to_string_pretty(&json!({
                        "package": m.name,
                        "granted": m.grants.iter().map(|g| g.to_string()).collect::<Vec<_>>(),
                        "dependencies": m.dependencies.iter().map(|d| json!({"name": d.name, "path": d.path})).collect::<Vec<_>>(),
                    }))
                    .unwrap_or_default(),
                    false,
                ),
            },
        },
        "kavach_run" => run(args),
        "kavach_explain" => {
            let code = args["code"].as_str().unwrap_or("");
            match explain(code) {
                Some(t) => text(t, false),
                None => text(format!("unknown code `{code}`"), true),
            }
        }
        other => text(format!("unknown tool `{other}`"), true),
    }
}

fn run(args: &Value) -> Value {
    let l = match load(args) {
        Ok(l) => l,
        Err(e) => return text(e, true),
    };
    let manifest = match parse_manifest(&l.manifest_text) {
        Ok(m) => m,
        Err(_) => return text("kavach.toml is invalid; run kavach_check", true),
    };
    let project = match check_project(&l.dir, &l.file, &l.source, "kavach.toml", &l.manifest_text) {
        Ok(p) => p,
        Err(r) => {
            return text(
                format!("the program does not check:\n{}", diagnostics_json(&r)),
                true,
            );
        }
    };
    let wasm = match kavach_codegen::compile(&project.program, &project.checked) {
        Ok(w) => w,
        Err(e) => return text(format!("codegen error: {e}"), true),
    };
    let out = Capture::default();
    let trace = Capture::default();
    let mut opts = kavach_run::Options::new(&l.dir);
    opts.seed = args["seed"].as_u64();
    opts.stdout = Box::new(out.clone());
    opts.trace = Some(Box::new(trace.clone()));
    opts.stdin = Box::new(std::io::Cursor::new(
        args["stdin"].as_str().unwrap_or("").as_bytes().to_vec(),
    ));
    let outcome = kavach_run::run(&wasm, &manifest, opts);
    let calls: Vec<Value> = trace
        .text()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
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

fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg["method"].as_str().unwrap_or("");
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "kavach-mcp", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Kavach programs declare permissions in their types. Use kavach_check until it returns [], then kavach_run. You cannot grant permissions: if a program needs more, tell the human which kavach.toml lines to add."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or("");
            let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
            Ok(call(name, &args))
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

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}),
            ),
        };
        if let Some(r) = reply {
            let _ = writeln!(stdout, "{r}");
            let _ = stdout.flush();
        }
    }
}
