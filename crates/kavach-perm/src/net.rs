use crate::{ErrorClass, PermError, quote};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

fn is_dotted_quad(h: &str) -> bool {
    let parts: Vec<&str> = h.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 3
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'))
                && p.parse::<u16>().map(|n| n <= 255).unwrap_or(false)
        })
}

pub fn check_host(h: &str) -> Result<(), String> {
    if h.is_empty() {
        return Err("the host is empty".to_string());
    }
    if h.ends_with('.') {
        return Err(format!("host {} has a trailing dot", quote(h)));
    }
    if h.len() > 253 {
        return Err("the host is longer than 253 characters".to_string());
    }
    if is_dotted_quad(h) {
        return Ok(());
    }
    for label in h.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("host {} has an empty or over-long label", quote(h)));
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!(
                "host {} may contain only lowercase letters, digits, `-` and `.`",
                quote(h)
            ));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(format!(
                "host {} has a label that starts or ends with `-`",
                quote(h)
            ));
        }
    }
    let last = h.rsplit('.').next().unwrap_or(h);
    if !last.as_bytes()[0].is_ascii_lowercase() {
        return Err(format!(
            "host {} is neither a DNS name nor a dotted IPv4 address like 127.0.0.1",
            quote(h)
        ));
    }
    Ok(())
}

fn parse_port(p: &str) -> Result<u16, String> {
    let ok = !p.is_empty()
        && p.len() <= 5
        && p.bytes().all(|b| b.is_ascii_digit())
        && !p.starts_with('0');
    match p.parse::<u32>() {
        Ok(n) if ok && (1..=65535).contains(&n) => Ok(n as u16),
        _ => Err(format!(
            "port {} must be a number from 1 to 65535 without leading zeros",
            quote(p)
        )),
    }
}

pub fn check_host_port(s: &str) -> Result<(), PermError> {
    let non_canonical = |m: String| PermError::new(ErrorClass::NonCanonical, m);
    let Some((host, port)) = s.rsplit_once(':') else {
        return Err(
            non_canonical(format!("{} must be written `host:port`", quote(s)))
                .suggest(format!("write {}", quote(&format!("{s}:80")))),
        );
    };
    parse_port(port).map_err(non_canonical)?;
    if let Err(m) = check_host(host) {
        let lower = host.to_ascii_lowercase();
        let mut e = non_canonical(m);
        if lower != host && check_host(&lower).is_ok() {
            e = e.suggest(format!("write {}", quote(&format!("{lower}:{port}"))));
        }
        return Err(e);
    }
    Ok(())
}

pub fn parse_url(s: &str) -> Result<Url, String> {
    if let Some(c) = s
        .chars()
        .find(|c| !c.is_ascii() || c.is_ascii_control() || *c == ' ' || *c == '\\')
    {
        let what = match c {
            '\\' => "a backslash".to_string(),
            ' ' => "a space".to_string(),
            c if c.is_ascii() => format!("the control character U+{:04X}", c as u32),
            c => format!("the non-ASCII character `{c}`"),
        };
        return Err(format!("URL {} contains {what}", quote(s)));
    }
    let (tls, rest) = if let Some(r) = s.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = s.strip_prefix("http://") {
        (false, r)
    } else {
        let lower = s.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            return Err("write the scheme in lowercase: `http://` or `https://`".to_string());
        }
        return Err(format!(
            "URL {} must start with `http://` or `https://`",
            quote(s)
        ));
    };
    if s.contains('#') {
        return Err("URL fragments (`#...`) are not allowed".to_string());
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.contains('@') {
        return Err("user info (`user@`) is not allowed in URLs".to_string());
    }
    if authority.contains('%') {
        return Err("percent-encoding is not allowed in the host".to_string());
    }
    if authority.starts_with('[') {
        return Err("IPv6 addresses are not supported".to_string());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, parse_port(p)?),
        None => (authority, if tls { 443 } else { 80 }),
    };
    let host = host.to_ascii_lowercase();
    check_host(&host)?;
    let path_and_query = if tail.is_empty() {
        "/".to_string()
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_string()
    };
    Ok(Url {
        tls,
        host,
        port,
        path_and_query,
    })
}
