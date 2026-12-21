use kavach_perm::*;

fn p(kind: Kind, arg: &str) -> Permission {
    Permission::new(kind, Some(arg)).unwrap()
}

#[test]
fn path_coverage_is_by_whole_components() {
    assert!(path_covers("./data", "./data"));
    assert!(path_covers("./data", "./data/a/b.txt"));
    assert!(!path_covers("./data", "./database"));
    assert!(!path_covers("./data", "./database/x"));
    assert!(!path_covers("./data/a", "./data"));
    assert!(path_covers(".", "./anything/at/all"));
    assert!(path_covers("/", "/etc/passwd"));
    assert!(!path_covers(".", "/etc/passwd"));
    assert!(!path_covers("/", "./data"));
    assert!(path_covers("/tmp", "/tmp/x"));
    assert!(!path_covers("/tmp", "/tmpfoo"));
}

#[test]
fn normalization_resolves_dots_lexically() {
    assert_eq!(normalize_path("./data/../.env").unwrap(), "./.env");
    assert_eq!(normalize_path("./data/./a//b/").unwrap(), "./data/a/b");
    assert_eq!(normalize_path("./a/b/../../c").unwrap(), "./c");
    assert_eq!(normalize_path("./a/..").unwrap(), ".");
    assert_eq!(normalize_path(".").unwrap(), ".");
    assert_eq!(normalize_path("/a/../b").unwrap(), "/b");
    assert_eq!(normalize_path("/").unwrap(), "/");
}

#[test]
fn normalization_rejects_escapes_and_odd_paths() {
    let class = |s: &str| normalize_path(s).unwrap_err().class;
    assert_eq!(class("../x"), ErrorClass::EscapesRoot);
    assert_eq!(class(".."), ErrorClass::EscapesRoot);
    assert_eq!(class("./data/../../x"), ErrorClass::EscapesRoot);
    assert_eq!(class("./a/../../../etc/passwd"), ErrorClass::EscapesRoot);
    assert_eq!(class("/.."), ErrorClass::EscapesRoot);
    assert_eq!(class("data/x"), ErrorClass::NonCanonical);
    assert_eq!(class(""), ErrorClass::NonCanonical);
    assert_eq!(class("./data\\..\\secret"), ErrorClass::NonCanonical);
    assert_eq!(class("./data/x\0../../etc"), ErrorClass::NonCanonical);
    assert_eq!(class("./a\nb"), ErrorClass::NonCanonical);
    assert_eq!(class("~/x"), ErrorClass::NonCanonical);
}

#[test]
fn canonical_paths_for_needs() {
    for ok in [".", "./data", "./data/a.txt", "/", "/tmp/x"] {
        assert!(check_canonical_path(ok).is_ok(), "{ok}");
    }
    for (bad, fix) in [
        ("./data/", "./data"),
        ("./a//b", "./a/b"),
        ("./a/./b", "./a/b"),
        ("./a/../b", "./b"),
        ("data", "./data"),
        ("./", "."),
    ] {
        let e = check_canonical_path(bad).unwrap_err();
        assert_eq!(e.class, ErrorClass::NonCanonical, "{bad}");
        assert_eq!(e.suggestion.unwrap(), format!("write \"{fix}\""), "{bad}");
    }
    assert_eq!(
        check_canonical_path("../other").unwrap_err().class,
        ErrorClass::EscapesRoot
    );
}

#[test]
fn hosts() {
    for ok in [
        "localhost",
        "api.example.com",
        "a-b.c0",
        "127.0.0.1",
        "0.0.0.0",
        "255.255.255.255",
        "x1.example.org",
    ] {
        assert!(check_host(ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "API.example.com",
        "example.com.",
        "-a.com",
        "a-.com",
        "a..com",
        "2130706433",
        "0x7f000001",
        "0x7f.0.0.1",
        "127.1",
        "127.0.0.01",
        "256.0.0.1",
        "1.2.3.4.5",
        "exa_mple.com",
        "例え.jp",
        "xn--r8jz45g.jp.123",
    ] {
        assert!(check_host(bad).is_err(), "{bad}");
    }
}

#[test]
fn host_and_port_literals() {
    assert!(check_host_port("localhost:8080").is_ok());
    assert!(check_host_port("10.0.0.1:65535").is_ok());
    for bad in [
        "localhost",
        "localhost:",
        "localhost:0",
        "localhost:65536",
        "localhost:080",
        "localhost:http",
        "Localhost:80",
        "[::1]:80",
        "*.example.com:80",
    ] {
        assert!(check_host_port(bad).is_err(), "{bad}");
    }
    assert_eq!(
        check_host_port("API.Example.com:80")
            .unwrap_err()
            .suggestion
            .unwrap(),
        "write \"api.example.com:80\""
    );
}

#[test]
fn urls_parse_strictly() {
    let u = parse_url("http://localhost:8080/a/b?c=1").unwrap();
    assert_eq!(
        (u.host.as_str(), u.port, u.path_and_query.as_str()),
        ("localhost", 8080, "/a/b?c=1")
    );
    let u = parse_url("https://api.example.com/v1?x=1").unwrap();
    assert_eq!(
        (u.tls, u.host.as_str(), u.port, u.path_and_query.as_str()),
        (true, "api.example.com", 443, "/v1?x=1")
    );
    let u = parse_url("https://api.example.com:8443").unwrap();
    assert_eq!((u.tls, u.port), (true, 8443));
    assert!(!parse_url("http://api.example.com").unwrap().tls);
    let u = parse_url("http://API.Example.com").unwrap();
    assert_eq!(
        (u.host.as_str(), u.port, u.path_and_query.as_str()),
        ("api.example.com", 80, "/")
    );
    let u = parse_url("http://example.com?q=1").unwrap();
    assert_eq!(u.path_and_query, "/?q=1");
    let u = parse_url("http://example.com/x@y").unwrap();
    assert_eq!(u.host, "example.com");
    for bad in [
        "HTTPS://example.com/",
        "https:/example.com/",
        "HTTP://example.com/",
        "ftp://example.com/",
        "//example.com/",
        "example.com",
        "http://",
        "http:///x",
        "http://user@example.com/",
        "http://api.example.com@evil.io/",
        "http://evil.io#@api.example.com/",
        "http://evil.io\\@api.example.com/",
        "http://evil.io\\.api.example.com/",
        "http://api%2eexample.com/",
        "http://[::1]/",
        "http://2130706433/",
        "http://0x7f.0.0.1/",
        "http://127.1/",
        "http://example.com./",
        "http://example.com:/",
        "http://example.com:0/",
        "http://example.com:99999/",
        "http://example.com:08080/",
        "http://exa mple.com/",
        "http://example.com/a b",
        "http://example.com/\n",
        "http://ex\u{0430}mple.com/",
    ] {
        assert!(parse_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn literal_resources() {
    assert_eq!(
        literal_resource(Kind::FsRead, "./data/../.env").unwrap(),
        p(Kind::FsRead, "./.env")
    );
    assert_eq!(
        literal_resource(Kind::NetConnect, "http://api.example.com.evil.io/data").unwrap(),
        p(Kind::NetConnect, "api.example.com.evil.io:80")
    );
    assert_eq!(
        literal_resource(Kind::NetConnect, "http://x.io/a")
            .unwrap()
            .to_string(),
        "net.connect(\"x.io:80\")"
    );
    assert_eq!(
        literal_resource(Kind::NetConnect, "http://a@b.io/")
            .unwrap_err()
            .class,
        ErrorClass::InvalidUrl
    );
    assert_eq!(
        literal_resource(Kind::EnvRead, "home")
            .unwrap_err()
            .suggestion
            .unwrap(),
        "write \"HOME\""
    );
}

#[test]
fn coverage_and_missing() {
    let granted = vec![
        p(Kind::FsRead, "./data"),
        p(Kind::NetConnect, "localhost:8080"),
        p(Kind::EnvRead, "APP_MODE"),
        Permission::nullary(Kind::Stdout),
    ];
    assert!(covered(&p(Kind::FsRead, "./data/x"), &granted));
    assert!(!covered(&p(Kind::FsWrite, "./data/x"), &granted));
    assert!(!covered(&p(Kind::NetConnect, "localhost:8081"), &granted));
    assert!(!covered(&p(Kind::EnvRead, "APP_MODE_X"), &granted));
    assert!(!covered(&Permission::nullary(Kind::Stdin), &granted));
    let need = vec![
        p(Kind::FsRead, "./data/a"),
        p(Kind::FsRead, "./database"),
        Permission::nullary(Kind::Clock),
        p(Kind::FsRead, "./database"),
    ];
    assert_eq!(
        missing(&need, &granted),
        vec![
            p(Kind::FsRead, "./database"),
            Permission::nullary(Kind::Clock)
        ]
    );
    assert!(equivalent(
        &[p(Kind::FsRead, "./a"), p(Kind::FsRead, "./a/b")],
        &[p(Kind::FsRead, "./a")]
    ));
    assert!(!equivalent(&[p(Kind::FsRead, "./a")], &[]));
}

#[test]
fn permission_arity() {
    assert_eq!(
        Permission::new(Kind::FsRead, None).unwrap_err().class,
        ErrorClass::NonCanonical
    );
    assert_eq!(
        Permission::new(Kind::Stdout, Some("x")).unwrap_err().class,
        ErrorClass::NonCanonical
    );
    assert_eq!(
        Permission::parse_parts("process.spawn", None)
            .unwrap_err()
            .class,
        ErrorClass::UnknownKind
    );
    assert_eq!(
        Permission::parse_parts("fs.delete", Some("./x"))
            .unwrap_err()
            .class,
        ErrorClass::UnknownKind
    );
}

#[test]
fn manifest_full() {
    let m = Manifest::parse(
        "[package]\nname = \"demo\"\n\n[permissions]\nfs_read = [\"./data\", \"/tmp\"]\nfs_write = [\"./out\"]\nnet_connect = [\"localhost:8080\"]\nenv_read = [\"APP_MODE\"]\nclock = false\nrandom = true\nstdout = true\nstdin = false\n",
    )
    .unwrap();
    assert_eq!(m.name, "demo");
    let shown: Vec<String> = m.grants.iter().map(ToString::to_string).collect();
    assert_eq!(
        shown,
        vec![
            "env.read(\"APP_MODE\")",
            "fs.read(\"./data\")",
            "fs.read(\"/tmp\")",
            "fs.write(\"./out\")",
            "net.connect(\"localhost:8080\")",
            "random",
            "stdout",
        ]
    );
}

#[test]
fn manifest_minimal_and_inline() {
    assert!(
        Manifest::parse("[package]\nname = \"x\"\n")
            .unwrap()
            .grants
            .is_empty()
    );
    let m = Manifest::parse("package.name = \"x\"\npermissions = { stdout = true }\n").unwrap();
    assert_eq!(m.grants, vec![Permission::nullary(Kind::Stdout)]);
}

#[test]
fn manifest_errors() {
    let errs = |t: &str| Manifest::parse(t).unwrap_err();
    let one = |t: &str| {
        let e = errs(t);
        assert_eq!(e.len(), 1, "{t}: {e:?}");
        e.into_iter().next().unwrap()
    };
    let src = "[package]\nname = \"x\"\n[permissions]\nprocess_spawn = true\n";
    let e = one(src);
    assert_eq!(e.class, ErrorClass::InvalidManifest);
    assert_eq!(&src[e.span.clone()], "process_spawn");
    let src = "[package]\nname = \"x\"\n[permissions]\nfs_read = [\"../up\"]\n";
    let e = one(src);
    assert_eq!(e.class, ErrorClass::EscapesRoot);
    assert_eq!(&src[e.span.clone()], "\"../up\"");
    let e = one("[package]\nname = \"x\"\n[permissions]\nfs_read = [\"./data/\"]\n");
    assert_eq!(e.class, ErrorClass::NonCanonical);
    assert_eq!(
        one("[package]\nname = \"x\"\n[permissions]\nstdout = \"yes\"\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(
        one("[package]\nname = \"x\"\n[permissions]\nfs_read = \"./data\"\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(
        one("[package]\nname = \"x\"\n[permissions]\nfs_read = [1]\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(
        one("[permissions]\nstdout = true\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(
        one("[package]\nname = \"x\"\nversion = \"1\"\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(
        one("[package]\nname = \"x\"\n[extra]\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(
        one("[package]\nname = \"x\"\nname = \"y\"\n").class,
        ErrorClass::InvalidManifest
    );
    assert_eq!(one("[package\n").class, ErrorClass::InvalidManifest);
    assert_eq!(one("[package]\n").class, ErrorClass::InvalidManifest);
    assert_eq!(
        one("[package]\nname = \"x\"\n[permissions]\nnet_connect = [\"Evil.com:80\"]\n").class,
        ErrorClass::NonCanonical
    );
}
