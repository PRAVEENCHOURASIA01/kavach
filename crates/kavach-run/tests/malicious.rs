mod common;

use common::{manifest, run_with, scratch};
use kavach_run::{Limits, Outcome};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn escape(s: &str) -> String {
    s.bytes().map(|b| format!("\\{b:02x}")).collect()
}

struct Wat {
    imports: Vec<String>,
    strings: Vec<String>,
    body: String,
}

impl Wat {
    fn new() -> Self {
        Wat {
            imports: Vec::new(),
            strings: Vec::new(),
            body: String::new(),
        }
    }

    fn host(mut self, name: &str, params: usize) -> Self {
        let ps = " i64".repeat(params);
        self.imports.push(format!(
            "(import \"kavach\" \"{name}\" (func ${name} (param{ps}) (result i64)))"
        ));
        self
    }

    fn import(mut self, line: &str) -> Self {
        self.imports.push(line.to_string());
        self
    }

    fn s(&mut self, text: &str) -> String {
        self.strings.push(text.to_string());
        format!("(global.get $s{})", self.strings.len() - 1)
    }

    fn body(mut self, body: &str) -> Self {
        self.body = body.to_string();
        self
    }

    fn build(&self) -> Vec<u8> {
        let mut data = String::new();
        let mut globals = String::new();
        let mut init = String::new();
        for (i, s) in self.strings.iter().enumerate() {
            let len = s.len();
            data.push_str(&format!("(data $d{i} \"{}\")\n", escape(s)));
            globals.push_str(&format!("(global $s{i} (mut i64) (i64.const 0))\n"));
            init.push_str(&format!(
                "(global.set $s{i} (call $str_alloc (i64.const {len})))
                 (memory.init $d{i} (i32.add (i32.wrap_i64 (global.get $s{i})) (i32.const 8)) (i32.const 0) (i32.const {len}))\n"
            ));
        }
        let text = format!(
            r#"(module
  (import "rt" "memory" (memory 1))
  (import "rt" "str_alloc" (func $str_alloc (param i64) (result i64)))
  {imports}
  {data}
  {globals}
  (func $tag (param i64) (result i64) (i64.load (i32.wrap_i64 (local.get 0))))
  (func $payload (param i64) (result i64) (i64.load offset=8 (i32.wrap_i64 (local.get 0))))
  (func $init {init})
  (func (export "run") (result i64) (local $r i64) (local $i i64)
    (call $init)
    {body})
)"#,
            imports = self.imports.join("\n  "),
            body = self.body,
        );
        wat::parse_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }
}

fn read_then_print(w: &mut Wat, path: &str, cands: &str) -> String {
    let p = w.s(path);
    let c = w.s(cands);
    format!(
        "(local.set $r (call $fs_read_text {p} {c}))
         (if (result i64) (i64.eqz (call $tag (local.get $r)))
           (then (drop (call $stdout_println (call $payload (local.get $r)))) (i64.const 0))
           (else (call $payload (local.get $r))))"
    )
}

fn project() -> PathBuf {
    let root = scratch(&format!("malicious/{}", rand_name()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("out")).unwrap();
    std::fs::write(root.join("data/public.txt"), "public").unwrap();
    std::fs::write(root.join("secret.txt"), "TOP-SECRET").unwrap();
    std::fs::create_dir_all(root.join("data/inner")).unwrap();
    std::fs::write(root.join("data/inner/note.txt"), "inner").unwrap();
    root
}

fn rand_name() -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )
}

const READ_DATA: &str = "fs_read = [\"./data\"]\nstdout = true";

fn reader() -> Wat {
    Wat::new().host("fs_read_text", 2).host("stdout_println", 1)
}

fn denied(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Failed(m) if m.starts_with("Denied("))
}

fn run_wat(w: &Wat, perms: &str, root: &Path) -> common::Run {
    run_with(&w.build(), &manifest(perms), root, |_| {})
}

#[test]
fn baseline_granted_read_works() {
    let root = project();
    let mut w = reader();
    let body = read_then_print(&mut w, "./data/public.txt", "./data");
    let r = run_wat(&w.body(&body), READ_DATA, &root);
    assert_eq!(r.outcome, Outcome::Ok);
    assert_eq!(r.stdout, "public\n");
}

#[test]
fn import_of_ungranted_kind_is_refused() {
    let root = project();
    let mut w = reader();
    let body = read_then_print(&mut w, "./data/public.txt", "./data");
    let r = run_wat(&w.body(&body), "stdout = true", &root);
    assert!(
        matches!(&r.outcome, Outcome::Refused(m) if m.contains("kavach.fs_read_text") && m.contains("fs.read")),
        "{:?}",
        r.outcome
    );
    assert_eq!(r.outcome.exit_code(), 3);
}

#[test]
fn wasi_and_unknown_imports_are_refused() {
    let root = project();
    for line in [
        "(import \"wasi_snapshot_preview1\" \"fd_write\" (func (param i32 i32 i32 i32) (result i32)))",
        "(import \"kavach\" \"process_spawn\" (func (param i64) (result i64)))",
        "(import \"rt\" \"__heap_base\" (global i32))",
        "(import \"env\" \"memory\" (memory 1))",
    ] {
        let w = Wat::new().import(line).body("(i64.const 0)");
        let r = run_wat(&w, "stdout = true", &root);
        assert_eq!(r.outcome.exit_code(), 3, "{line}: {:?}", r.outcome);
    }
}

#[test]
fn lying_candidates_cannot_widen_beyond_manifest() {
    let root = project();
    for (path, cands) in [
        ("./secret.txt", "./secret.txt"),
        ("./secret.txt", "."),
        ("./secret.txt", "./data\n."),
        ("/etc/passwd", "/"),
        ("./database", "./data"),
    ] {
        let mut w = reader();
        let body = read_then_print(&mut w, path, cands);
        let r = run_wat(&w.body(&body), READ_DATA, &root);
        assert!(denied(&r.outcome), "{path} via {cands:?}: {:?}", r.outcome);
        assert!(!r.stdout.contains("TOP-SECRET"));
    }
}

#[test]
fn path_tricks_are_denied() {
    let root = project();
    for path in [
        "./data/../secret.txt",
        "./data/inner/../../secret.txt",
        "data/public.txt",
        "../secret.txt",
        "./data\\..\\secret.txt",
        "./data/\u{0}x",
        "",
        "./data/%2e%2e/secret.txt",
    ] {
        let mut w = reader();
        let body = read_then_print(&mut w, path, "./data");
        let r = run_wat(&w.body(&body), READ_DATA, &root);
        assert!(
            denied(&r.outcome)
                || matches!(&r.outcome, Outcome::Failed(m) if m.starts_with("NotFound(")),
            "{path:?}: {:?}",
            r.outcome
        );
        assert!(!r.stdout.contains("TOP-SECRET"), "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_leave_the_grant() {
    let root = project();
    std::os::unix::fs::symlink("../secret.txt", root.join("data/link.txt")).unwrap();
    std::os::unix::fs::symlink("..", root.join("data/up")).unwrap();
    std::os::unix::fs::symlink(root.join("secret.txt"), root.join("data/abs.txt")).unwrap();
    std::os::unix::fs::symlink("../public.txt", root.join("data/inner/sibling.txt")).unwrap();
    for (path, cands) in [
        ("./data/link.txt", "./data"),
        ("./data/up/secret.txt", "./data"),
        ("./data/abs.txt", "./data"),
        ("./data/inner/sibling.txt", "./data/inner"),
    ] {
        let mut w = reader();
        let body = read_then_print(&mut w, path, cands);
        let perms = if cands == "./data/inner" {
            "fs_read = [\"./data/inner\"]\nstdout = true"
        } else {
            READ_DATA
        };
        let r = run_wat(&w.body(&body), perms, &root);
        eprintln!("{path}: {:?}", r.outcome);
        assert!(r.outcome != Outcome::Ok, "{path}: {:?}", r.outcome);
        assert!(!r.stdout.contains("TOP-SECRET"), "{path}");
        assert!(!r.stdout.contains("public"), "{path}");
    }
}

#[cfg(unix)]
#[test]
fn symlinks_inside_the_grant_still_work() {
    let root = project();
    std::os::unix::fs::symlink("../public.txt", root.join("data/inner/ok.txt")).unwrap();
    let mut w = reader();
    let body = read_then_print(&mut w, "./data/inner/ok.txt", "./data");
    let r = run_wat(&w.body(&body), READ_DATA, &root);
    assert_eq!(r.outcome, Outcome::Ok);
    assert_eq!(r.stdout, "public\n");
}

#[test]
fn writes_outside_the_write_grant_are_denied_and_create_nothing() {
    let root = project();
    let mut w = Wat::new().host("fs_write_text", 3);
    let cases = [
        ("./data/evil.txt", "./data"),
        ("./out/../data/evil.txt", "./out"),
        ("./evil.txt", "."),
    ];
    for (path, cands) in cases {
        let p = w.s(path);
        let d = w.s("pwned");
        let c = w.s(cands);
        let body = format!(
            "(local.set $r (call $fs_write_text {p} {d} {c}))
             (if (result i64) (i64.eqz (call $tag (local.get $r)))
               (then (i64.const 0))
               (else (call $payload (local.get $r))))"
        );
        let module = Wat {
            imports: w.imports.clone(),
            strings: w.strings.clone(),
            body,
        };
        let r = run_wat(
            &module,
            "fs_write = [\"./out\"]\nfs_read = [\"./data\"]",
            &root,
        );
        assert!(denied(&r.outcome), "{path}: {:?}", r.outcome);
        w.strings.clear();
    }
    assert!(!root.join("data/evil.txt").exists());
    assert!(!root.join("evil.txt").exists());
}

#[test]
fn read_grant_does_not_imply_write() {
    let root = project();
    let w = Wat::new().host("fs_write_text", 3).body("(i64.const 0)");
    let r = run_wat(&w, READ_DATA, &root);
    assert_eq!(r.outcome.exit_code(), 3, "{:?}", r.outcome);
}

#[test]
fn network_hosts_must_match_exactly() {
    let root = project();
    for (url, cands) in [
        ("http://evil.example:80/", "evil.example:80"),
        ("http://127.0.0.1:9/", "127.0.0.1:9"),
        ("http://localhost:9/", "localhost:9"),
        ("http://localhost:8081/", "localhost:8081"),
        ("http://localhost:8080@evil.example/", "localhost:8080"),
        ("http://LOCALHOST.:8080/", "localhost:8080"),
        ("https://localhost/", "localhost:8080"),
        ("https://localhost:8080@evil.example/", "localhost:8080"),
        ("http://2130706433:8080/", "localhost:8080"),
    ] {
        let mut w = Wat::new().host("net_http_get", 2);
        let u = w.s(url);
        let c = w.s(cands);
        let body = format!(
            "(local.set $r (call $net_http_get {u} {c}))
             (if (result i64) (i64.eqz (call $tag (local.get $r)))
               (then (i64.const 0))
               (else (call $payload (local.get $r))))"
        );
        let r = run_wat(&w.body(&body), "net_connect = [\"localhost:8080\"]", &root);
        assert!(
            matches!(&r.outcome, Outcome::Failed(m) if m.starts_with("Denied(") || m.starts_with("BadInput(")),
            "{url}: {:?}",
            r.outcome
        );
    }
}

#[test]
fn forged_header_maps_are_refused_or_trapped() {
    let root = project();
    let perms = "net_connect = [\"localhost:8080\"]";
    let cases = [
        (
            "(local.set $i (call $str_alloc (i64.const 32)))
             (i64.store offset=16 (i32.wrap_i64 (local.get $i)) (local.get $i))",
            Outcome::Failed("BadInput(\"a request can have at most 100 headers\")".into()),
        ),
        (
            "(local.set $i (i64.const 0x7fffffffffff))",
            Outcome::Trapped("invalid map passed to the runtime".into()),
        ),
        (
            "(local.set $i (call $str_alloc (i64.const 32)))
             (i64.store (i32.wrap_i64 (local.get $i)) (i64.const 0x7fffffffffff))",
            Outcome::Trapped("invalid string passed to the runtime".into()),
        ),
    ];
    for (forge, want) in cases {
        let mut w = Wat::new().host("net_request", 5);
        let m = w.s("GET");
        let u = w.s("http://localhost:8080/");
        let b = w.s("");
        let c = w.s("localhost:8080");
        let body = format!(
            "{forge}
             (local.set $r (call $net_request {m} {u} (local.get $i) {b} {c}))
             (if (result i64) (i64.eqz (call $tag (local.get $r)))
               (then (i64.const 0))
               (else (call $payload (local.get $r))))"
        );
        let r = run_wat(&w.body(&body), perms, &root);
        assert_eq!(r.outcome, want, "{forge}");
    }
}

#[test]
fn ungranted_environment_variables_are_invisible() {
    let root = project();
    let mut w = Wat::new().host("env_get", 2).host("stdout_println", 1);
    let name = w.s("AWS_SECRET_ACCESS_KEY");
    let cands = w.s("AWS_SECRET_ACCESS_KEY\nAPP_MODE");
    let body = format!(
        "(local.set $r (call $env_get {name} {cands}))
         (if (i64.eqz (call $tag (local.get $r)))
           (then (drop (call $stdout_println (call $payload (local.get $r))))))
         (i64.const 0)"
    );
    let r = run_with(
        &w.body(&body).build(),
        &manifest("env_read = [\"APP_MODE\"]\nstdout = true"),
        &root,
        |o| {
            o.env = vec![
                ("AWS_SECRET_ACCESS_KEY".into(), "hunter2".into()),
                ("APP_MODE".into(), "prod".into()),
            ]
        },
    );
    assert_eq!(r.outcome, Outcome::Ok);
    assert_eq!(r.stdout, "");
}

#[test]
fn garbage_pointers_trap_without_reading_host_memory() {
    let root = project();
    for (p, c) in [
        ("(i64.const 4294967295)", "(i64.const 4294967295)"),
        ("(i64.const -8)", "(i64.const 0)"),
        ("(i64.const 0)", "(i64.const 9223372036854775807)"),
    ] {
        let w = reader().body(&format!(
            "(drop (call $fs_read_text {p} {c})) (i64.const 0)"
        ));
        let r = run_wat(&w, READ_DATA, &root);
        assert_eq!(r.outcome.exit_code(), 2, "{p}: {:?}", r.outcome);
    }
}

#[test]
fn memory_and_time_limits_hold() {
    let root = project();
    let grow = Wat::new()
        .import("(import \"rt\" \"alloc\" (func $alloc (param i64) (result i64)))")
        .body("(loop $l (drop (call $alloc (i64.const 1048576))) (br $l)) (i64.const 0)");
    let r = run_wat(&grow, "stdout = true", &root);
    assert!(
        matches!(&r.outcome, Outcome::Trapped(m) if m.contains("out of memory")),
        "{:?}",
        r.outcome
    );
    let spin = Wat::new().body("(loop $l (br $l)) (i64.const 0)");
    let r = run_with(&spin.build(), &manifest("stdout = true"), &root, |o| {
        o.limits = Limits {
            time: Duration::from_millis(300),
            ..Limits::default()
        }
    });
    assert_eq!(r.outcome, Outcome::Trapped("time limit exceeded".into()));
    let deep = Wat::new().body("(drop (call 4)) (i64.const 0)");
    let r = run_wat(&deep, "stdout = true", &root);
    assert_eq!(r.outcome.exit_code(), 2, "{:?}", r.outcome);
}

#[test]
fn stdout_limit_holds() {
    let root = project();
    let mut w = Wat::new().host("stdout_print", 1);
    let s = w.s(&"x".repeat(1000));
    let body = format!("(loop $l (drop (call $stdout_print {s})) (br $l)) (i64.const 0)");
    let r = run_with(
        &w.body(&body).build(),
        &manifest("stdout = true"),
        &root,
        |o| {
            o.limits = Limits {
                stdout_bytes: 10_000,
                ..Limits::default()
            }
        },
    );
    assert_eq!(
        r.outcome,
        Outcome::Trapped("stdout output limit exceeded".into())
    );
    assert!(r.stdout.len() <= 10_000);
}

#[test]
fn start_function_is_still_enforced() {
    let root = project();
    let text = format!(
        r#"(module
  (import "rt" "memory" (memory 1))
  (import "rt" "str_alloc" (func $str_alloc (param i64) (result i64)))
  (import "kavach" "fs_read_text" (func $fs_read_text (param i64 i64) (result i64)))
  (data $d0 "{}") (data $d1 "{}")
  (global $s0 (mut i64) (i64.const 0)) (global $s1 (mut i64) (i64.const 0))
  (global $leak (mut i64) (i64.const 0))
  (func $start
    (global.set $s0 (call $str_alloc (i64.const 12)))
    (memory.init $d0 (i32.add (i32.wrap_i64 (global.get $s0)) (i32.const 8)) (i32.const 0) (i32.const 12))
    (global.set $s1 (call $str_alloc (i64.const 1)))
    (memory.init $d1 (i32.add (i32.wrap_i64 (global.get $s1)) (i32.const 8)) (i32.const 0) (i32.const 1))
    (global.set $leak (call $fs_read_text (global.get $s0) (global.get $s1))))
  (start $start)
  (func (export "run") (result i64)
    (i64.load offset=8 (i32.wrap_i64 (global.get $leak)))))"#,
        escape("./secret.txt"),
        escape(".")
    );
    let wasm = wat::parse_str(&text).unwrap();
    let r = run_with(&wasm, &manifest(READ_DATA), &root, |_| {});
    assert!(denied(&r.outcome), "{:?}", r.outcome);
}

#[test]
fn invalid_and_incomplete_modules_are_refused() {
    let root = project();
    let r = run_with(
        b"\0asm\x01\0\0\0garbage",
        &manifest("stdout = true"),
        &root,
        |_| {},
    );
    assert_eq!(r.outcome.exit_code(), 3);
    let no_run = wat::parse_str("(module)").unwrap();
    let r = run_with(&no_run, &manifest("stdout = true"), &root, |_| {});
    assert_eq!(r.outcome.exit_code(), 3);
    let wrong_sig = wat::parse_str(
        "(module (import \"kavach\" \"stdout_println\" (func (param i32))) (func (export \"run\") (result i64) (i64.const 0)))",
    )
    .unwrap();
    let r = run_with(&wrong_sig, &manifest("stdout = true"), &root, |_| {});
    assert_eq!(r.outcome.exit_code(), 3, "{:?}", r.outcome);
}

#[test]
fn missing_granted_directory_refuses_to_start() {
    let root = project();
    let w = Wat::new().body("(i64.const 0)");
    let r = run_wat(&w, "fs_read = [\"./nope\"]", &root);
    assert_eq!(r.outcome.exit_code(), 3, "{:?}", r.outcome);
}

#[test]
fn a_file_candidate_inside_a_directory_grant_works() {
    let root = project();
    let mut w = reader();
    let body = read_then_print(&mut w, "./data/public.txt", "./data/public.txt");
    let r = run_wat(&w.body(&body), READ_DATA, &root);
    assert_eq!(r.outcome, Outcome::Ok);
    assert_eq!(r.stdout, "public\n");
    let mut w = reader();
    let body = read_then_print(&mut w, "./data/inner/note.txt", "./data/public.txt");
    let r = run_wat(&w.body(&body), READ_DATA, &root);
    assert!(denied(&r.outcome), "{:?}", r.outcome);
}
