use kavach_perm::abi::{ERR_BAD_INPUT, ERR_DENIED, ERR_NET};
use kavach_perm::parse_url;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

type Failure = (i64, String);

fn net_err(e: impl std::fmt::Display) -> Failure {
    (ERR_NET, e.to_string())
}

pub fn request(
    url: &str,
    body: Option<&str>,
    candidates: &[String],
    max_body: usize,
    timeout: Duration,
) -> Result<(i64, String), Failure> {
    let u = parse_url(url).map_err(|e| (ERR_BAD_INPUT, e))?;
    let host_port = format!("{}:{}", u.host, u.port);
    if !candidates.iter().any(|c| c == &host_port) {
        return Err((
            ERR_DENIED,
            format!("net.connect {host_port} is not permitted"),
        ));
    }
    let addrs = (u.host.as_str(), u.port)
        .to_socket_addrs()
        .map_err(|e| net_err(format!("cannot resolve {}: {e}", u.host)))?;
    let mut stream = None;
    let mut last = String::from("no addresses");
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let mut stream =
        stream.ok_or_else(|| net_err(format!("cannot connect to {host_port}: {last}")))?;
    stream.set_read_timeout(Some(timeout)).map_err(net_err)?;
    stream.set_write_timeout(Some(timeout)).map_err(net_err)?;
    let host_header = if u.port == 80 {
        u.host.clone()
    } else {
        host_port.clone()
    };
    let mut req = match body {
        None => format!("GET {} HTTP/1.1\r\n", u.path_and_query),
        Some(b) => format!(
            "POST {} HTTP/1.1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n",
            u.path_and_query,
            b.len()
        ),
    };
    req.push_str(&format!(
        "Host: {host_header}\r\nConnection: close\r\nUser-Agent: kavach\r\n\r\n"
    ));
    if let Some(b) = body {
        req.push_str(b);
    }
    stream.write_all(req.as_bytes()).map_err(net_err)?;
    let limit = (max_body + 64 * 1024) as u64;
    let mut raw = Vec::new();
    stream
        .take(limit + 1)
        .read_to_end(&mut raw)
        .map_err(net_err)?;
    if raw.len() as u64 > limit {
        return Err(net_err("response is larger than the limit"));
    }
    parse_response(&raw, max_body)
}

fn parse_response(raw: &[u8], max_body: usize) -> Result<(i64, String), Failure> {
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
    let mut chunked = false;
    let mut length = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim();
            if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if k == "content-length" {
                length = Some(
                    v.parse::<usize>()
                        .map_err(|_| net_err("bad Content-Length"))?,
                );
            }
        }
    }
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(n) = length {
        if rest.len() < n {
            return Err(net_err("response body is shorter than its Content-Length"));
        }
        rest[..n].to_vec()
    } else {
        rest.to_vec()
    };
    if body.len() > max_body {
        return Err(net_err("response is larger than the limit"));
    }
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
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
