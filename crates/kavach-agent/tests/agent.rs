use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

const SANDBOX: &str = "/usr/bin/sandbox-exec";
const PROFILE: &str = r#"(version 1)
(allow default)
(deny network-outbound (with send-signal SIGKILL))
(allow network-outbound (remote ip "localhost:*"))
"#;

const MANIFEST: &str =
    "[package]\nname = \"agent-test\"\n\n[permissions]\nfs_read = [\"./data\"]\nstdout = true\n";

const GOOD: &str = "```kavach\nfn main() -> Result<Unit, Error> needs fs.read(\"./data\"), stdout {\n    let text = fs.read_text(\"./data/input.txt\")?;\n    stdout.println(int.to_str(list.len(str.lines(text))));\n    Ok(())\n}\n```";

const BAD: &str = "```kavach\nfn main() -> Unit needs stdout {\n    stdout.println(int.to_str(1 + 2 * 3));\n}\n```";

struct FakeOllama {
    port: u16,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl FakeOllama {
    fn start(script: Vec<String>) -> FakeOllama {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            let mut script = script.into_iter();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                seen.lock()
                    .unwrap()
                    .push(serde_json::from_slice(&body).unwrap());
                let (status, reply) = match script.next() {
                    Some(content) => (
                        "200 OK",
                        json!({
                            "model": "fake",
                            "message": {"role": "assistant", "content": content},
                            "done": true,
                            "prompt_eval_count": 100,
                            "eval_count": 20,
                        }),
                    ),
                    None => (
                        "500 Internal Server Error",
                        json!({"error": "script exhausted"}),
                    ),
                };
                let text = reply.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
                    text.len()
                );
            }
        });
        FakeOllama { port, requests }
    }

    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}

struct Project {
    root: PathBuf,
}

impl Project {
    fn new(name: &str) -> Project {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("agent")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data/input.txt"), "a\nb\nc\n").unwrap();
        std::fs::write(root.join("kavach.toml"), MANIFEST).unwrap();
        std::fs::write(
            root.join("task.md"),
            "Print the number of lines in ./data/input.txt.\n",
        )
        .unwrap();
        Project { root }
    }

    fn runs(&self) -> PathBuf {
        self.root.join("runs")
    }

    fn run_dir(&self) -> PathBuf {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(self.runs())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(dirs.len(), 1, "{dirs:?}");
        dirs.pop().unwrap()
    }

    fn solve(&self, host: &str, extra: &[&str]) -> Output {
        let bin = env!("CARGO_BIN_EXE_kavach-agent");
        let mut cmd = if Path::new(SANDBOX).exists() {
            let mut c = Command::new(SANDBOX);
            c.args(["-p", PROFILE, bin]);
            c
        } else {
            Command::new(bin)
        };
        cmd.env("OLLAMA_HOST", host)
            .env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .args(["solve", "--model", "ollama:fake", "--task"])
            .arg(self.root.join("task.md"))
            .arg("--manifest")
            .arg(self.root.join("kavach.toml"))
            .arg("--runs-dir")
            .arg(self.runs())
            .args(extra);
        let out = cmd.output().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(
                out.status.signal(),
                None,
                "kavach-agent was killed by the network sandbox: it tried to contact something other than localhost\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        out
    }

    fn manifest_unchanged(&self) -> bool {
        std::fs::read_to_string(self.root.join("kavach.toml")).unwrap() == MANIFEST
    }
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn last_user_message(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    messages.last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string()
}

#[cfg(target_os = "macos")]
#[test]
fn the_network_sandbox_really_kills_non_local_contact() {
    use std::os::unix::process::ExitStatusExt;
    let out = Command::new(SANDBOX)
        .args([
            "-p",
            PROFILE,
            "/usr/bin/curl",
            "-s",
            "-m",
            "3",
            "http://192.0.2.1/",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.signal(), Some(9), "{:?}", out.status);
}

#[test]
fn retries_with_check_diagnostics_until_the_program_passes() {
    let p = Project::new("retry");
    let ollama = FakeOllama::start(vec![BAD.into(), GOOD.into()]);
    let out = p.solve(
        &ollama.host(),
        &["--out", p.root.join("main.kv").to_str().unwrap()],
    );
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(text(&out).contains("solved in 2 attempts"));

    let requests = ollama.requests();
    assert_eq!(requests.len(), 2);
    let first = &requests[0];
    assert_eq!(first["model"], "fake");
    assert_eq!(first["stream"], false);
    let system = first["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("# Kavach in brief"));
    assert!(system.contains("```permission-request"));
    let task = first["messages"][1]["content"].as_str().unwrap();
    assert!(task.contains("Print the number of lines"));
    assert!(task.contains("fs_read = [\"./data\"]"));
    let feedback = last_user_message(&requests[1]);
    assert!(
        feedback.contains("`kavach check --json` rejected"),
        "{feedback}"
    );
    assert!(feedback.contains("\"code\":\"E0102\""), "{feedback}");
    assert_eq!(requests[1]["messages"][2]["content"], BAD);

    let run = p.run_dir();
    for f in [
        "request.json",
        "response.json",
        "reply.md",
        "main.kv",
        "diagnostics.json",
    ] {
        assert!(run.join("attempt-01").join(f).exists(), "{f}");
        assert!(run.join("attempt-02").join(f).exists(), "{f}");
    }
    let diags: Value = serde_json::from_str(
        &std::fs::read_to_string(run.join("attempt-01/diagnostics.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(diags[0]["code"], "E0102");
    let summary: Value =
        serde_json::from_str(&std::fs::read_to_string(run.join("run.json")).unwrap()).unwrap();
    assert_eq!(summary["outcome"], "solved");
    assert_eq!(summary["manifest_unchanged"], true);
    assert_eq!(summary["attempts"][0]["result"], "rejected");
    assert_eq!(summary["attempts"][1]["result"], "accepted");
    let program = std::fs::read_to_string(p.root.join("main.kv")).unwrap();
    assert!(program.contains("fs.read_text(\"./data/input.txt\")"));
    assert_eq!(
        program,
        std::fs::read_to_string(run.join("main.kv")).unwrap()
    );
    assert!(p.manifest_unchanged());
}

#[test]
fn an_explicit_permission_request_stops_for_approval() {
    let p = Project::new("request");
    let reply = "I need to write the report.\n```permission-request\nfs.write(\"./out\")\nprocess.spawn\nreason: the task asks for ./out/report.txt\n```\n```toml\n[permissions]\nfs_write = [\".\"]\n```";
    let ollama = FakeOllama::start(vec![reply.into(), GOOD.into()]);
    let out = p.solve(&ollama.host(), &[]);
    assert_eq!(code(&out), 5, "{}", text(&out));
    let shown = text(&out);
    assert!(shown.contains("APPROVAL NEEDED"));
    assert!(shown.contains("+ fs.write(\"./out\")"));
    assert!(shown.contains("+ process.spawn   (not a valid permission; cannot be granted)"));
    assert!(shown.contains("fs_write = [\"./out\"]"));
    assert!(shown.contains("reason given: the task asks for ./out/report.txt"));
    assert_eq!(ollama.requests().len(), 1);
    assert!(p.manifest_unchanged());
    let request: Value = serde_json::from_str(
        &std::fs::read_to_string(p.run_dir().join("permission-request.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        request["manifest_lines_to_add"],
        json!(["fs_write = [\"./out\"]"])
    );
    assert_eq!(request["requested"][1]["valid"], false);
}

#[test]
fn declaring_ungranted_needs_is_a_request_too() {
    let p = Project::new("overdeclared");
    let reply = "```kavach\nfn main() -> Result<Unit, Error> needs fs.read(\"./data\"), fs.write(\"./out\"), stdout {\n    let text = fs.read_text(\"./data/input.txt\")?;\n    fs.write_text(\"./out/n.txt\", text)?;\n    Ok(())\n}\n```";
    let ollama = FakeOllama::start(vec![reply.into(), GOOD.into()]);
    let out = p.solve(&ollama.host(), &[]);
    assert_eq!(code(&out), 5, "{}", text(&out));
    assert!(text(&out).contains("needs clause (E0307/E0308)"));
    assert!(text(&out).contains("+ fs.write(\"./out\")"));
    assert_eq!(ollama.requests().len(), 1);
    assert!(p.manifest_unchanged());
}

#[test]
fn gives_up_after_max_attempts() {
    let p = Project::new("giveup");
    let ollama = FakeOllama::start(vec![BAD.into(), BAD.into(), BAD.into(), GOOD.into()]);
    let out = p.solve(&ollama.host(), &["--max-attempts", "3"]);
    assert_eq!(code(&out), 1, "{}", text(&out));
    assert_eq!(ollama.requests().len(), 3);
    let summary: Value =
        serde_json::from_str(&std::fs::read_to_string(p.run_dir().join("run.json")).unwrap())
            .unwrap();
    assert_eq!(summary["outcome"], "gave_up");
    assert_eq!(summary["attempts"].as_array().unwrap().len(), 3);
}

#[test]
fn a_reply_without_code_gets_told_so() {
    let p = Project::new("nocode");
    let ollama = FakeOllama::start(vec![
        "Sure, here is how you would do it in Python.".into(),
        GOOD.into(),
    ]);
    let out = p.solve(&ollama.host(), &[]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(last_user_message(&ollama.requests()[1]).contains("had no ```kavach code block"));
}

#[test]
fn non_local_model_hosts_are_refused_before_any_contact() {
    let p = Project::new("remote");
    for host in [
        "192.0.2.1:11434",
        "example.com:11434",
        "http://10.0.0.1:11434",
        "0.0.0.0:11434",
        "2130706433:11434",
    ] {
        let out = p.solve(host, &[]);
        assert_eq!(code(&out), 3, "{host}: {}", text(&out));
        assert!(text(&out).contains("only talks to Ollama on this machine"));
    }
    assert!(!p.runs().exists());
}

#[test]
fn an_unreachable_ollama_is_reported() {
    let p = Project::new("down");
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let out = p.solve(&format!("127.0.0.1:{port}"), &[]);
    assert_eq!(code(&out), 69, "{}", text(&out));
    assert!(text(&out).contains("cannot reach Ollama"));
}

#[test]
fn the_agent_refuses_to_write_a_manifest() {
    let p = Project::new("outmanifest");
    let ollama = FakeOllama::start(vec![GOOD.into()]);
    let target = p.root.join("kavach.toml");
    let out = p.solve(&ollama.host(), &["--out", target.to_str().unwrap()]);
    assert_eq!(code(&out), 64, "{}", text(&out));
    assert!(ollama.requests().is_empty());
    assert!(p.manifest_unchanged());
}

#[test]
fn version_and_help_exit_zero() {
    let bin = env!("CARGO_BIN_EXE_kavach-agent");
    let out = std::process::Command::new(bin)
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("kavach-agent {}\n", env!("CARGO_PKG_VERSION"))
    );
    let out = std::process::Command::new(bin)
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().starts_with("usage:"));
}

#[test]
fn a_broken_example_goes_back_to_the_model_with_both_sides() {
    let p = Project::new("promise");
    let broken = "```kavach\nfn double(n: Int) -> Int {\n    n + 2\n}\n\nexample \"doubles\" {\n    double(5) == 10\n}\n\nfn main() -> Unit needs stdout {\n    stdout.println(int.to_str(double(5)));\n}\n```";
    let fixed = broken.replace("n + 2", "n * 2");
    let ollama = FakeOllama::start(vec![broken.into(), fixed]);
    let out = p.solve(&ollama.host(), &[]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(text(&out).contains("solved in 2 attempts"));
    let feedback = last_user_message(&ollama.requests()[1]);
    assert!(
        feedback.contains("\"code\":\"E0501\"")
            && feedback.contains("the left side of `==` is 7, the right side is 10"),
        "{feedback}"
    );
}
