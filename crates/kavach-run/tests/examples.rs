mod common;

use common::{compile, copy_dir, run_with, scratch};
use kavach_perm::Manifest;
use kavach_run::Outcome;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use toml::de::{DeTable, DeValue};

fn table(text: &str) -> Vec<(String, String)> {
    let t = DeTable::parse(text).unwrap();
    let mut out = Vec::new();
    flatten("", t.get_ref(), &mut out);
    out
}

fn flatten(prefix: &str, t: &DeTable<'_>, out: &mut Vec<(String, String)>) {
    for (k, v) in t.iter() {
        let key = format!("{prefix}{}", k.get_ref());
        match v.get_ref() {
            DeValue::Table(inner) => flatten(&format!("{key}."), inner, out),
            DeValue::String(s) => out.push((key, s.to_string())),
            DeValue::Integer(i) => out.push((key, i.to_string())),
            other => panic!("unexpected value {other:?}"),
        }
    }
}

fn get<'a>(t: &'a [(String, String)], k: &str) -> Option<&'a str> {
    t.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
}

fn serve_fixed(address: &str, path: &str, status: &str, body: &str) {
    let port = address.rsplit(':').next().unwrap();
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind test server");
    let (path, status, body) = (path.to_string(), status.to_string(), body.to_string());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut s = stream.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let ok = req.starts_with(&format!("GET {path} HTTP/1.1\r\n"));
            let (code, text) = if ok {
                (status.as_str(), body.as_str())
            } else {
                ("400", "bad request")
            };
            let _ = write!(
                s,
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
}

fn run_example(dir: &Path) {
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    let expected = table(&std::fs::read_to_string(dir.join("expected.toml")).unwrap());
    let work = scratch(&format!("examples/{name}"));
    copy_dir(dir, &work);
    let source = std::fs::read_to_string(work.join("main.kv")).unwrap();
    let manifest =
        Manifest::parse(&std::fs::read_to_string(work.join("kavach.toml")).unwrap()).unwrap();
    let wasm = compile(&source, &manifest);
    if let Some(address) = get(&expected, "server.address") {
        serve_fixed(
            address,
            get(&expected, "server.path").unwrap(),
            get(&expected, "server.status").unwrap(),
            get(&expected, "server.body").unwrap(),
        );
    }
    let env: Vec<(String, String)> = expected
        .iter()
        .filter_map(|(k, v)| k.strip_prefix("env.").map(|k| (k.to_string(), v.clone())))
        .collect();
    let stdin = get(&expected, "stdin").unwrap_or("").to_string();
    let seed = get(&expected, "seed").map(|s| s.parse::<u64>().unwrap());
    let r = run_with(&wasm, &manifest, &work, |o| {
        o.env = env;
        o.stdin = Box::new(std::io::Cursor::new(stdin.into_bytes()));
        o.seed = seed.or(Some(1));
    });
    let code: i32 = get(&expected, "exit_code").unwrap().parse().unwrap();
    assert_eq!(r.outcome.exit_code(), code, "{name}: {:?}", r.outcome);
    assert_eq!(
        r.stdout,
        get(&expected, "stdout").unwrap(),
        "{name}: stdout"
    );
    for (k, v) in &expected {
        if let Some(file) = k.strip_prefix("files_after.") {
            let got = std::fs::read_to_string(work.join(file.trim_matches('"'))).unwrap();
            assert_eq!(&got, v, "{name}: {file}");
        }
    }
    if code == 0 {
        assert_eq!(r.outcome, Outcome::Ok);
    }
}

#[test]
fn every_accept_example_runs_as_expected() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/accept");
    let mut dirs: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.sort();
    assert_eq!(dirs.len(), 17);
    for d in dirs {
        run_example(&d);
    }
}
