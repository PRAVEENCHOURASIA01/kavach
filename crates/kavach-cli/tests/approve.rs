use std::path::PathBuf;
use std::process::{Command, Stdio};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kavach-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const MANIFEST: &str = "[package]\nname = \"p\"\n\n[permissions]\nstdout = true\n";

fn kavach(cfg: &PathBuf, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kavach"))
        .args(args)
        .env("KAVACH_CONFIG_DIR", cfg)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn approving_needs_a_person_at_a_terminal() {
    let cfg = temp("cfg");
    let p = temp("project");
    std::fs::write(p.join("kavach.toml"), MANIFEST).unwrap();
    let dir = p.to_str().unwrap();
    let (code, err) = kavach(&cfg, &["approve", dir]);
    assert!(
        code == 1 && err.contains("print output") && err.contains("needs a person at a terminal"),
        "{code} {err}"
    );
    let (code, err) = kavach(&cfg, &["grant", dir, "fs.read(\"./data\")"]);
    assert!(
        code == 1
            && err.contains("read files under ./data")
            && err.contains("needs a person at a terminal"),
        "{code} {err}"
    );
    assert_eq!(
        std::fs::read_to_string(p.join("kavach.toml")).unwrap(),
        MANIFEST
    );
    assert!(!cfg.join("approvals").exists());
    let (code, err) = kavach(&cfg, &["grant", dir, "fs.read(./data)"]);
    assert!(
        code == 64 && err.contains("not a permission"),
        "{code} {err}"
    );
    let (code, err) = kavach(&cfg, &["grant", dir, "stdout"]);
    assert!(
        code == 0 && err.contains("Already granted") && err.contains("kavach approve"),
        "{code} {err}"
    );
}

#[test]
fn version_and_help_exit_zero() {
    let bin = env!("CARGO_BIN_EXE_kavach");
    let out = std::process::Command::new(bin)
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("kavach {}\n", env!("CARGO_PKG_VERSION"))
    );
    let out = std::process::Command::new(bin)
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().starts_with("usage:"));
}
