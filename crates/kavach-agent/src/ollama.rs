use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

pub const DEFAULT_HOST: &str = "127.0.0.1:11434";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RESPONSE_LIMIT: usize = 64 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub addr: SocketAddr,
}

impl Endpoint {
    pub fn parse(text: &str) -> Result<Endpoint, String> {
        let refuse = |why: &str| {
            Err(format!(
                "refusing model host {text:?}: {why}; kavach-agent only talks to Ollama on this machine (127.0.0.1, ::1 or localhost)"
            ))
        };
        let rest = text.trim();
        let rest = rest.strip_prefix("http://").unwrap_or(rest);
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if rest.is_empty() || rest.contains(['/', '@', '?', '#']) || rest.contains("://") {
            return refuse("not a plain host:port");
        }
        let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
            match inner.split_once(']') {
                Some((h, "")) => (h, None),
                Some((h, p)) => match p.strip_prefix(':') {
                    Some(p) => (h, Some(p)),
                    None => return refuse("not a plain host:port"),
                },
                None => return refuse("not a plain host:port"),
            }
        } else {
            match rest.rsplit_once(':') {
                Some((h, p)) if !h.contains(':') => (h, Some(p)),
                Some(_) => return refuse("IPv6 addresses must be written in brackets"),
                None => (rest, None),
            }
        };
        let port = match port {
            None => 11434,
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                match p.parse::<u16>() {
                    Ok(n) if n > 0 => n,
                    _ => return refuse("bad port"),
                }
            }
            Some(_) => return refuse("bad port"),
        };
        let ip = if host == "localhost" {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            match canonical_ip(host) {
                Some(ip) => ip,
                None => {
                    return refuse(
                        "the host must be a loopback IP address or localhost; names are never resolved",
                    );
                }
            }
        };
        if !ip.is_loopback() {
            return refuse("not a loopback address");
        }
        Ok(Endpoint {
            addr: SocketAddr::new(ip, port),
        })
    }

    pub fn from_env() -> Result<Endpoint, String> {
        match std::env::var("OLLAMA_HOST") {
            Ok(v) if !v.trim().is_empty() => Endpoint::parse(&v),
            _ => Endpoint::parse(DEFAULT_HOST),
        }
    }
}

fn canonical_ip(host: &str) -> Option<IpAddr> {
    let ip: IpAddr = host.parse().ok()?;
    if ip.to_string() == host {
        Some(ip)
    } else {
        None
    }
}

pub fn post(
    endpoint: &Endpoint,
    path: &str,
    body: &str,
    timeout: Duration,
) -> Result<String, String> {
    if !endpoint.addr.ip().is_loopback() {
        return Err("internal error: non-loopback endpoint".into());
    }
    let mut stream = TcpStream::connect_timeout(&endpoint.addr, CONNECT_TIMEOUT).map_err(|e| {
        format!(
            "cannot reach Ollama at {}: {e}; is `ollama serve` running?",
            endpoint.addr
        )
    })?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        endpoint.addr,
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("writing to Ollama: {e}"))?;
    let mut raw = Vec::new();
    stream
        .take(RESPONSE_LIMIT as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("reading from Ollama: {e}"))?;
    if raw.len() > RESPONSE_LIMIT {
        return Err("Ollama response too large".into());
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("malformed HTTP response from Ollama")?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut body = raw[split + 4..].to_vec();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("malformed HTTP status from Ollama")?;
    let chunked = head.lines().any(|l| {
        l.to_ascii_lowercase().starts_with("transfer-encoding:")
            && l.to_ascii_lowercase().contains("chunked")
    });
    if chunked {
        body = dechunk(&body)?;
    }
    let text = String::from_utf8(body).map_err(|_| "Ollama response is not UTF-8")?;
    if status != 200 {
        return Err(format!("Ollama returned HTTP {status}: {}", text.trim()));
    }
    Ok(text)
}

fn dechunk(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("malformed chunked response")?;
        let size_text = String::from_utf8_lossy(&data[..line_end]);
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| "malformed chunk size")?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if data.len() < size + 2 {
            return Err("truncated chunked response".into());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

#[derive(Debug, Clone)]
pub struct Message {
    pub role: &'static str,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub seed: u64,
    pub temperature: f64,
    pub num_ctx: u64,
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            seed: 0,
            temperature: 0.0,
            num_ctx: 8192,
            timeout: Duration::from_secs(900),
        }
    }
}

pub struct Reply {
    pub request: String,
    pub raw: String,
    pub content: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub elapsed: Duration,
}

pub fn chat_request(model: &str, messages: &[Message], options: &Options) -> String {
    let messages: Vec<Value> = messages
        .iter()
        .map(|m| json!({"role": m.role, "content": m.content}))
        .collect();
    let body = json!({
        "model": model,
        "messages": messages,
        "stream": false,
        "options": {
            "seed": options.seed,
            "temperature": options.temperature,
            "num_ctx": options.num_ctx,
        },
    });
    serde_json::to_string_pretty(&body).expect("JSON values always serialise")
}

pub fn chat(
    endpoint: &Endpoint,
    model: &str,
    messages: &[Message],
    options: &Options,
) -> Result<Reply, String> {
    let request = chat_request(model, messages, options);
    let started = Instant::now();
    let raw = post(endpoint, "/api/chat", &request, options.timeout)?;
    let elapsed = started.elapsed();
    let value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Ollama sent invalid JSON: {e}"))?;
    if let Some(err) = value.get("error").and_then(Value::as_str) {
        return Err(format!("Ollama error: {err}"));
    }
    let content = value
        .pointer("/message/content")
        .and_then(Value::as_str)
        .ok_or("Ollama reply has no message content")?
        .to_string();
    let count = |k: &str| value.get(k).and_then(Value::as_u64).unwrap_or(0);
    Ok(Reply {
        prompt_tokens: count("prompt_eval_count"),
        completion_tokens: count("eval_count"),
        request,
        raw,
        content,
        elapsed,
    })
}

pub fn count_tokens(endpoint: &Endpoint, model: &str, text: &str) -> Result<u64, String> {
    let body = json!({
        "model": model,
        "prompt": text,
        "raw": true,
        "stream": false,
        "options": {"num_predict": 1, "num_ctx": 16384},
    });
    let raw = post(
        endpoint,
        "/api/generate",
        &body.to_string(),
        Options::default().timeout,
    )?;
    let value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Ollama sent invalid JSON: {e}"))?;
    value
        .get("prompt_eval_count")
        .and_then(Value::as_u64)
        .ok_or_else(|| "Ollama did not report prompt_eval_count".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_hosts_are_accepted() {
        for ok in [
            "127.0.0.1:11434",
            "http://127.0.0.1:11434",
            "http://127.0.0.1:11434/",
            "localhost",
            "localhost:9999",
            "127.0.0.2:80",
            "[::1]:11434",
            "[::1]",
        ] {
            let e = Endpoint::parse(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
            assert!(e.addr.ip().is_loopback(), "{ok}");
        }
        for bad in [
            "example.com:11434",
            "http://example.com",
            "localhost.evil.com:11434",
            "10.0.0.1:11434",
            "0.0.0.0:11434",
            "192.168.1.5",
            "2130706433:11434",
            "127.1:11434",
            "0x7f.0.0.1:11434",
            "https://127.0.0.1:11434",
            "http://user@127.0.0.1:11434",
            "127.0.0.1:11434/api",
            "[2001:db8::1]:11434",
            "::1",
            "127.0.0.1:0",
            "127.0.0.1:99999",
            "",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad} was accepted");
        }
    }

    #[test]
    fn chunked_bodies_decode() {
        assert_eq!(
            dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap(),
            b"abcde"
        );
        assert!(dechunk(b"5\r\nab").is_err());
    }
}
