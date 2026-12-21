use kavach_perm::abi::{ERR_BAD_INPUT, ERR_DENIED, ERR_NET};
use kavach_perm::parse_url;
use rustls::pki_types::{CertificateDer, ServerName};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

type Failure = (i64, String);

const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

const MANAGED_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "keep-alive",
    "proxy-connection",
];

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(String, String)],
    pub body: &'a str,
}

pub struct Settings<'a> {
    pub candidates: &'a [String],
    pub max_body: usize,
    pub timeout: Duration,
    pub extra_roots: &'a [Vec<u8>],
}

pub struct Response {
    pub status: i64,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

fn net_err(e: impl std::fmt::Display) -> Failure {
    (ERR_NET, e.to_string())
}

fn bad_input(msg: String) -> Failure {
    (ERR_BAD_INPUT, msg)
}

fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn check_request(req: &Request) -> Result<(), Failure> {
    if !METHODS.contains(&req.method) {
        return Err(bad_input(format!(
            "`{}` is not a supported HTTP method; use one of {}",
            req.method,
            METHODS.join(", ")
        )));
    }
    for (name, value) in req.headers {
        if !is_token(name) {
            return Err(bad_input(format!(
                "`{name}` is not a valid HTTP header name"
            )));
        }
        if MANAGED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            return Err(bad_input(format!(
                "the runtime sets the `{name}` header itself; leave it out"
            )));
        }
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return Err(bad_input(format!(
                "the value of header `{name}` contains a control character"
            )));
        }
    }
    Ok(())
}

fn connect(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, Failure> {
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| net_err(format!("cannot resolve {host}: {e}")))?;
    let mut last = String::from("no addresses");
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                s.set_read_timeout(Some(timeout)).map_err(net_err)?;
                s.set_write_timeout(Some(timeout)).map_err(net_err)?;
                return Ok(s);
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(net_err(format!("cannot connect to {host}:{port}: {last}")))
}

fn tls_config(extra_roots: &[Vec<u8>]) -> Result<Arc<rustls::ClientConfig>, Failure> {
    let mut roots =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for der in extra_roots {
        roots
            .add(CertificateDer::from(der.clone()))
            .map_err(|e| net_err(format!("unusable extra root certificate: {e}")))?;
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(net_err)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(Arc::new(config))
}

fn exchange<S: Read + Write>(
    s: &mut S,
    wire: &[u8],
    limit: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    s.write_all(wire)?;
    s.flush()?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        match s.read(&mut buf) {
            Ok(0) => return Ok((raw, true)),
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > limit {
                    return Err(std::io::Error::other("response is larger than the limit"));
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof && !raw.is_empty() => {
                return Ok((raw, false));
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn request(req: &Request, set: &Settings) -> Result<Response, Failure> {
    check_request(req)?;
    let u = parse_url(req.url).map_err(bad_input)?;
    let host_port = format!("{}:{}", u.host, u.port);
    if !set.candidates.iter().any(|c| c == &host_port) {
        return Err((
            ERR_DENIED,
            format!("net.connect {host_port} is not permitted"),
        ));
    }
    let default_port = if u.tls { 443 } else { 80 };
    let host_header = if u.port == default_port {
        u.host.clone()
    } else {
        host_port.clone()
    };
    let given = |name: &str| {
        req.headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n",
        req.method, u.path_and_query
    );
    if !given("user-agent") {
        head.push_str("User-Agent: kavach\r\n");
    }
    let sends_body = !req.body.is_empty() || matches!(req.method, "POST" | "PUT" | "PATCH");
    if sends_body {
        if !given("content-type") {
            head.push_str("Content-Type: text/plain; charset=utf-8\r\n");
        }
        head.push_str(&format!("Content-Length: {}\r\n", req.body.len()));
    }
    for (k, v) in req.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let mut wire = head.into_bytes();
    if sends_body {
        wire.extend_from_slice(req.body.as_bytes());
    }
    let limit = set.max_body + 64 * 1024;
    let mut tcp = connect(&u.host, u.port, set.timeout)?;
    let (raw, clean) = if u.tls {
        let name = ServerName::try_from(u.host.clone())
            .map_err(|_| net_err(format!("`{}` cannot be used as a TLS server name", u.host)))?;
        let conn =
            rustls::ClientConnection::new(tls_config(set.extra_roots)?, name).map_err(net_err)?;
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        exchange(&mut tls, &wire, limit)
            .map_err(|e| net_err(format!("HTTPS request to {host_port} failed: {e}")))?
    } else {
        exchange(&mut tcp, &wire, limit).map_err(net_err)?
    };
    parse_response(&raw, set.max_body, req.method == "HEAD", clean)
}

fn parse_response(
    raw: &[u8],
    max_body: usize,
    head_only: bool,
    clean: bool,
) -> Result<Response, Failure> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| net_err("malformed HTTP response"))?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let rest = &raw[split + 4..];
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.split(' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(net_err("malformed HTTP status line"));
    }
    let status: i64 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|s| (100..=999).contains(s))
        .ok_or_else(|| net_err("malformed HTTP status code"))?;
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    let mut chunked = false;
    let mut length = None;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        } else if k == "content-length" {
            length = Some(
                v.parse::<usize>()
                    .map_err(|_| net_err("bad Content-Length"))?,
            );
        }
        headers
            .entry(k)
            .and_modify(|e| {
                e.push_str(", ");
                e.push_str(v);
            })
            .or_insert_with(|| v.to_string());
    }
    let body = if head_only || status == 204 || status == 304 || (100..200).contains(&status) {
        Vec::new()
    } else if chunked {
        dechunk(rest)?
    } else if let Some(n) = length {
        if rest.len() < n {
            return Err(net_err("response body is shorter than its Content-Length"));
        }
        rest[..n].to_vec()
    } else if clean {
        rest.to_vec()
    } else {
        return Err(net_err(
            "the server closed the connection without ending TLS properly, so the response may be cut short",
        ));
    };
    if body.len() > max_body {
        return Err(net_err("response is larger than the limit"));
    }
    Ok(Response {
        status,
        headers: headers.into_iter().collect(),
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn dechunk(mut data: &[u8]) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| net_err("malformed chunked body"))?;
        let size_text = String::from_utf8_lossy(&data[..line_end]);
        let size_text = size_text
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        let size =
            usize::from_str_radix(&size_text, 16).map_err(|_| net_err("malformed chunk size"))?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if data.len() < size + 2 {
            return Err(net_err("truncated chunked body"));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}
