use kavach_check::check_source;
use std::path::PathBuf;

#[test]
fn every_example_type_checks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut count = 0;
    for group in ["accept", "reject"] {
        let mut dirs: Vec<_> = std::fs::read_dir(root.join(group))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        dirs.sort();
        for d in dirs {
            let path = d.join("main.kv");
            let src = std::fs::read_to_string(&path).unwrap();
            let diags = check_source(&src);
            let rendered: Vec<String> = diags
                .iter()
                .map(|x| x.render(&path.display().to_string(), &src))
                .collect();
            assert!(rendered.is_empty(), "{}", rendered.join("\n"));
            count += 1;
        }
    }
    assert_eq!(count, 30);
}
