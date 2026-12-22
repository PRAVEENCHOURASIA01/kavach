use kavach_check::{check_with_manifest, parse_manifest};
use kavach_syntax::span::LineIndex;
use std::path::{Path, PathBuf};
use toml::de::{DeTable, DeValue};

#[derive(Debug, PartialEq, Eq)]
struct Expected {
    code: String,
    kind: String,
    line: usize,
    column: usize,
    snippet: String,
    missing_permissions: Vec<String>,
    call_chain: Vec<String>,
}

#[derive(Debug, Clone)]
enum V {
    Str(String),
    Int(usize),
    Arr(Vec<V>),
    Table(Vec<(String, V)>),
    Other,
}

fn own(v: &DeValue<'_>) -> V {
    match v {
        DeValue::String(s) => V::Str(s.to_string()),
        DeValue::Integer(i) => V::Int(i.to_string().parse().unwrap()),
        DeValue::Array(a) => V::Arr(a.iter().map(|x| own(x.get_ref())).collect()),
        DeValue::Table(t) => V::Table(
            t.iter()
                .map(|(k, v)| (k.get_ref().to_string(), own(v.get_ref())))
                .collect(),
        ),
        _ => V::Other,
    }
}

fn get<'a>(t: &'a [(String, V)], k: &str) -> &'a V {
    &t.iter()
        .find(|(key, _)| key == k)
        .unwrap_or_else(|| panic!("missing `{k}`"))
        .1
}

fn s(v: &V) -> String {
    match v {
        V::Str(s) => s.clone(),
        other => panic!("expected string, found {other:?}"),
    }
}

fn strings(v: &V) -> Vec<String> {
    match v {
        V::Arr(a) => a.iter().map(s).collect(),
        other => panic!("expected array, found {other:?}"),
    }
}

fn expected(dir: &Path) -> (String, Vec<Expected>) {
    let text = std::fs::read_to_string(dir.join("expected.toml")).unwrap();
    let V::Table(root) = own(&DeValue::Table(DeTable::parse(&text).unwrap().into_inner())) else {
        unreachable!()
    };
    let outcome = s(get(&root, "outcome"));
    let mut out = Vec::new();
    if let Some((_, V::Arr(items))) = root.iter().find(|(k, _)| k == "diagnostics") {
        for item in items {
            let V::Table(t) = item else {
                panic!("diagnostic")
            };
            let n = |k: &str| match get(t, k) {
                V::Int(i) => *i,
                other => panic!("{k}: {other:?}"),
            };
            out.push(Expected {
                code: s(get(t, "code")),
                kind: s(get(t, "kind")),
                line: n("line"),
                column: n("column"),
                snippet: s(get(t, "snippet")),
                missing_permissions: strings(get(t, "missing_permissions")),
                call_chain: strings(get(t, "call_chain")),
            });
        }
    }
    (outcome, out)
}

#[test]
fn every_example_matches_its_expected_diagnostics() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut count = 0;
    let mut failures = Vec::new();
    for group in ["accept", "reject"] {
        let mut dirs: Vec<_> = std::fs::read_dir(root.join(group))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        dirs.sort();
        for d in dirs {
            count += 1;
            let src = std::fs::read_to_string(d.join("main.kv")).unwrap();
            let manifest_text = std::fs::read_to_string(d.join("kavach.toml")).unwrap();
            let manifest = parse_manifest(&manifest_text)
                .unwrap_or_else(|e| panic!("{}: bad manifest {e:?}", d.display()));
            let (outcome, want) = expected(&d);
            assert_eq!(outcome == "reject", group == "reject", "{}", d.display());
            let index = LineIndex::new(&src);
            let got: Vec<Expected> = check_with_manifest(&src, &manifest)
                .iter()
                .map(|x| {
                    let lc = index.line_col(x.span.start as usize);
                    Expected {
                        code: x.code.as_str().to_string(),
                        kind: x.code.kind().to_string(),
                        line: lc.line,
                        column: lc.column,
                        snippet: src[x.span.start as usize..x.span.end as usize].to_string(),
                        missing_permissions: x.missing_permissions.clone(),
                        call_chain: x.call_chain.clone(),
                    }
                })
                .collect();
            if got != want {
                failures.push(format!(
                    "{}\n  want {want:#?}\n  got  {got:#?}",
                    d.display()
                ));
            }
        }
    }
    assert_eq!(count, 32);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
