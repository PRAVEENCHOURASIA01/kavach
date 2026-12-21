use kavach_check::approval::{Ledger, add_grants, describe, parse_permission};
use kavach_perm::{Kind, Manifest, Permission};
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kavach-approval-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn perm(t: &str) -> Permission {
    parse_permission(t).unwrap()
}

#[test]
fn permissions_parse_in_kavach_syntax() {
    assert_eq!(
        perm("fs.read(\"./data\")"),
        Permission::new(Kind::FsRead, Some("./data")).unwrap()
    );
    assert_eq!(
        perm(" net.connect( \"example.com:80\" ) "),
        Permission::new(Kind::NetConnect, Some("example.com:80")).unwrap()
    );
    assert_eq!(perm("stdout"), Permission::nullary(Kind::Stdout));
    for bad in [
        "fs.read(./data)",
        "fs.read(\"data\")",
        "fs.read(\"./a/../..\")",
        "shell(\"ls\")",
        "stdout(\"x\")",
        "fs.read",
        "fs.read(\"./a\"",
        "env.read(\"A B\")",
    ] {
        assert!(parse_permission(bad).is_err(), "{bad} should be rejected");
    }
}

#[test]
fn descriptions_are_plain_and_show_real_paths() {
    let dir = Path::new("/home/u/work");
    assert_eq!(
        describe(&perm("fs.read(\"./data\")"), Some(dir)),
        "read files under ./data (/home/u/work/data)"
    );
    assert_eq!(
        describe(&perm("fs.write(\".\")"), Some(dir)),
        "create, change and delete files under . (/home/u/work)"
    );
    assert_eq!(
        describe(&perm("net.connect(\"api.example.com:80\")"), None),
        "send HTTP requests to api.example.com:80"
    );
    assert_eq!(
        describe(&perm("env.read(\"API_KEY\")"), None),
        "read the environment variable API_KEY"
    );
}

const BASE: &str = "# reviewed by Ana\n[package]\nname = \"app\"\n\n[permissions]\nfs_read = [\"./data\"] # inputs\nstdout = true\n\n[dependencies]\nutil = { path = \"./deps/util\" }\n";

fn grants(text: &str) -> Vec<String> {
    let mut g: Vec<String> = Manifest::parse(text)
        .unwrap()
        .grants
        .iter()
        .map(|g| g.to_string())
        .collect();
    g.sort();
    g
}

fn set(items: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = items.iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

#[test]
fn granting_merges_and_keeps_the_rest_of_the_file() {
    let out = add_grants(
        BASE,
        &[
            perm("fs.read(\"./reports\")"),
            perm("net.connect(\"api.example.com:80\")"),
            perm("clock"),
        ],
    )
    .unwrap();
    assert!(
        out.contains("# reviewed by Ana")
            && out.contains("# inputs")
            && out.contains("util = { path = \"./deps/util\" }"),
        "{out}"
    );
    assert_eq!(
        grants(&out),
        set(&[
            "fs.read(\"./data\")",
            "fs.read(\"./reports\")",
            "stdout",
            "net.connect(\"api.example.com:80\")",
            "clock"
        ])
    );
}

#[test]
fn granting_what_is_already_covered_changes_nothing() {
    let out = add_grants(BASE, &[perm("fs.read(\"./data/2024\")"), perm("stdout")]).unwrap();
    assert_eq!(out, BASE);
}

#[test]
fn granting_works_for_other_manifest_shapes() {
    let inline = "package.name = \"x\"\npermissions = { stdout = true }\n";
    assert_eq!(
        grants(&add_grants(inline, &[perm("env.read(\"MODE\")")]).unwrap()),
        set(&["stdout", "env.read(\"MODE\")"])
    );
    let none = "[package]\nname = \"x\"\n";
    assert_eq!(
        grants(&add_grants(none, &[perm("stdin")]).unwrap()),
        set(&["stdin"])
    );
    let off = "[package]\nname = \"x\"\n\n[permissions]\nrandom = false\n";
    assert_eq!(
        grants(&add_grants(off, &[perm("random")]).unwrap()),
        set(&["random"])
    );
    assert!(
        add_grants(
            "[package]\nname = \"x\"\n[permissions]\nfs_read = \"./data\"\n",
            &[perm("stdout")]
        )
        .is_err()
    );
}

#[test]
fn the_ledger_pins_the_exact_manifest() {
    let cfg = temp("ledger-cfg");
    let a = temp("ledger-a");
    let b = temp("ledger-b");
    let ledger = Ledger::at(&cfg);
    assert!(!ledger.is_approved(&a, BASE));
    ledger.approve(&a, BASE).unwrap();
    assert!(ledger.is_approved(&a, BASE));
    assert!(
        !ledger.is_approved(&a, &BASE.replace("./data", ".")),
        "a changed manifest needs a new approval"
    );
    assert!(!ledger.is_approved(&b, BASE), "approval is per folder");
    let other = format!("{BASE}\n");
    ledger.approve(&a, &other).unwrap();
    assert!(
        ledger.is_approved(&a, &other) && !ledger.is_approved(&a, BASE),
        "re-approving replaces the old approval"
    );
    assert!(
        ledger.is_approved(&a.join("."), &other),
        "the same folder under another spelling"
    );
    assert_eq!(
        std::fs::read_to_string(ledger.file())
            .unwrap()
            .lines()
            .count(),
        1
    );
}
