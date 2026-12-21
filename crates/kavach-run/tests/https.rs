mod common;

use common::{compile, manifest, run_with, scratch};
use kavach_run::Outcome;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

struct Pki {
    root: Vec<u8>,
    chain: Vec<CertificateDer<'static>>,
    key: Vec<u8>,
}

fn pki(name: &str) -> Pki {
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.distinguished_name
        .push(DnType::CommonName, "Kavach test root");
    let issuer = CertifiedIssuer::self_signed(ca, KeyPair::generate().unwrap()).unwrap();
    let leaf_key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec![name.to_string()])
        .unwrap()
        .signed_by(&leaf_key, &issuer)
        .unwrap();
    Pki {
        root: issuer.as_ref().der().to_vec(),
        chain: vec![leaf.der().clone()],
        key: leaf_key.serialize_der(),
    }
}

type Seen = Arc<Mutex<Vec<String>>>;

fn read_request(s: &mut impl Read) -> Option<String> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map_or(0, |v| v.trim().parse::<usize>().unwrap());
            if raw.len() >= end + 4 + length {
                return Some(String::from_utf8_lossy(&raw).into_owned());
            }
        }
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return None,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
    }
}

fn tls_server(p: &Pki, response: &'static str, close_notify: bool) -> (u16, Seen) {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(p.key.clone()));
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(p.chain.clone(), key)
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let conn = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, tcp);
            let Some(req) = read_request(&mut tls) else {
                continue;
            };
            log.lock().unwrap().push(req);
            let _ = tls.write_all(response.as_bytes());
            if close_notify {
                tls.conn.send_close_notify();
            }
            let _ = tls.flush();
        }
    });
    (port, seen)
}

fn plain_server(response: &'static str) -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for mut tcp in listener.incoming().flatten() {
            let Some(req) = read_request(&mut tcp) else {
                continue;
            };
            log.lock().unwrap().push(req);
            let _ = tcp.write_all(response.as_bytes());
        }
    });
    (port, seen)
}

const HELPERS: &str = r#"
fn show(e: Error) -> Str {
    match e {
        NotFound(m) => "not found: " ++ m,
        Denied(m) => "denied: " ++ m,
        IoError(m) => "io: " ++ m,
        NetError(m) => "net: " ++ m,
        BadInput(m) => "bad input: " ++ m,
    }
}

fn header(r: HttpResponse, name: Str) -> Str {
    match map.get(r.headers, name) {
        Some(v) => v,
        None => "-",
    }
}

fn report(r: Result<HttpResponse, Error>) -> Unit needs stdout {
    match r {
        Ok(resp) => {
            stdout.println(int.to_str(resp.status) ++ " [" ++ resp.body ++ "]");
            stdout.println(str.join(map.keys(resp.headers), ","));
            stdout.println(header(resp, "x-request-id") ++ " | " ++ header(resp, "set-cookie"));
        }
        Err(e) => stdout.println(show(e)),
    }
}
"#;

fn run(port: u16, body: &str, roots: Vec<Vec<u8>>) -> String {
    let source = format!("{HELPERS}\n{body}").replace("{PORT}", &port.to_string());
    let m = manifest(&format!(
        "net_connect = [\"localhost:{port}\"]\nstdout = true"
    ));
    let wasm = compile(&source, &m);
    let root = scratch(&format!("https/{port}"));
    let r = run_with(&wasm, &m, &root, |o| o.tls_roots = roots);
    assert_eq!(r.outcome, Outcome::Ok, "{}", r.stdout);
    r.stdout
}

const PUT: &str = r#"
fn main() -> Unit needs net.connect("localhost:{PORT}"), stdout {
    let h = map.set(map.set(map.empty(), "Authorization", "Bearer t0k"), "Accept", "application/json");
    report(net.request("PUT", "https://localhost:{PORT}/v1/items/7?x=1", h, "{\"n\": 1}"));
}
"#;

const REPLY: &str = "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-Request-Id: abc\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";

#[test]
fn https_sends_method_headers_and_body_and_reads_response_headers() {
    let p = pki("localhost");
    let (port, seen) = tls_server(&p, REPLY, true);
    let out = run(port, PUT, vec![p.root.clone()]);
    assert_eq!(
        out,
        "201 [{\"ok\":true}]\ncontent-length,content-type,set-cookie,x-request-id\nabc | a=1, b=2\n"
    );
    let req = seen.lock().unwrap()[0].clone();
    let lines: Vec<&str> = req.split("\r\n").collect();
    assert_eq!(lines[0], "PUT /v1/items/7?x=1 HTTP/1.1");
    for want in [
        format!("Host: localhost:{port}"),
        "Accept: application/json".to_string(),
        "Authorization: Bearer t0k".to_string(),
        "Content-Length: 8".to_string(),
        "Connection: close".to_string(),
    ] {
        assert!(
            lines.contains(&want.as_str()),
            "{want} missing from {req:?}"
        );
    }
    assert!(req.ends_with("\r\n\r\n{\"n\": 1}"), "{req:?}");
}

#[test]
fn https_refuses_an_unknown_issuer_and_a_certificate_for_another_name() {
    let p = pki("localhost");
    let (port, seen) = tls_server(&p, REPLY, true);
    let out = run(port, PUT, Vec::new());
    assert!(
        out.starts_with(&format!(
            "net: HTTPS request to localhost:{port} failed: invalid peer certificate: UnknownIssuer"
        )),
        "{out}"
    );
    let other = pki("api.example.com");
    let (port2, seen2) = tls_server(&other, REPLY, true);
    let out = run(port2, PUT, vec![other.root.clone()]);
    assert!(
        out.starts_with(&format!(
            "net: HTTPS request to localhost:{port2} failed: invalid peer certificate: certificate not valid for name"
        )),
        "{out}"
    );
    assert!(seen.lock().unwrap().is_empty());
    assert!(seen2.lock().unwrap().is_empty());
}

#[test]
fn a_tls_body_cut_off_without_close_notify_is_refused_unless_its_length_is_known() {
    let get = r#"
fn main() -> Unit needs net.connect("localhost:{PORT}"), stdout {
    report(net.http_get("https://localhost:{PORT}/"));
}
"#;
    let p = pki("localhost");
    let unframed = "HTTP/1.1 200 OK\r\nX-Request-Id: u\r\n\r\npartial";
    let (port, _) = tls_server(&p, unframed, false);
    assert_eq!(
        run(port, get, vec![p.root.clone()]),
        "net: the server closed the connection without ending TLS properly, so the response may be cut short\n"
    );
    let (port, _) = tls_server(&p, unframed, true);
    assert_eq!(
        run(port, get, vec![p.root.clone()]),
        "200 [partial]\nx-request-id\nu | -\n"
    );
    let framed = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nfull";
    let (port, _) = tls_server(&p, framed, false);
    assert_eq!(
        run(port, get, vec![p.root.clone()]),
        "200 [full]\ncontent-length\n- | -\n"
    );
}

#[test]
fn bad_methods_and_headers_are_refused_before_connecting() {
    let body = r#"
fn try(method: Str, name: Str, value: Str) -> Unit needs net.connect("localhost:{PORT}"), stdout {
    report(net.request(method, "http://localhost:{PORT}/", map.set(map.empty(), name, value), ""));
}

fn main() -> Unit needs net.connect("localhost:{PORT}"), stdout {
    try("get", "Accept", "*/*");
    try("CONNECT", "Accept", "*/*");
    try("GET", "Bad Name", "x");
    try("GET", "X-Note", "a\r\nInjected: yes");
    try("GET", "host", "evil.example");
    try("POST", "Content-Length", "0");
    try("GET", "Transfer-Encoding", "chunked");
}
"#;
    let (port, seen) = plain_server(REPLY);
    let out = run(port, body, Vec::new());
    let methods = "use one of GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS";
    assert_eq!(
        out,
        format!(
            "bad input: `get` is not a supported HTTP method; {methods}\n\
             bad input: `CONNECT` is not a supported HTTP method; {methods}\n\
             bad input: `Bad Name` is not a valid HTTP header name\n\
             bad input: the value of header `X-Note` contains a control character\n\
             bad input: the runtime sets the `host` header itself; leave it out\n\
             bad input: the runtime sets the `Content-Length` header itself; leave it out\n\
             bad input: the runtime sets the `Transfer-Encoding` header itself; leave it out\n"
        )
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn plain_http_uses_the_same_request_and_response_rules() {
    let body = r#"
fn main() -> Unit needs net.connect("localhost:{PORT}"), stdout {
    let h = map.set(map.empty(), "User-Agent", "report-bot/1.0");
    report(net.request("DELETE", "http://localhost:{PORT}/items/3", h, ""));
    report(net.request("HEAD", "http://localhost:{PORT}/items/3", map.empty(), ""));
    report(net.http_post("http://localhost:{PORT}/notes", "hello"));
}
"#;
    let (port, seen) = plain_server(
        "HTTP/1.1 200 OK\r\nX-Request-Id: p\r\nContent-Length: 5\r\nConnection: close\r\n\r\nfives",
    );
    let out = run(port, body, Vec::new());
    let keys = "connection,content-length,x-request-id";
    assert_eq!(
        out,
        format!("200 [fives]\n{keys}\np | -\n200 []\n{keys}\np | -\n200 [fives]\n{keys}\np | -\n")
    );
    let seen = seen.lock().unwrap();
    let delete = &seen[0];
    assert!(
        delete.starts_with("DELETE /items/3 HTTP/1.1\r\n"),
        "{delete:?}"
    );
    assert!(
        delete.contains("\r\nUser-Agent: report-bot/1.0\r\n"),
        "{delete:?}"
    );
    assert!(!delete.contains("User-Agent: kavach"), "{delete:?}");
    assert!(!delete.contains("Content-Length"), "{delete:?}");
    assert!(seen[1].starts_with("HEAD /items/3 HTTP/1.1\r\n"));
    assert!(seen[1].contains(&format!("\r\nHost: localhost:{port}\r\n")));
    let post = &seen[2];
    assert!(post.starts_with("POST /notes HTTP/1.1\r\n"), "{post:?}");
    assert!(post.contains("\r\nContent-Type: text/plain; charset=utf-8\r\n"));
    assert!(post.contains("\r\nUser-Agent: kavach\r\n"));
    assert!(
        post.ends_with("\r\nContent-Length: 5\r\n\r\nhello"),
        "{post:?}"
    );
}
