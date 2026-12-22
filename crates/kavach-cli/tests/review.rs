use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kavach-review-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const STDOUT_ONLY: &str = "[package]\nname = \"fees\"\n\n[permissions]\nstdout = true\n";
const WITH_MAIL: &str = "[package]\nname = \"fees\"\n\n[permissions]\nstdout = true\nnet_connect = [\"mail.example.com:443\"]\n";

const OLD: &str = r#"fn late_fee(cents: Int, days_late: Int) -> Int {
    if days_late <= 0 {
        return 0;
    }
    (cents * days_late) / 100
}

example "no fee when paid on time" {
    late_fee(50000, 0) == 0
}

example "negative days are not late" {
    late_fee(50000, -1) == 0
}

example "one percent per day late" {
    late_fee(50000, 3) == 1500
}

fn main() -> Unit needs stdout {
    stdout.println("ok");
}
"#;

const NEW: &str = r#"fn late_fee(cents: Int, days_late: Int) -> Int {
    (cents * days_late) / 100
}

fn send_reminder(customer: Str) -> Unit needs net.connect("mail.example.com:443") {
    let _ = customer;
}

example "one percent per day late" {
    late_fee(50000, 3) == 1500
}

example "early payment gets no fee" {
    late_fee(50000, -2) == 0
}

fn main() -> Unit needs stdout {
    stdout.println("ok");
}
"#;

fn write(dir: &Path, source: &str, manifest: &str) {
    std::fs::write(dir.join("main.kv"), source).unwrap();
    std::fs::write(dir.join("kavach.toml"), manifest).unwrap();
}

fn review(cfg: &Path, dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kavach"))
        .arg("review")
        .args(args)
        .current_dir(dir)
        .env("KAVACH_CONFIG_DIR", cfg)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn a_change_that_breaks_and_deletes_promises_is_not_ready() {
    let cfg = temp("cfg1");
    let old = temp("old");
    let new = temp("new");
    write(&old, OLD, STDOUT_ONLY);
    write(&new, NEW, WITH_MAIL);
    let base = old.join("main.kv");
    let (code, out) = review(
        &cfg,
        &new,
        &["--base-file", base.to_str().unwrap(), "main.kv"],
    );
    assert_eq!(code, 1, "{out}");
    for want in [
        "Does it check?\n  yes",
        "+ net.connect(\"mail.example.com:443\")   NEW: send HTTP requests to mail.example.com:443",
        "Functions: 1 new, 1 changed, 0 removed, 1 unchanged",
        "~ late_fee(cents: Int, days_late: Int) -> Int  needs nothing  [body changed]",
        "+ send_reminder(customer: Str) -> Unit  needs net.connect(\"mail.example.com:443\")  [new]",
        "Promises (examples): 1 of 2 hold",
        "ok    \"one percent per day late\"",
        "FAIL  \"early payment gets no fee\": it evaluated to false; the left side of `==` is -1000, the right side is 0",
        "not called by any example: send_reminder",
        "Old promises removed or changed by this change: 2",
        "removed \"no fee when paid on time\": the old version still holds on the new code",
        "removed \"negative days are not late\": the old version NO LONGER HOLDS on the new code: it evaluated to false; the left side of `==` is -500, the right side is 0",
        "Result: NOT READY",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
}

#[test]
fn a_change_that_keeps_every_promise_is_ready() {
    let cfg = temp("cfg2");
    let old = temp("old2");
    let new = temp("new2");
    write(&old, OLD, STDOUT_ONLY);
    write(
        &new,
        &OLD.replace("if days_late <= 0 {", "if days_late < 1 {"),
        STDOUT_ONLY,
    );
    let base = old.join("main.kv");
    let (code, out) = review(
        &cfg,
        &new,
        &["--base-file", base.to_str().unwrap(), "main.kv"],
    );
    assert_eq!(code, 0, "{out}");
    for want in [
        "unchanged by this change",
        "Functions: 0 new, 1 changed, 0 removed, 1 unchanged",
        "Promises (examples): 3 of 3 hold",
        "Old promises removed or changed by this change: 0",
        "Needs a human look: nothing beyond the list above",
        "Result: ready for review",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
}

#[test]
fn old_promises_come_from_git_and_must_still_check() {
    let cfg = temp("cfg3");
    let repo = temp("repo");
    write(&repo, OLD, STDOUT_ONLY);
    let git = |args: &[&str]| {
        let s = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(s.status.success(), "{s:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    write(&repo, &OLD.replace("late_fee", "fee"), STDOUT_ONLY);
    let (code, out) = review(&cfg, &repo, &["--base", "HEAD", "main.kv"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("Review of main.kv against HEAD")
            && out.contains("- late_fee(cents: Int, days_late: Int) -> Int  [removed]")
            && out.contains("+ fee(cents: Int, days_late: Int) -> Int  needs nothing  [new]")
            && out.contains("changed \"no fee when paid on time\": the old version CANNOT BE CHECKED against the new code: unknown name `late_fee`"),
        "{out}"
    );
    let (code, _) = review(&cfg, &repo, &["--base", "no-such-rev", "main.kv"]);
    assert_eq!(code, 64);
}

#[test]
fn a_promise_that_never_finishes_is_reported_not_waited_on() {
    let cfg = temp("cfg4");
    let dir = temp("spin");
    write(
        &dir,
        "fn spin(n: Int) -> Int {\n    var i = 0;\n    while true {\n        i = i + 1;\n    }\n    n\n}\n\nexample \"spins\" {\n    spin(1) == 1\n}\n\nexample \"after\" {\n    true\n}\n\nfn main() -> Unit {}\n",
        "[package]\nname = \"spin\"\n",
    );
    let started = std::time::Instant::now();
    let (code, out) = review(&cfg, &dir, &["--timeout", "1", "main.kv"]);
    assert!(started.elapsed().as_secs() < 8, "{out}");
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("FAIL  \"spins\": it stopped: did not finish within 1 second")
            && out.contains("FAIL  \"after\": not run: an earlier example did not finish"),
        "{out}"
    );
}

#[test]
fn a_program_that_does_not_check_runs_no_promises() {
    let cfg = temp("cfg5");
    let dir = temp("bad");
    write(
        &dir,
        "example \"x\" {\n    nope(1) == 1\n}\n\nfn main() -> Unit {}\n",
        "[package]\nname = \"bad\"\n",
    );
    let (code, out) = review(&cfg, &dir, &["main.kv"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("NO: 1 error")
            && out.contains("error[E0201] at main.kv:2: unknown name `nope`")
            && out.contains("not run, because the program does not check"),
        "{out}"
    );
}

#[test]
fn kavach_check_runs_the_examples() {
    let dir = temp("check");
    write(
        &dir,
        "fn double(n: Int) -> Int {\n    n + 2\n}\n\nexample \"doubles\" {\n    double(5) == 10\n}\n\nfn main() -> Unit {}\n",
        "[package]\nname = \"d\"\n",
    );
    let out = Command::new(env!("CARGO_BIN_EXE_kavach"))
        .args(["check", "main.kv"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains("error[E0501]: example \"doubles\" does not hold: it evaluated to false; the left side of `==` is 7, the right side is 10"),
        "{err}"
    );
}

#[test]
fn markdown_for_pull_requests() {
    let cfg = temp("cfg6");
    let old = temp("old6");
    let new = temp("new6");
    write(&old, OLD, STDOUT_ONLY);
    write(&new, NEW, WITH_MAIL);
    let base = old.join("main.kv");
    let (code, out) = review(
        &cfg,
        &new,
        &[
            "--markdown",
            "--base-file",
            base.to_str().unwrap(),
            "main.kv",
        ],
    );
    assert_eq!(code, 1, "{out}");
    for want in [
        "## Kavach review of `main.kv` against `",
        "**Not ready.** It does not check, or a promise below does not hold.",
        "### Needs a human look\n\n- new permission net.connect\\(\"mail.example.com:443\"\\): send HTTP requests to mail.example.com:443\n",
        "| `net.connect(\"mail.example.com:443\")` | send HTTP requests to mail.example.com:443 | **new** |",
        "### Functions: 1 new, 1 changed, 0 removed, 1 unchanged",
        "| changed | `late_fee(cents: Int, days_late: Int) -> Int` | nothing | body changed |",
        "| ✅ | `one percent per day late` | holds |",
        "| ❌ | `early payment gets no fee` | it evaluated to false; the left side of \\`==\\` is -1000, the right side is 0 |",
        "| ❌ | `negative days are not late` | removed | the old version NO LONGER HOLDS on the new code: it evaluated to false; the left side of \\`==\\` is -500, the right side is 0 |",
        "Not called by any example: `send_reminder`",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
}

#[test]
fn markdown_does_not_let_program_text_inject_markup() {
    let cfg = temp("cfg7");
    let dir = temp("inject");
    write(
        &dir,
        "fn id(n: Int) -> Int {\n    n\n}\n\nexample \"a | b @octocat <img src=x> `t` [l](http://e.example) www.e.example\" {\n    id(1) == 2\n}\n\nfn main() -> Unit {}\n",
        "[package]\nname = \"h\"\n",
    );
    let (code, out) = review(&cfg, &dir, &["--markdown", "main.kv"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "| ❌ | `a \\| b @octocat <img src=x> 't' [l](http://e.example) www.e.example` |"
        ),
        "{out}"
    );
    let attention = out.lines().find(|l| l.starts_with("- promise")).unwrap();
    assert_eq!(
        attention,
        "- promise \"a \\| b @&#8203;octocat \\<img src=x\\> \\`t\\` \\[l\\]\\(http:&#8203;//e.example\\) www&#8203;.e.example\" does not hold"
    );
}
