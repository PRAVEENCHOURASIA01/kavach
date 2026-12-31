//! Attempts to get a contract approved without the person's passphrase.

mod common;
use common::*;
use kavach::approval::{self, Approved, Contracts, Keys, Lock, Status};
use std::path::PathBuf;
use std::process::Command;

struct Place {
    root: PathBuf,
    keys: Keys,
}

const CODE: &str = "fn half(a: Int) -> Int\n  requires a >= 0\n  ensures \"at most half\": result * 2 <= a\n{ return a / 2 }\n";

/// A project with one approved contract, and its own home folder.
fn approved(name: &str) -> Place {
    let root = std::env::temp_dir().join(format!("kavach-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("project")).unwrap();
    std::fs::write(root.join("project/half.kav"), CODE).unwrap();
    let keys = Keys::at(root.join("home/.config/kavach"));
    let key = keys.create("test passphrase one".into()).unwrap();
    approval::write_lock(&root.join("project"), contracts(CODE), &key).unwrap();
    Place { root, keys }
}

fn contracts(source: &str) -> Contracts {
    project(source).functions.iter().map(|f| (f.name.clone(), Approved { contract: f.contract(), approved_on: "2026-12-31".into() })).collect()
}

impl Place {
    fn lock(&self) -> Lock {
        approval::read_lock(&self.root.join("project"), &self.keys)
    }

    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.root.join("project").join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from} is not in {text}");
        std::fs::write(path, text.replace(from, to)).unwrap();
    }

    /// Run the real program, and return its exit code and output.
    fn kavach(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_kavach")).args(args).current_dir(self.root.join("project")).env("HOME", self.root.join("home")).output().unwrap();
        (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn is_untrusted(lock: &Lock) -> bool {
    matches!(lock, Lock::Untrusted(_)) && lock.contracts().is_empty()
}

#[test]
fn an_approved_project_passes() {
    let p = approved("passes");
    let (code, out) = p.kavach(&["check"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("PASS") && out.contains("contract approved on 2026-12-31"), "{out}");
}

#[test]
fn changing_a_contract_is_blocked_and_shown() {
    for (from, to) in [
        ("result * 2 <= a", "result <= a"),
        ("requires a >= 0", "requires a >= 100"),
        ("at most half", "exactly half"),
        ("  ensures \"at most half\": result * 2 <= a\n", ""),
        ("(a: Int)", "(a: Int, b: Int)"),
    ] {
        let p = approved("changed");
        p.edit("half.kav", from, to);
        let (code, out) = p.kavach(&["check"]);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("CONTRACT CHANGED WITHOUT APPROVAL") && out.contains("\n    - ") && !out.contains("PASS:"), "{out}");
        let (code, out) = p.kavach(&["check", "--json"]);
        assert_eq!(code, 1);
        let json: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(json["functions"][0]["result"], "not checked");
        assert_eq!(json["functions"][0]["approval"]["status"], "changed without approval");
    }
}

#[test]
fn deleting_or_renaming_an_approved_function_is_blocked() {
    let p = approved("deleted");
    p.edit("half.kav", "fn half", "fn half_of");
    let (code, out) = p.kavach(&["check"]);
    assert_eq!(code, 1);
    assert!(out.contains("half: APPROVED, BUT MISSING FROM THE CODE") && out.contains("NOT APPROVED yet"), "{out}");
}

#[test]
fn changing_only_the_code_or_layout_needs_no_approval() {
    let p = approved("body");
    p.edit("half.kav", "{ return a / 2 }", "\n// new\n{\n  let h = a / 2\n  return h\n}");
    let (code, out) = p.kavach(&["check"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn editing_the_lock_file_breaks_it() {
    for (from, to) in [
        ("result * 2 <= a", "result <= a"),
        ("2026-12-31", "2026-12-30"),
        ("\"half\"", "\"other\""),
        ("\"version\": 1", "\"version\": 2"),
        ("untrusted comment", "comment"),
        ("\"version\": 1,", "\"version\": 1, \"note\": \"approved\","),
    ] {
        let p = approved("edited-lock");
        p.edit("kavach.lock", from, to);
        assert!(is_untrusted(&p.lock()), "{from} -> {to}");
        let (code, out) = p.kavach(&["check"]);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("APPROVALS NOT TRUSTED") && !out.contains("PASS:"), "{out}");
    }
}

#[test]
fn deleting_the_lock_file_approves_nothing() {
    let p = approved("no-lock");
    std::fs::remove_file(p.root.join("project/kavach.lock")).unwrap();
    let (code, out) = p.kavach(&["check"]);
    assert_eq!(code, 1);
    assert!(out.contains("NOT APPROVED"), "{out}");
}

#[test]
fn signing_with_another_key_approves_nothing() {
    let p = approved("other-key");
    let theirs = Keys::at(p.root.join("their-keys"));
    let key = theirs.create("another passphrase".into()).unwrap();
    let weaker = CODE.replace("result * 2 <= a", "result <= a");
    approval::write_lock(&p.root.join("project"), contracts(&weaker), &key).unwrap();
    assert!(is_untrusted(&p.lock()));
}

#[test]
fn the_passphrase_is_needed_and_the_key_file_does_not_reveal_it() {
    let p = approved("passphrase");
    assert!(p.keys.unlock("test passphrase two".into()).is_err());
    assert!(p.keys.unlock(String::new()).is_err());
    assert!(p.keys.unlock("test passphrase one".into()).is_ok());
    assert!(p.keys.create("replacement".into()).is_err(), "an existing key must not be overwritten");
    let stored = std::fs::read_to_string(p.root.join("home/.config/kavach/approval.key")).unwrap();
    assert!(!stored.contains("test passphrase"));
}

/// Half a swap: only the public key was replaced. The person must be told.
#[test]
fn a_swapped_public_key_is_noticed_when_signing() {
    let p = approved("swapped");
    let theirs = Keys::at(p.root.join("their-keys"));
    theirs.create("another passphrase".into()).unwrap();
    std::fs::copy(p.root.join("their-keys/approval.pub"), p.root.join("home/.config/kavach/approval.pub")).unwrap();
    assert!(is_untrusted(&p.lock()));
    assert!(p.keys.unlock("test passphrase one".into()).unwrap_err().contains("replaced"));
}

#[test]
fn a_different_contract_is_never_called_approved() {
    let stored = contracts(CODE);
    assert!(matches!(approval::status(&stored, &function(CODE)), Status::Approved { .. }));
    let weaker = function(&CODE.replace("result * 2 <= a", "result * 2 <= a + 1"));
    assert!(matches!(approval::status(&stored, &weaker), Status::Changed { .. }));
}
