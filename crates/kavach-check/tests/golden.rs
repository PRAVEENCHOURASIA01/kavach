use kavach_check::check_source;
use std::path::PathBuf;

#[test]
fn golden_diagnostics() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let bless = std::env::var_os("BLESS").is_some();
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "kv"))
        .collect();
    cases.sort();
    assert!(!cases.is_empty());
    let mut failures = Vec::new();
    for case in &cases {
        let name = case.file_name().unwrap().to_string_lossy().to_string();
        let source = std::fs::read_to_string(case).unwrap();
        let diags = check_source(&source);
        let expected_code = name[..5].to_ascii_uppercase();
        if !diags.iter().any(|d| d.code.as_str() == expected_code) {
            failures.push(format!("{name}: expected a {expected_code} diagnostic"));
        }
        let mut actual = String::new();
        for d in &diags {
            actual.push_str(&d.render(&name, &source));
            actual.push('\n');
        }
        let out_path = case.with_extension("out");
        if bless {
            std::fs::write(&out_path, &actual).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&out_path).unwrap_or_default();
        if expected != actual {
            failures.push(format!(
                "{name}: output differs\n--- expected\n{expected}--- actual\n{actual}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
