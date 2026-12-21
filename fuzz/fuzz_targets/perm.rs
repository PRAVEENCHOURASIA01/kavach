#![no_main]

use kavach_perm::{
    Kind, Manifest, Permission, check_canonical_path, check_host, literal_resource,
    normalize_path, parse_url,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(u) = parse_url(s) {
        let scheme = if u.tls { "https://" } else { "http://" };
        assert!(s.starts_with(scheme), "{s:?}");
        assert!(check_host(&u.host).is_ok(), "{s:?}");
        assert!(u.port >= 1);
        assert!(u.path_and_query.starts_with('/'));
        assert!(!s.contains('#') && !s.contains('\\') && !s.contains(' '), "{s:?}");
        let authority = s[scheme.len()..].split(['/', '?']).next().unwrap();
        assert!(!authority.contains('@'), "{s:?}");
        if !authority.contains(':') {
            assert_eq!(u.port, if u.tls { 443 } else { 80 }, "{s:?}");
        }
        let again = parse_url(&format!("{scheme}{}:{}{}", u.host, u.port, u.path_and_query));
        assert_eq!(again.as_ref(), Ok(&u), "{s:?}");
    }
    if let Ok(n) = normalize_path(s) {
        assert_eq!(normalize_path(&n).as_deref(), Ok(n.as_str()), "{s:?}");
        assert!(check_canonical_path(&n).is_ok(), "{s:?}");
        assert!(!n.split('/').any(|c| c == ".."), "{s:?}");
        for kind in [Kind::FsRead, Kind::FsWrite] {
            let q = literal_resource(kind, s).unwrap();
            let p = Permission::new(kind, Some(&n)).unwrap();
            assert!(p.covers(&q) && q.covers(&p), "{s:?}");
        }
    }
    if let Ok(m) = Manifest::parse(s) {
        for g in &m.grants {
            let again = Permission::new(g.kind, g.arg.as_deref());
            assert_eq!(again.as_ref(), Ok(g), "{s:?}");
        }
    }
});
