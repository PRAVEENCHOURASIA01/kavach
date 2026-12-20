use kavach_syntax::format::{FormatError, format_source};
use kavach_syntax::parse;
use std::path::PathBuf;

fn example_sources() -> Vec<(PathBuf, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut out = Vec::new();
    for group in ["accept", "reject"] {
        let mut dirs: Vec<_> = std::fs::read_dir(root.join(group))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        dirs.sort();
        for d in dirs {
            let path = d.join("main.kv");
            let src = std::fs::read_to_string(&path).unwrap();
            out.push((path, src));
        }
    }
    assert_eq!(out.len(), 30);
    out
}

#[test]
fn every_example_parses_without_diagnostics() {
    for (path, src) in example_sources() {
        let parsed = parse(&src);
        let rendered: Vec<String> = parsed
            .diagnostics
            .iter()
            .map(|d| d.render(&path.display().to_string(), &src))
            .collect();
        assert!(rendered.is_empty(), "{}", rendered.join("\n"));
    }
}

#[test]
fn every_example_is_already_canonical() {
    for (path, src) in example_sources() {
        match format_source(&src) {
            Ok(formatted) => assert_eq!(formatted, src, "{} is not canonical", path.display()),
            Err(FormatError::Syntax(_)) => panic!("{} does not parse", path.display()),
        }
    }
}
