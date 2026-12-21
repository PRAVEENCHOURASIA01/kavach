use crate::fs::{FsGrant, FsOp, FsValue};
use crate::{Limits, Options, granted_kinds};
use kavach_perm::abi::{self, HOST_MODULE};
use kavach_perm::{Kind, Manifest, Permission};
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use wasmtime::{Caller, Linker, Memory, Store, StoreLimits, TypedFunc, format_err};

pub struct Host {
    pub grants: Vec<Permission>,
    pub fs: Vec<FsGrant>,
    pub env: HashMap<String, String>,
    pub start: Instant,
    pub rng: u64,
    pub stdout: Box<dyn Write + Send>,
    pub out_bytes: usize,
    pub stdin: Box<dyn BufRead + Send>,
    pub limits: StoreLimits,
    pub run_limits: Limits,
    pub memory: Option<Memory>,
    pub alloc: Option<TypedFunc<i64, i64>>,
    pub trap: Option<String>,
    pub trace: Option<Box<dyn Write + Send>>,
    pub tls_roots: Vec<Vec<u8>>,
}

impl Host {
    pub fn new(manifest: &Manifest, opts: Options, limits: StoreLimits) -> Result<Host, String> {
        let fs = crate::fs::open_grants(manifest, &opts.root)?;
        let names: Vec<&str> = manifest
            .grants
            .iter()
            .filter(|g| g.kind == Kind::EnvRead)
            .filter_map(|g| g.arg.as_deref())
            .collect();
        let env = opts
            .env
            .into_iter()
            .filter(|(k, _)| names.contains(&k.as_str()))
            .collect();
        let seed = opts.seed.unwrap_or_else(|| {
            use std::hash::{BuildHasher, Hasher};
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            h.finish()
        });
        Ok(Host {
            grants: manifest.grants.clone(),
            fs,
            env,
            start: Instant::now(),
            rng: seed,
            stdout: opts.stdout,
            out_bytes: 0,
            stdin: opts.stdin,
            limits,
            run_limits: opts.limits,
            memory: None,
            alloc: None,
            trap: None,
            trace: opts.trace,
            tls_roots: opts.tls_roots,
        })
    }

    pub fn candidates(&self, kind: Kind, text: &str) -> Vec<String> {
        text.split('\n')
            .filter(|c| !c.is_empty())
            .filter_map(|c| Permission::new(kind, Some(c)).ok())
            .filter(|p| self.grants.iter().any(|g| g.covers(p)))
            .filter_map(|p| p.arg)
            .collect()
    }

    fn next_random(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

type C<'a> = Caller<'a, Host>;
type R<T> = wasmtime::Result<T>;

pub fn trap_message(code: i64) -> String {
    match code {
        abi::TRAP_OVERFLOW => "integer overflow".into(),
        abi::TRAP_DIVIDE_BY_ZERO => "division by zero".into(),
        abi::TRAP_RANDOM_RANGE => "random.int called with lo > hi".into(),
        abi::TRAP_OUT_OF_MEMORY => "out of memory".into(),
        abi::TRAP_BAD_VALUE => "invalid value passed to the runtime".into(),
        abi::TRAP_OUTPUT_LIMIT => "stdout output limit exceeded".into(),
        abi::TRAP_DECIMAL_OVERFLOW => "decimal overflow".into(),
        abi::TRAP_DECIMAL_PLACES => "decimal places must be between 0 and 18".into(),
        abi::TRAP_JSON_DEPTH => "json nesting deeper than 128 levels".into(),
        abi::TRAP_DATE_RANGE => "date out of range: years run from 1 to 9999".into(),
        n => format!("trap code {n}"),
    }
}

fn fail(c: &mut C<'_>, msg: String) -> wasmtime::Error {
    c.data_mut().trap = Some(msg.clone());
    format_err!("{msg}")
}

fn read_bytes(c: &mut C<'_>, p: i64) -> R<Vec<u8>> {
    let memory = c.data().memory.expect("memory");
    let data = memory.data(&*c);
    let read = || -> Option<Vec<u8>> {
        let p = usize::try_from(p).ok()?;
        let header = data.get(p..p.checked_add(8)?)?;
        let len = usize::try_from(i64::from_le_bytes(header.try_into().ok()?)).ok()?;
        let start = p + 8;
        Some(data.get(start..start.checked_add(len)?)?.to_vec())
    };
    match read() {
        Some(b) => Ok(b),
        None => Err(fail(c, "invalid string passed to the runtime".into())),
    }
}

fn read_str(c: &mut C<'_>, p: i64) -> R<String> {
    let b = read_bytes(c, p)?;
    match String::from_utf8(b) {
        Ok(s) => Ok(s),
        Err(_) => Err(fail(c, "invalid UTF-8 passed to the runtime".into())),
    }
}

fn alloc(c: &mut C<'_>, size: usize) -> R<i64> {
    let f = c.data().alloc.clone().expect("alloc");
    f.call(&mut *c, size as i64)
}

fn write(c: &mut C<'_>, at: i64, bytes: &[u8]) -> R<()> {
    let memory = c.data().memory.expect("memory");
    let data = memory.data_mut(&mut *c);
    let at = at as usize;
    match data.get_mut(at..at + bytes.len()) {
        Some(slot) => {
            slot.copy_from_slice(bytes);
            Ok(())
        }
        None => Err(fail(c, "runtime allocation out of bounds".into())),
    }
}

fn obj(c: &mut C<'_>, words: &[i64]) -> R<i64> {
    let p = alloc(c, 8 * words.len().max(1))?;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    write(c, p, &bytes)?;
    Ok(p)
}

fn new_str(c: &mut C<'_>, s: &str) -> R<i64> {
    let p = alloc(c, 8 + s.len())?;
    write(c, p, &(s.len() as i64).to_le_bytes())?;
    write(c, p + 8, s.as_bytes())?;
    Ok(p)
}

fn ok(c: &mut C<'_>, v: i64) -> R<i64> {
    obj(c, &[abi::TAG_OK, v])
}

fn err(c: &mut C<'_>, tag: i64, msg: &str) -> R<i64> {
    let s = new_str(c, msg)?;
    let e = obj(c, &[tag, s])?;
    obj(c, &[abi::TAG_ERR, e])
}

fn some(c: &mut C<'_>, v: i64) -> R<i64> {
    obj(c, &[abi::TAG_SOME, v])
}

fn none(c: &mut C<'_>) -> R<i64> {
    obj(c, &[abi::TAG_NONE])
}

fn str_list(c: &mut C<'_>, items: &[String]) -> R<i64> {
    let mut ptrs = Vec::with_capacity(items.len());
    for s in items {
        ptrs.push(new_str(c, s)?);
    }
    let cap = ptrs.len().max(4);
    let buf = alloc(c, 16 + 8 * cap)?;
    let mut words = vec![ptrs.len() as i64, cap as i64];
    words.extend(&ptrs);
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    write(c, buf, &bytes)?;
    obj(c, &[ptrs.len() as i64, buf])
}

fn fs_call(c: &mut C<'_>, kind: Kind, op: FsOp, path: i64, data: Option<i64>, cand: i64) -> R<i64> {
    let path = read_str(c, path)?;
    let data = match data {
        Some(d) => Some(read_str(c, d)?),
        None => None,
    };
    let cand = read_str(c, cand)?;
    let cands = c.data().candidates(kind, &cand);
    let result = crate::fs::perform(&c.data().fs, kind, op, &path, &cands, data.as_deref());
    record(c, op.name(), &path, outcome_of(&result));
    match result {
        Ok(FsValue::Unit) => ok(c, 0),
        Ok(FsValue::Bool(b)) => ok(c, i64::from(b)),
        Ok(FsValue::Text(t)) => {
            let s = new_str(c, &t)?;
            ok(c, s)
        }
        Ok(FsValue::Names(names)) => {
            let l = str_list(c, &names)?;
            ok(c, l)
        }
        Err((tag, msg)) => err(c, tag, &msg),
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn record(c: &mut C<'_>, op: &str, resource: &str, outcome: &str) {
    if let Some(t) = c.data_mut().trace.as_mut() {
        let _ = writeln!(
            t,
            "{{\"op\":{},\"resource\":{},\"result\":{}}}",
            json_escape(op),
            json_escape(resource),
            json_escape(outcome)
        );
    }
}

fn outcome_of<T>(r: &Result<T, (i64, String)>) -> &'static str {
    match r {
        Ok(_) => "ok",
        Err((tag, _)) if *tag == abi::ERR_DENIED => "denied",
        Err(_) => "error",
    }
}

const MAX_REQUEST_HEADERS: usize = 100;

fn read_word(c: &mut C<'_>, p: i64, index: i64) -> R<i64> {
    let memory = c.data().memory.expect("memory");
    let data = memory.data(&*c);
    let at = usize::try_from(p)
        .ok()
        .and_then(|p| p.checked_add(8 * index as usize));
    match at.and_then(|a| data.get(a..a.checked_add(8)?)) {
        Some(w) => Ok(i64::from_le_bytes(w.try_into().expect("8 bytes"))),
        None => Err(fail(c, "invalid map passed to the runtime".into())),
    }
}

fn read_str_map(c: &mut C<'_>, root: i64) -> R<Result<Vec<(String, String)>, String>> {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut node = root;
    loop {
        while node != 0 {
            if stack.len() + out.len() > MAX_REQUEST_HEADERS {
                return Ok(Err(format!(
                    "a request can have at most {MAX_REQUEST_HEADERS} headers"
                )));
            }
            stack.push(node);
            node = read_word(c, node, 2)?;
        }
        let Some(n) = stack.pop() else {
            return Ok(Ok(out));
        };
        let k = read_word(c, n, 0)?;
        let v = read_word(c, n, 1)?;
        out.push((read_str(c, k)?, read_str(c, v)?));
        node = read_word(c, n, 3)?;
    }
}

fn str_map(c: &mut C<'_>, pairs: &[(i64, i64)]) -> R<(i64, i64)> {
    if pairs.is_empty() {
        return Ok((0, 0));
    }
    let mid = pairs.len() / 2;
    let (left, lh) = str_map(c, &pairs[..mid])?;
    let (right, rh) = str_map(c, &pairs[mid + 1..])?;
    let height = 1 + lh.max(rh);
    let node = obj(c, &[pairs[mid].0, pairs[mid].1, left, right, height])?;
    Ok((node, height))
}

struct HttpArgs {
    op: &'static str,
    method: Option<i64>,
    url: i64,
    headers: i64,
    body: Option<i64>,
    cand: i64,
}

fn http_call(c: &mut C<'_>, a: HttpArgs) -> R<i64> {
    let method = match a.method {
        Some(m) => read_str(c, m)?,
        None if a.body.is_some() => "POST".to_string(),
        None => "GET".to_string(),
    };
    let url = read_str(c, a.url)?;
    let headers = match read_str_map(c, a.headers)? {
        Ok(h) => h,
        Err(msg) => {
            record(c, a.op, &url, "error");
            return err(c, abi::ERR_BAD_INPUT, &msg);
        }
    };
    let body = match a.body {
        Some(b) => read_str(c, b)?,
        None => String::new(),
    };
    let cand = read_str(c, a.cand)?;
    let cands = c.data().candidates(Kind::NetConnect, &cand);
    let h = c.data();
    let result = crate::net::request(
        &crate::net::Request {
            method: &method,
            url: &url,
            headers: &headers,
            body: &body,
        },
        &crate::net::Settings {
            candidates: &cands,
            max_body: h.run_limits.http_body_bytes,
            timeout: h.run_limits.http_timeout,
            extra_roots: &h.tls_roots,
        },
    );
    record(c, a.op, &url, outcome_of(&result));
    match result {
        Ok(resp) => {
            let mut pairs = Vec::with_capacity(resp.headers.len());
            for (k, v) in &resp.headers {
                pairs.push((new_str(c, k)?, new_str(c, v)?));
            }
            let (headers, _) = str_map(c, &pairs)?;
            let s = new_str(c, &resp.body)?;
            let r = obj(c, &[resp.status, s, headers])?;
            ok(c, r)
        }
        Err((tag, msg)) => err(c, tag, &msg),
    }
}

fn print(c: &mut C<'_>, s: i64, newline: bool) -> R<i64> {
    let mut b = read_bytes(c, s)?;
    if newline {
        b.push(b'\n');
    }
    let h = c.data_mut();
    h.out_bytes += b.len();
    if h.out_bytes > h.run_limits.stdout_bytes {
        return Err(fail(c, trap_message(abi::TRAP_OUTPUT_LIMIT)));
    }
    if h.stdout.write_all(&b).is_err() {
        return Err(fail(c, "stdout is closed".into()));
    }
    Ok(0)
}

pub fn define(linker: &mut Linker<Host>, manifest: &Manifest) -> wasmtime::Result<()> {
    linker.func_wrap(
        HOST_MODULE,
        abi::TRAP_FN,
        |mut c: C<'_>, code: i64| -> R<()> { Err(fail(&mut c, trap_message(code))) },
    )?;
    let kinds = granted_kinds(manifest);
    let m = HOST_MODULE;
    if kinds.contains(&Kind::FsRead) {
        let k = Kind::FsRead;
        linker.func_wrap(m, "fs_read_text", move |mut c: C<'_>, p: i64, x: i64| {
            fs_call(&mut c, k, FsOp::ReadText, p, None, x)
        })?;
        linker.func_wrap(m, "fs_exists", move |mut c: C<'_>, p: i64, x: i64| {
            fs_call(&mut c, k, FsOp::Exists, p, None, x)
        })?;
        linker.func_wrap(m, "fs_is_dir", move |mut c: C<'_>, p: i64, x: i64| {
            fs_call(&mut c, k, FsOp::IsDir, p, None, x)
        })?;
        linker.func_wrap(m, "fs_list_dir", move |mut c: C<'_>, p: i64, x: i64| {
            fs_call(&mut c, k, FsOp::ListDir, p, None, x)
        })?;
    }
    if kinds.contains(&Kind::FsWrite) {
        let k = Kind::FsWrite;
        linker.func_wrap(
            m,
            "fs_write_text",
            move |mut c: C<'_>, p: i64, d: i64, x: i64| {
                fs_call(&mut c, k, FsOp::WriteText, p, Some(d), x)
            },
        )?;
        linker.func_wrap(
            m,
            "fs_append_text",
            move |mut c: C<'_>, p: i64, d: i64, x: i64| {
                fs_call(&mut c, k, FsOp::AppendText, p, Some(d), x)
            },
        )?;
        linker.func_wrap(m, "fs_create_dir", move |mut c: C<'_>, p: i64, x: i64| {
            fs_call(&mut c, k, FsOp::CreateDir, p, None, x)
        })?;
        linker.func_wrap(m, "fs_remove_file", move |mut c: C<'_>, p: i64, x: i64| {
            fs_call(&mut c, k, FsOp::RemoveFile, p, None, x)
        })?;
    }
    if kinds.contains(&Kind::NetConnect) {
        linker.func_wrap(m, "net_http_get", |mut c: C<'_>, u: i64, x: i64| {
            let a = HttpArgs {
                op: "net.http_get",
                method: None,
                url: u,
                headers: 0,
                body: None,
                cand: x,
            };
            http_call(&mut c, a)
        })?;
        linker.func_wrap(
            m,
            "net_http_post",
            |mut c: C<'_>, u: i64, b: i64, x: i64| {
                let a = HttpArgs {
                    op: "net.http_post",
                    method: None,
                    url: u,
                    headers: 0,
                    body: Some(b),
                    cand: x,
                };
                http_call(&mut c, a)
            },
        )?;
        linker.func_wrap(
            m,
            "net_request",
            |mut c: C<'_>, meth: i64, u: i64, hs: i64, b: i64, x: i64| {
                let a = HttpArgs {
                    op: "net.request",
                    method: Some(meth),
                    url: u,
                    headers: hs,
                    body: Some(b),
                    cand: x,
                };
                http_call(&mut c, a)
            },
        )?;
    }
    if kinds.contains(&Kind::EnvRead) {
        linker.func_wrap(m, "env_get", |mut c: C<'_>, n: i64, x: i64| -> R<i64> {
            let name = read_str(&mut c, n)?;
            let cand = read_str(&mut c, x)?;
            let allowed = c.data().candidates(Kind::EnvRead, &cand);
            let permitted = allowed.contains(&name);
            record(
                &mut c,
                "env.get",
                &name,
                if permitted { "ok" } else { "denied" },
            );
            let value = if permitted {
                c.data().env.get(&name).cloned()
            } else {
                None
            };
            match value {
                Some(v) => {
                    let s = new_str(&mut c, &v)?;
                    some(&mut c, s)
                }
                None => none(&mut c),
            }
        })?;
    }
    if kinds.contains(&Kind::Clock) {
        linker.func_wrap(m, "clock_now_ms", |_: C<'_>| -> i64 {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })?;
        linker.func_wrap(m, "clock_monotonic_ms", |c: C<'_>| -> i64 {
            c.data().start.elapsed().as_millis() as i64
        })?;
    }
    if kinds.contains(&Kind::Random) {
        linker.func_wrap(
            m,
            "random_int",
            |mut c: C<'_>, lo: i64, hi: i64| -> R<i64> {
                if lo > hi {
                    return Err(fail(&mut c, trap_message(abi::TRAP_RANDOM_RANGE)));
                }
                let span = (i128::from(hi) - i128::from(lo) + 1) as u128;
                let h = c.data_mut();
                if span > u128::from(u64::MAX) {
                    return Ok(h.next_random() as i64);
                }
                let span = span as u64;
                let zone = u64::MAX - (u64::MAX % span);
                loop {
                    let r = h.next_random();
                    if r < zone {
                        return Ok((i128::from(lo) + i128::from(r % span)) as i64);
                    }
                }
            },
        )?;
    }
    if kinds.contains(&Kind::Stdout) {
        linker.func_wrap(m, "stdout_print", |mut c: C<'_>, s: i64| {
            print(&mut c, s, false)
        })?;
        linker.func_wrap(m, "stdout_println", |mut c: C<'_>, s: i64| {
            print(&mut c, s, true)
        })?;
    }
    if kinds.contains(&Kind::Stdin) {
        linker.func_wrap(m, "stdin_read_line", |mut c: C<'_>| -> R<i64> {
            let mut buf = Vec::new();
            let n = c.data_mut().stdin.read_until(b'\n', &mut buf).unwrap_or(0);
            if n == 0 {
                return none(&mut c);
            }
            if buf.last() == Some(&b'\n') {
                buf.pop();
            }
            let s = new_str(&mut c, &String::from_utf8_lossy(&buf))?;
            some(&mut c, s)
        })?;
        linker.func_wrap(m, "stdin_read_all", |mut c: C<'_>| -> R<i64> {
            let mut buf = Vec::new();
            let _ = c.data_mut().stdin.read_to_end(&mut buf);
            new_str(&mut c, &String::from_utf8_lossy(&buf))
        })?;
    }
    Ok(())
}

pub fn render_error(store: &Store<Host>, p: i64) -> String {
    let memory = store.data().memory.expect("memory");
    let data = memory.data(store);
    let word = |at: i64| -> Option<i64> {
        let at = usize::try_from(at).ok()?;
        Some(i64::from_le_bytes(
            data.get(at..at.checked_add(8)?)?.try_into().ok()?,
        ))
    };
    let render = || -> Option<String> {
        let tag = word(p)?;
        let name = abi::ERROR_VARIANTS.get(usize::try_from(tag).ok()?)?;
        let s = word(p + 8)?;
        let len = usize::try_from(word(s)?).ok()?;
        let start = usize::try_from(s).ok()? + 8;
        let text = std::str::from_utf8(data.get(start..start.checked_add(len)?)?).ok()?;
        Some(format!("{name}({})", kavach_perm::quote(text)))
    };
    render().unwrap_or_else(|| "main returned an invalid error value".to_string())
}
