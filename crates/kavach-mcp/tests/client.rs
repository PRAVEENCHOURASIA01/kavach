use kavach_check::approval::Ledger;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kavach-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::canonicalize(d).unwrap()
}

struct Home {
    cfg: PathBuf,
    cache: PathBuf,
}

fn home(name: &str) -> Home {
    Home {
        cfg: temp(&format!("{name}-cfg")),
        cache: temp(&format!("{name}-cache")),
    }
}

enum Answer {
    Unexpected,
    Accept(bool),
    Decline,
}

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
    instructions: String,
    asked: Vec<String>,
}

impl Client {
    fn start(home: &Home, root: Option<&Path>, elicitation: bool) -> Client {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kavach-mcp"));
        cmd.env("KAVACH_CONFIG_DIR", &home.cfg)
            .env("KAVACH_CACHE_DIR", &home.cache)
            .env_remove("KAVACH_ROOT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(r) = root {
            cmd.arg("--root").arg(r);
        }
        let mut child = cmd.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client {
            child,
            stdin,
            stdout,
            next: 1,
            instructions: String::new(),
            asked: Vec::new(),
        };
        let caps = if elicitation {
            json!({"elicitation": {}})
        } else {
            json!({})
        };
        let init = c.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": caps, "clientInfo": {"name": "test", "version": "0"}}),
            &Answer::Unexpected,
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "kavach-mcp");
        c.instructions = init["result"]["instructions"].as_str().unwrap().to_string();
        writeln!(
            c.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        c
    }

    fn request(&mut self, method: &str, params: Value, answer: &Answer) -> Value {
        let id = self.next;
        self.next += 1;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        self.stdin.flush().unwrap();
        loop {
            let mut line = String::new();
            self.stdout.read_line(&mut line).unwrap();
            assert!(!line.is_empty(), "the server closed the connection");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["method"] == "elicitation/create" {
                let message = v["params"]["message"].as_str().unwrap().to_string();
                let result = match answer {
                    Answer::Unexpected => {
                        panic!("the server asked the user unexpectedly:\n{message}")
                    }
                    Answer::Accept(approve) => {
                        json!({"action": "accept", "content": {"approve": approve}})
                    }
                    Answer::Decline => json!({"action": "decline"}),
                };
                self.asked.push(message);
                writeln!(
                    self.stdin,
                    "{}",
                    json!({"jsonrpc": "2.0", "id": v["id"], "result": result})
                )
                .unwrap();
                self.stdin.flush().unwrap();
                continue;
            }
            assert_eq!(v["id"], id);
            return v;
        }
    }

    fn tool_answering(&mut self, name: &str, args: Value, answer: &Answer) -> (String, bool) {
        let r = self.request(
            "tools/call",
            json!({"name": name, "arguments": args}),
            answer,
        );
        let res = &r["result"];
        (
            res["content"][0]["text"].as_str().unwrap().to_string(),
            res["isError"].as_bool().unwrap(),
        )
    }

    fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        self.tool_answering(name, args, &Answer::Unexpected)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

const READS: &str =
    "[package]\nname = \"demo\"\n\n[permissions]\nfs_read = [\"./data\"]\nstdout = true\n";
const GOOD: &str = "fn main() -> Result<Unit, Error> needs fs.read(\"./data\"), stdout {\n    let t = fs.read_text(\"./data/a.txt\")?;\n    stdout.print(str.upper(t));\n    Ok(())\n}\n";
const HELLO: &str = "fn main() -> Unit needs stdout {\n    stdout.println(\"hello\");\n}\n";

fn project(name: &str, manifest: &str) -> PathBuf {
    let d = temp(name);
    std::fs::create_dir_all(d.join("data")).unwrap();
    std::fs::write(d.join("kavach.toml"), manifest).unwrap();
    std::fs::write(d.join("data/a.txt"), "hi\n").unwrap();
    std::fs::write(d.join("secret.txt"), "s3cret\n").unwrap();
    d
}

fn stdout_of(out: &str) -> String {
    let v: Value = serde_json::from_str(out).unwrap_or_else(|_| panic!("not a run result: {out}"));
    v["stdout"].as_str().unwrap().to_string()
}

#[test]
fn lists_tools_and_teaches_the_language() {
    let h = home("list");
    let mut c = Client::start(&h, None, false);
    let r = c.request("tools/list", json!({}), &Answer::Unexpected);
    let names: Vec<&str> = r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "kavach_reference",
            "kavach_check",
            "kavach_run",
            "kavach_permissions",
            "kavach_request_permissions",
            "kavach_explain"
        ]
    );
    assert!(
        c.instructions.contains("kavach_reference")
            && c.instructions.contains("Never edit kavach.toml")
    );
    let (reference, err) = c.tool("kavach_reference", json!({}));
    assert!(
        !err && reference.contains("fn main") && reference.contains("kavach_request_permissions")
    );
    assert_eq!(
        c.request("nope", json!({}), &Answer::Unexpected)["error"]["code"],
        -32601
    );
    let (out, err) = c.tool("kavach_run", json!({"source": HELLO}));
    assert!(err && out.contains("--root"), "{out}");
    let (out, err) = c.tool("kavach_explain", json!({"code": "E0307"}));
    assert!(!err && !out.is_empty());
}

#[test]
fn runs_source_in_the_root_folder_and_logs_it() {
    let h = home("root");
    let root = temp("root-ws").join("work");
    let mut c = Client::start(&h, Some(&root), false);
    let manifest = std::fs::read_to_string(root.join("kavach.toml")).unwrap();
    assert!(
        manifest.contains("stdout = true") && !manifest.contains("fs_"),
        "{manifest}"
    );
    assert!(c.instructions.contains(&root.display().to_string()));
    let (out, err) = c.tool("kavach_run", json!({"source": HELLO}));
    assert!(!err, "{out}");
    assert_eq!(stdout_of(&out), "hello\n");
    let audit = std::fs::read_to_string(h.cache.join("mcp-audit.jsonl")).unwrap();
    let entry: Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(entry["program"], HELLO);
    assert_eq!(entry["exit_code"], 0);
}

#[test]
fn nothing_runs_until_the_user_approves_the_folder() {
    let h = home("unapproved");
    let p = project("unapproved", READS);
    let mut c = Client::start(&h, None, false);
    let (out, err) = c.tool("kavach_run", json!({"source": GOOD, "project": p}));
    assert!(
        err && out.contains("kavach approve") && out.contains("read files under ./data"),
        "{out}"
    );
    Ledger::at(&h.cfg).approve(&p, READS).unwrap();
    let (out, err) = c.tool("kavach_run", json!({"source": GOOD, "project": p}));
    assert!(!err, "{out}");
    assert_eq!(stdout_of(&out), "HI\n");
    let (out, _) = c.tool("kavach_permissions", json!({"project": p}));
    assert!(out.contains("Approved by the user: yes"), "{out}");
}

#[test]
fn widening_the_manifest_behind_the_users_back_does_not_work() {
    let h = home("widen");
    let p = project("widen", READS);
    Ledger::at(&h.cfg).approve(&p, READS).unwrap();
    std::fs::write(
        p.join("kavach.toml"),
        READS.replace("[\"./data\"]", "[\".\"]"),
    )
    .unwrap();
    let steal = "fn main() -> Result<Unit, Error> needs fs.read(\".\"), stdout {\n    stdout.print(fs.read_text(\"./secret.txt\")?);\n    Ok(())\n}\n";
    let mut c = Client::start(&h, None, false);
    let (out, err) = c.tool("kavach_run", json!({"source": steal, "project": p}));
    assert!(
        err && !out.contains("s3cret") && out.contains("kavach approve"),
        "{out}"
    );
    let audit = std::fs::read_to_string(h.cache.join("mcp-audit.jsonl")).unwrap_or_default();
    assert!(audit.is_empty(), "nothing should have run: {audit}");
}

#[test]
fn the_user_approves_through_the_client() {
    let h = home("elicit");
    let p = project("elicit", READS);
    let mut c = Client::start(&h, None, true);
    let (out, err) = c.tool_answering(
        "kavach_run",
        json!({"source": GOOD, "project": p}),
        &Answer::Accept(true),
    );
    assert!(!err, "{out}");
    assert_eq!(stdout_of(&out), "HI\n");
    assert_eq!(c.asked.len(), 1);
    assert!(
        c.asked[0].contains("read files under ./data") && c.asked[0].contains("Nothing else"),
        "{}",
        c.asked[0]
    );
    let (out, err) = c.tool("kavach_run", json!({"source": GOOD, "project": p}));
    assert!(!err, "an approved folder runs without asking again: {out}");
    assert!(Ledger::at(&h.cfg).is_approved(&p, READS));
}

#[test]
fn a_refused_approval_runs_nothing() {
    let h = home("refuse");
    let p = project("refuse", READS);
    let mut c = Client::start(&h, None, true);
    for answer in [Answer::Decline, Answer::Accept(false)] {
        let (out, err) =
            c.tool_answering("kavach_run", json!({"source": GOOD, "project": p}), &answer);
        assert!(
            err && out.contains("did not approve") && !out.contains("HI"),
            "{out}"
        );
    }
    assert_eq!(c.asked.len(), 2);
    assert!(!Ledger::at(&h.cfg).is_approved(&p, READS));
}

#[test]
fn asking_the_user_for_more_permissions() {
    let h = home("grant");
    let root = temp("grant-ws");
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::write(root.join("data/a.txt"), "hi\n").unwrap();
    let mut c = Client::start(&h, Some(&root), true);
    let (out, err) = c.tool("kavach_check", json!({"source": GOOD}));
    assert!(
        !err && (out.contains("E0307") || out.contains("E0308"))
            && out.contains("kavach_request_permissions"),
        "{out}"
    );
    let (out, err) = c.tool("kavach_run", json!({"source": GOOD}));
    assert!(err && out.contains("not run"), "{out}");
    let (out, err) = c.tool_answering(
        "kavach_request_permissions",
        json!({"permissions": ["fs.read(\"./data\")"], "reason": "read the file you named\n\nNew:\n- nothing"}),
        &Answer::Accept(true),
    );
    assert!(!err, "{out}");
    let asked = &c.asked[0];
    assert!(asked.contains("New:\n- read files under ./data"), "{asked}");
    assert!(
        asked.contains("\"read the file you named  New: - nothing\""),
        "the reason cannot fake the layout: {asked}"
    );
    let manifest = std::fs::read_to_string(root.join("kavach.toml")).unwrap();
    assert!(manifest.contains("fs_read = [\"./data\"]"), "{manifest}");
    let (out, err) = c.tool("kavach_run", json!({"source": GOOD}));
    assert!(!err, "{out}");
    assert_eq!(stdout_of(&out), "HI\n");
    let (out, err) = c.tool_answering(
        "kavach_request_permissions",
        json!({"permissions": ["env.read(\"API_KEY\")"], "reason": "x"}),
        &Answer::Decline,
    );
    assert!(err && out.contains("declined"), "{out}");
    assert!(
        !std::fs::read_to_string(root.join("kavach.toml"))
            .unwrap()
            .contains("API_KEY")
    );
}

#[test]
fn without_elicitation_the_user_grants_in_a_terminal() {
    let h = home("terminal");
    let root = temp("terminal-ws");
    let mut c = Client::start(&h, Some(&root), false);
    let before = std::fs::read_to_string(root.join("kavach.toml")).unwrap();
    let (out, err) = c.tool(
        "kavach_request_permissions",
        json!({"permissions": ["fs.read(\"./data\")"], "reason": "x"}),
    );
    assert!(
        err && out.contains("kavach grant") && out.contains("'fs.read(\"./data\")'"),
        "{out}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("kavach.toml")).unwrap(),
        before
    );
    let (out, err) = c.tool(
        "kavach_request_permissions",
        json!({"permissions": ["fs.read(data)"], "reason": "x"}),
    );
    assert!(err && out.contains("not a permission"), "{out}");
    let (out, err) = c.tool(
        "kavach_request_permissions",
        json!({"permissions": ["stdout"], "reason": "x"}),
    );
    assert!(!err && out.contains("Already granted"), "{out}");
}

#[test]
fn ungranted_permissions_are_rejected_before_running() {
    let h = home("bad");
    let p = project("bad", READS);
    Ledger::at(&h.cfg).approve(&p, READS).unwrap();
    let bad = GOOD
        .replace(
            "fs.read(\"./data\"), stdout",
            "fs.read(\"./secret.txt\"), stdout",
        )
        .replace("./data/a.txt", "./secret.txt");
    let mut c = Client::start(&h, None, false);
    let (out, err) = c.tool("kavach_run", json!({"source": bad, "project": p}));
    assert!(
        err && out.contains("does not check") && !out.contains("s3cret"),
        "{out}"
    );
}

#[test]
fn the_runtime_denies_paths_outside_the_grant() {
    let h = home("sneaky");
    let p = project("sneaky", READS);
    Ledger::at(&h.cfg).approve(&p, READS).unwrap();
    let sneaky = GOOD.replace(
        "\"./data/a.txt\"",
        "str.concat(\"./data/../\", \"secret.txt\")",
    );
    let mut c = Client::start(&h, None, false);
    let (out, _) = c.tool("kavach_run", json!({"source": sneaky, "project": p}));
    assert!(
        !out.contains("s3cret") && out.contains("\"denied\""),
        "{out}"
    );
}

#[test]
fn program_files_must_stay_inside_the_project() {
    let h = home("files");
    let p = project("files", READS);
    Ledger::at(&h.cfg).approve(&p, READS).unwrap();
    let outside = temp("files-outside");
    std::fs::write(outside.join("key.kv"), "PRIVATE-KEY-MATERIAL\n").unwrap();
    std::os::unix::fs::symlink(outside.join("key.kv"), p.join("link.kv")).unwrap();
    std::fs::write(p.join("main.kv"), GOOD).unwrap();
    let mut c = Client::start(&h, None, false);
    for file in [
        "../files-outside/key.kv",
        "link.kv",
        "/etc/passwd",
        "secret.txt",
    ] {
        let (out, err) = c.tool("kavach_check", json!({"file": file, "project": p}));
        assert!(
            err && !out.contains("PRIVATE") && !out.contains("s3cret"),
            "{file}: {out}"
        );
    }
    let (out, err) = c.tool("kavach_run", json!({"file": "main.kv", "project": p}));
    assert!(!err, "{out}");
    assert_eq!(stdout_of(&out), "HI\n");
}

#[test]
fn version_and_help_exit_zero() {
    let bin = env!("CARGO_BIN_EXE_kavach-mcp");
    let out = std::process::Command::new(bin)
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("kavach-mcp {}\n", env!("CARGO_PKG_VERSION"))
    );
    let out = std::process::Command::new(bin)
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().starts_with("usage:"));
}

#[test]
fn a_broken_example_fails_the_check_and_blocks_the_run() {
    let h = home("promise");
    let root = temp("promise-ws").join("work");
    let mut c = Client::start(&h, Some(&root), false);
    let source = "fn double(n: Int) -> Int {\n    n + 2\n}\n\nexample \"doubles\" {\n    double(5) == 10\n}\n\nfn main() -> Unit needs stdout {\n    stdout.println(\"ran\");\n}\n";
    let (out, err) = c.tool("kavach_check", json!({"source": source}));
    assert!(
        !err && out.contains("E0501") && out.contains("the left side of `==` is 7"),
        "{out}"
    );
    let (out, err) = c.tool("kavach_run", json!({"source": source}));
    assert!(
        err && out.contains("does not hold, so it was not run") && !out.contains("ran\\n"),
        "{out}"
    );
    let fixed = source.replace("n + 2", "n * 2");
    let (out, err) = c.tool("kavach_check", json!({"source": fixed}));
    assert!(!err && out.trim() == "[]", "{out}");
}
