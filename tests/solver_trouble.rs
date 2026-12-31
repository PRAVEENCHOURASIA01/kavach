//! If Z3 is missing, crashes or talks nonsense, nothing may be called proved.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// Check a correct function, with a fake `z3` (or none) on the PATH.
fn with_fake_z3(name: &str, script: Option<&str>) -> String {
    let root = std::env::temp_dir().join(format!("kavach-z3-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("project")).unwrap();
    std::fs::write(root.join("project/f.kav"), "fn f(a: Int) -> Int\n  ensures result == a\n{ return a }\n").unwrap();
    if let Some(script) = script {
        let path = root.join("bin/z3");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_kavach"))
        .args(["check", "--json", root.join("project").to_str().unwrap()])
        .env("PATH", root.join("bin"))
        .env("HOME", &root)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(out.status.code(), Some(1));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn never_proved_without_a_working_solver() {
    for (name, script, reason) in [
        ("missing", None, "Z3 is not installed"),
        ("crash", Some("exit 1"), "Z3 crashed"),
        ("crash-later", Some("read a; read b; exit 139"), "Z3 crashed"),
        ("nonsense", Some("while read line; do echo hello; done"), "Z3"),
        ("closes", Some("exec 1>&-; while read line; do :; done"), "Z3 crashed"),
        // Replies to everything, but reports an error before each answer.
        (
            "errors",
            Some("while read line; do case \"$line\" in *check-sat*) echo '(error \"bad\")'; echo unsat;; *end-of-reply*) echo kavach-end-of-reply;; esac; done"),
            "unexpected reply",
        ),
    ] {
        let out = with_fake_z3(name, script);
        assert!(!out.contains("\"proved\""), "{name}: {out}");
        let result = if name == "missing" { "tested" } else { "not checked" };
        assert!(out.contains(&format!("\"result\": \"{result}\"")) && out.contains(reason), "{name}: {out}");
    }
}
