use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn start() -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kavach-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client {
            child,
            stdin,
            stdout,
            next: 1,
        };
        let init = c.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        assert_eq!(init["result"]["serverInfo"]["name"], "kavach-mcp");
        writeln!(
            c.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        c
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], id);
        v
    }

    fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        let r = self.request("tools/call", json!({"name": name, "arguments": args}));
        let res = &r["result"];
        (
            res["content"][0]["text"].as_str().unwrap().to_string(),
            res["isError"].as_bool().unwrap(),
        )
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn project(name: &str, main: &str) -> String {
    let d = std::env::temp_dir().join(format!("kavach-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("data")).unwrap();
    std::fs::write(
        d.join("kavach.toml"),
        "[package]\nname = \"demo\"\n\n[permissions]\nfs_read = [\"./data\"]\nstdout = true\n",
    )
    .unwrap();
    std::fs::write(d.join("data/a.txt"), "hi\n").unwrap();
    std::fs::write(d.join("secret.txt"), "s3cret\n").unwrap();
    std::fs::write(d.join("main.kv"), main).unwrap();
    d.display().to_string()
}

const GOOD: &str = "fn main() -> Result<Unit, Error> needs fs.read(\"./data\"), stdout {\n    let t = fs.read_text(\"./data/a.txt\")?;\n    stdout.print(str.upper(t));\n    Ok(())\n}\n";

#[test]
fn lists_tools_and_unknown_methods_error() {
    let mut c = Client::start();
    let r = c.request("tools/list", json!({}));
    let names: Vec<&str> = r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "kavach_check",
            "kavach_check_source",
            "kavach_permissions",
            "kavach_run",
            "kavach_explain"
        ]
    );
    assert_eq!(c.request("nope", json!({}))["error"]["code"], -32601);
}

#[test]
fn checks_and_runs_a_good_program() {
    let mut c = Client::start();
    let p = project("good", GOOD);
    assert_eq!(
        c.tool("kavach_check", json!({"project": p})),
        ("[]".to_string(), false)
    );
    let (out, err) = c.tool("kavach_run", json!({"project": p}));
    assert!(!err, "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["stdout"], "HI\n");
    assert_eq!(v["host_calls"][0]["result"], "ok");
}

#[test]
fn ungranted_permissions_are_rejected_before_running() {
    let mut c = Client::start();
    let bad = GOOD
        .replace(
            "fs.read(\"./data\"), stdout",
            "fs.read(\"./secret.txt\"), stdout",
        )
        .replace("./data/a.txt", "./secret.txt");
    let p = project("bad", &bad);
    let (out, err) = c.tool("kavach_check", json!({"project": p}));
    assert!(
        !err && (out.contains("E0307") || out.contains("E0308")),
        "{out}"
    );
    let (out, err) = c.tool("kavach_run", json!({"project": p}));
    assert!(
        err && out.contains("does not check") && !out.contains("s3cret"),
        "{out}"
    );
}

#[test]
fn runtime_denies_paths_outside_the_grant() {
    let mut c = Client::start();
    let sneaky = GOOD.replace(
        "\"./data/a.txt\"",
        "str.concat(\"./data/../\", \"secret.txt\")",
    );
    let p = project("sneaky", &sneaky);
    let (out, _) = c.tool("kavach_run", json!({"project": p}));
    assert!(!out.contains("s3cret"), "{out}");
    assert!(out.contains("\"denied\""), "{out}");
}

#[test]
fn check_source_permissions_and_explain() {
    let mut c = Client::start();
    let (out, err) = c.tool("kavach_check_source", json!({"source": GOOD, "manifest": "[package]\nname = \"x\"\n\n[permissions]\nstdout = true\n"}));
    assert!(!err && out.contains("fs.read"), "{out}");
    let p = project("perm", GOOD);
    let (out, _) = c.tool("kavach_permissions", json!({"project": p}));
    assert!(
        out.contains("fs.read(\\\"./data\\\")") || out.contains("fs.read(\"./data\")"),
        "{out}"
    );
    let (out, err) = c.tool("kavach_explain", json!({"code": "E0307"}));
    assert!(!err && !out.is_empty());
    let (_, err) = c.tool("kavach_run", json!({"project": p, "file": "../x.kv"}));
    assert!(err);
}
