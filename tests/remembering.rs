//! Saved results and attempt counts, through the real program.

use std::path::PathBuf;
use std::process::Command;

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let root = std::env::temp_dir().join(format!("kavach-remember-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("p")).unwrap();
        Place(root)
    }

    fn write(&self, source: &str) {
        std::fs::write(self.0.join("p/code.kav"), source).unwrap();
    }

    fn check(&self, flags: &[&str]) -> serde_json::Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kavach")).args(["check", "--json"]).args(flags).arg(self.0.join("p")).env("HOME", &self.0).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    fn saved(&self) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(self.0.join("p/.kavach/results.json")).unwrap()).unwrap()
    }

    /// Mark every saved result so that its reuse can be seen.
    fn mark(&self) {
        let path = self.0.join("p/.kavach/results.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let mut parts = text.split("\"Same\":{\"inputs\":");
        let mut marked = parts.next().unwrap().to_string();
        for part in parts {
            marked += "\"Same\":{\"inputs\":7777";
            marked += part.trim_start_matches(|c: char| c.is_ascii_digit());
        }
        std::fs::write(path, marked).unwrap();
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Which functions were taken from the marked results.
fn reused(report: &serde_json::Value) -> Vec<&str> {
    let functions = report["functions"].as_array().unwrap();
    functions.iter().filter(|f| f["compiled_program"]["inputs_with_the_same_answer"] == 7777).map(|f| f["function"].as_str().unwrap()).collect()
}

const CODE: &str = "// a comment
fn inner(a: Int) -> Int
  requires 0 <= a <= 100
  ensures result == a * 2
{ return a + a }
fn outer(a: Int) -> Int
  requires 0 <= a <= 50
  ensures result == a * 4
{ return inner(inner(a)) }
fn alone(a: Int) -> Int
  ensures result == a
{ return a }
";

#[test]
fn only_what_a_change_affects_is_checked_again() {
    let p = Place::new("reuse");
    p.write(CODE);
    assert!(reused(&p.check(&[])).is_empty());
    for (from, to, expected) in [
        ("", "", vec!["inner", "outer", "alone"]),
        // Layout, comments and moving code down do not matter.
        ("// a comment", "// another\n\n", vec!["inner", "outer", "alone"]),
        // Its own code changed.
        ("{ return a }", "{ return a + 0 }", vec!["inner", "outer"]),
        // The tests of `outer` ran the old code of `inner`, so they are repeated.
        ("a + a", "a * 2", vec!["alone"]),
        ("ensures result == a * 2", "ensures result == 2 * a", vec!["alone"]),
        ("requires 0 <= a <= 50", "requires 0 <= a <= 49", vec!["inner", "alone"]),
    ] {
        p.write(CODE);
        p.check(&["--fresh"]);
        p.mark();
        p.write(&CODE.replacen(from, to, 1));
        assert_eq!(reused(&p.check(&[])), expected, "{from} -> {to}");
    }
    p.write(CODE);
    p.check(&[]);
    p.mark();
    assert!(reused(&p.check(&["--fresh"])).is_empty());
}

/// The proof of a caller depends on the contract it uses, not on the code behind it.
#[test]
fn a_proof_survives_a_change_in_called_code() {
    let p = Place::new("proof");
    p.write(CODE);
    p.check(&[]);
    let before = p.saved()["answers"].as_object().unwrap().clone();
    p.write(&CODE.replace("a + a", "a * 2"));
    p.check(&[]);
    let after = p.saved()["answers"].as_object().unwrap().clone();
    assert_eq!(after.keys().filter(|k| before.contains_key(*k)).count(), 2, "only `inner` needs a new proof");
}

#[test]
fn a_change_that_breaks_a_rule_is_never_hidden_by_saved_results() {
    let p = Place::new("broken");
    p.write(CODE);
    p.check(&[]);
    p.write(&CODE.replace("a + a", "a + a + 1"));
    let report = p.check(&[]);
    assert_eq!(report["functions"][0]["result"], "failed");
    assert_eq!(report["functions"][1]["result"], "not checked");
    assert_eq!(report["functions"][2]["result"], "proved");
    // Failures are not saved, so they are found again.
    assert_eq!(p.check(&[])["functions"][0]["result"], "failed");
}

#[test]
fn damaged_saved_results_are_ignored() {
    let p = Place::new("damaged");
    p.write(CODE);
    p.check(&[]);
    std::fs::write(p.0.join("p/.kavach/results.json"), "{\"answers\": 5").unwrap();
    assert_eq!(p.check(&[])["functions"][0]["result"], "proved");
}

#[test]
fn five_failed_versions_stop_the_loop() {
    let p = Place::new("attempts");
    let version = |n: usize| format!("fn f(a: Int) -> Int\n  requires 0 <= a <= 100\n  ensures result == a\n{{ return a + {n} }}");
    for n in 1..=5 {
        p.write(&version(n));
        let f = p.check(&[])["functions"][0].clone();
        assert_eq!(f["failed_attempts"], n);
        assert_eq!(f["next"].as_str().unwrap().starts_with("Stop. 5 attempts failed"), n == 5, "{f}");
        // The same code again is not another attempt.
        assert_eq!(p.check(&[])["functions"][0]["failed_attempts"], n);
    }
    // Even correct code now waits for a person.
    p.write(&version(0));
    let report = p.check(&[]);
    assert_eq!((&report["functions"][0]["result"], &report["functions"][0]["failed_attempts"]), (&"not checked".into(), &5.into()));
    assert!(report["functions"][0]["next"].as_str().unwrap().starts_with("Stop."));
    assert_eq!(report["ok"], false);
}

#[test]
fn passing_resets_the_count() {
    let p = Place::new("reset");
    p.write(&CODE.replace("a + a", "a"));
    assert_eq!(p.check(&[])["functions"][0]["failed_attempts"], 1);
    p.write(CODE);
    assert_eq!(p.check(&[])["functions"][0]["failed_attempts"], 0);
}
