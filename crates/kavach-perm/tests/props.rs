use kavach_perm::*;
use proptest::prelude::*;

fn raw_path() -> impl Strategy<Value = String> {
    let seg = prop::sample::select(vec!["a", "b", "ab", "data", ".", "..", ""]);
    (
        prop::sample::select(vec!["./", "/", "", "../", "."]),
        prop::collection::vec(seg, 0..8),
    )
        .prop_map(|(root, segs)| format!("{root}{}", segs.join("/")))
}

fn canonical_path() -> impl Strategy<Value = String> {
    let seg = prop::sample::select(vec!["a", "b", "ab", "data", "d.txt"]);
    (any::<bool>(), prop::collection::vec(seg, 0..5)).prop_map(|(abs, segs)| {
        match (abs, segs.is_empty()) {
            (false, true) => ".".to_string(),
            (false, false) => format!("./{}", segs.join("/")),
            (true, _) => format!("/{}", segs.join("/")),
        }
    })
}

fn escapes_by_walking(p: &str) -> Option<bool> {
    let rest = if p == "." {
        ""
    } else if let Some(r) = p.strip_prefix("./") {
        r
    } else if let Some(r) = p.strip_prefix('/') {
        r
    } else if p == ".." || p.starts_with("../") {
        return Some(true);
    } else {
        return None;
    };
    let mut depth: i32 = 0;
    for c in rest.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                depth -= 1;
                if depth < 0 {
                    return Some(true);
                }
            }
            _ => depth += 1,
        }
    }
    Some(false)
}

fn covers_by_string(p: &str, q: &str) -> bool {
    let rel = |s: &str| s == "." || s.starts_with("./");
    if rel(p) != rel(q) {
        return false;
    }
    match p {
        "." | "/" => true,
        _ => q == p || q.starts_with(&format!("{p}/")),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4096, .. ProptestConfig::default() })]

    #[test]
    fn normalize_is_idempotent_and_canonical(p in raw_path()) {
        if let Ok(n) = normalize_path(&p) {
            prop_assert_eq!(normalize_path(&n).unwrap(), n.clone());
            prop_assert!(check_canonical_path(&n).is_ok());
            prop_assert!(!n.split('/').skip(1).any(|c| c == ".." || c == "." || c.is_empty()) || n == "/");
        }
    }

    #[test]
    fn normalize_rejects_exactly_the_escapes(p in raw_path()) {
        match (escapes_by_walking(&p), normalize_path(&p)) {
            (Some(true), r) => prop_assert_eq!(r.unwrap_err().class, ErrorClass::EscapesRoot),
            (Some(false), r) => prop_assert!(r.is_ok(), "{p}: {r:?}"),
            (None, r) => prop_assert_eq!(r.unwrap_err().class, ErrorClass::NonCanonical),
        }
    }

    #[test]
    fn coverage_matches_component_model(p in canonical_path(), q in canonical_path()) {
        prop_assert_eq!(path_covers(&p, &q), covers_by_string(&p, &q), "{} {}", p, q);
    }

    #[test]
    fn coverage_is_a_partial_order(p in canonical_path(), q in canonical_path(), r in canonical_path()) {
        prop_assert!(path_covers(&p, &p));
        if path_covers(&p, &q) && path_covers(&q, &r) {
            prop_assert!(path_covers(&p, &r));
        }
        if path_covers(&p, &q) && path_covers(&q, &p) {
            prop_assert_eq!(p, q);
        }
    }

    #[test]
    fn normalized_literal_is_covered_only_inside_its_grant(raw in raw_path(), grant in canonical_path()) {
        if let Ok(n) = normalize_path(&raw) {
            let g = Permission::new(Kind::FsRead, Some(&grant)).unwrap();
            let q = literal_resource(Kind::FsRead, &raw).unwrap();
            prop_assert_eq!(g.covers(&q), covers_by_string(&grant, &n));
        }
    }

    #[test]
    fn url_parser_never_panics(s in "\\PC{0,40}") {
        let _ = parse_url(&s);
    }

    #[test]
    fn accepted_urls_are_well_formed(
        host in prop::sample::select(vec!["localhost", "a.b", "API.example.com", "127.0.0.1", "x", "1.2.3", "a..b", "a@b", "a#b", "a%2e", "[::1]", "a b", "0x7f", ""]),
        port in prop::option::of(prop::sample::select(vec!["80", "8080", "0", "65536", "080", "", "x"])),
        path in prop::sample::select(vec!["", "/", "/a", "/a?b=c", "?q", "/a#f", "/a\\b", "/@x", "/a%20b"]),
    ) {
        let s = match port {
            Some(p) => format!("http://{host}:{p}{path}"),
            None => format!("http://{host}{path}"),
        };
        if let Ok(u) = parse_url(&s) {
            prop_assert!(check_host(&u.host).is_ok());
            prop_assert!(u.port >= 1);
            prop_assert!(u.path_and_query.starts_with('/'));
            prop_assert!(!s.contains('#') && !s.contains('\\'));
            prop_assert!(!s[7..].split(['/', '?']).next().unwrap().contains('@'));
            let again = parse_url(&format!("http://{}:{}{}", u.host, u.port, u.path_and_query)).unwrap();
            prop_assert_eq!(again, u);
        }
    }
}
