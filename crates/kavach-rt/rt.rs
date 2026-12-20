#![no_std]

use core::cmp::Ordering;
use core::fmt::Write;
use core::slice;

#[link(wasm_import_module = "kavach")]
unsafe extern "C" {
    #[link_name = "trap"]
    fn host_trap(code: i64);
}

unsafe extern "C" {
    static __heap_base: u8;
}

pub const TRAP_OVERFLOW: i64 = 1;
pub const TRAP_OUT_OF_MEMORY: i64 = 4;
pub const TRAP_BAD_VALUE: i64 = 5;

static mut HEAP_NEXT: usize = 0;
static mut HEAP_END: usize = 0;

fn trap(code: i64) -> ! {
    unsafe { host_trap(code) };
    core::arch::wasm32::unreachable()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    trap(TRAP_BAD_VALUE)
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(size: i64) -> i64 {
    if !(0..=(1 << 30)).contains(&size) {
        trap(TRAP_OUT_OF_MEMORY);
    }
    unsafe {
        if HEAP_NEXT == 0 {
            HEAP_NEXT = (&raw const __heap_base as usize + 7) & !7;
            HEAP_END = core::arch::wasm32::memory_size(0) * 65536;
        }
        let size = ((size as usize) + 7) & !7;
        let start = HEAP_NEXT;
        let end = match start.checked_add(size) {
            Some(e) => e,
            None => trap(TRAP_OUT_OF_MEMORY),
        };
        if end > HEAP_END {
            let need = end - HEAP_END;
            let pages = need.div_ceil(65536).max(16);
            if core::arch::wasm32::memory_grow(0, pages) == usize::MAX {
                let exact = need.div_ceil(65536);
                if core::arch::wasm32::memory_grow(0, exact) == usize::MAX {
                    trap(TRAP_OUT_OF_MEMORY);
                }
                HEAP_END += exact * 65536;
            } else {
                HEAP_END += pages * 65536;
            }
        }
        HEAP_NEXT = end;
        start as i64
    }
}

fn word(p: i64, i: usize) -> i64 {
    unsafe { *((p as usize as *const i64).add(i)) }
}

fn set_word(p: i64, i: usize, v: i64) {
    unsafe { *((p as usize as *mut i64).add(i)) = v }
}

fn obj(words: &[i64]) -> i64 {
    let p = alloc(8 * words.len() as i64);
    for (i, w) in words.iter().enumerate() {
        set_word(p, i, *w);
    }
    p
}

fn some(v: i64) -> i64 {
    obj(&[0, v])
}

fn none() -> i64 {
    obj(&[1])
}

fn bytes<'a>(p: i64) -> &'a [u8] {
    let len = word(p, 0);
    if len < 0 {
        trap(TRAP_BAD_VALUE);
    }
    unsafe { slice::from_raw_parts((p as usize as *const u8).add(8), len as usize) }
}

fn text<'a>(p: i64) -> &'a str {
    match core::str::from_utf8(bytes(p)) {
        Ok(s) => s,
        Err(_) => trap(TRAP_BAD_VALUE),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn str_alloc(len: i64) -> i64 {
    let p = alloc(8 + len);
    set_word(p, 0, len);
    p
}

fn str_buf<'a>(p: i64) -> &'a mut [u8] {
    unsafe { slice::from_raw_parts_mut((p as usize as *mut u8).add(8), word(p, 0) as usize) }
}

fn new_str(parts: &[&[u8]]) -> i64 {
    let len: usize = parts.iter().map(|b| b.len()).sum();
    let p = str_alloc(len as i64);
    let buf = str_buf(p);
    let mut at = 0;
    for b in parts {
        buf[at..at + b.len()].copy_from_slice(b);
        at += b.len();
    }
    p
}

struct StrBuilder {
    p: i64,
    len: usize,
    cap: usize,
}

impl StrBuilder {
    fn new(cap: usize) -> Self {
        let cap = cap.max(16);
        StrBuilder {
            p: str_alloc(cap as i64),
            len: 0,
            cap,
        }
    }
    fn push(&mut self, b: &[u8]) {
        if self.len + b.len() > self.cap {
            let cap = (self.len + b.len()).max(self.cap * 2);
            let q = str_alloc(cap as i64);
            str_buf(q)[..self.len].copy_from_slice(&str_buf(self.p)[..self.len]);
            self.p = q;
            self.cap = cap;
        }
        str_buf(self.p)[self.len..self.len + b.len()].copy_from_slice(b);
        self.len += b.len();
    }
    fn finish(self) -> i64 {
        set_word(self.p, 0, self.len as i64);
        self.p
    }
}

impl Write for StrBuilder {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push(s.as_bytes());
        Ok(())
    }
}

fn b(v: bool) -> i64 {
    v as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn str_eq(a: i64, b2: i64) -> i64 {
    b(bytes(a) == bytes(b2))
}

#[unsafe(no_mangle)]
pub extern "C" fn str_concat(a: i64, b2: i64) -> i64 {
    new_str(&[bytes(a), bytes(b2)])
}

#[unsafe(no_mangle)]
pub extern "C" fn str_len(s: i64) -> i64 {
    text(s).chars().count() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn str_contains(s: i64, sub: i64) -> i64 {
    b(text(s).contains(text(sub)))
}

#[unsafe(no_mangle)]
pub extern "C" fn str_starts_with(s: i64, p: i64) -> i64 {
    b(bytes(s).starts_with(bytes(p)))
}

#[unsafe(no_mangle)]
pub extern "C" fn str_ends_with(s: i64, p: i64) -> i64 {
    b(bytes(s).ends_with(bytes(p)))
}

fn str_list<'a>(parts: impl Iterator<Item = &'a str>) -> i64 {
    let mut xs = list_new(0);
    for part in parts {
        xs = list_push(xs, new_str(&[part.as_bytes()]));
    }
    xs
}

#[unsafe(no_mangle)]
pub extern "C" fn str_split(s: i64, sep: i64) -> i64 {
    str_list(text(s).split(text(sep)))
}

#[unsafe(no_mangle)]
pub extern "C" fn str_lines(s: i64) -> i64 {
    let t = text(s);
    let t = t.strip_suffix('\n').unwrap_or(t);
    if t.is_empty() && bytes(s).is_empty() {
        return list_new(0);
    }
    str_list(t.split('\n'))
}

#[unsafe(no_mangle)]
pub extern "C" fn str_words(s: i64) -> i64 {
    str_list(text(s).split_whitespace())
}

#[unsafe(no_mangle)]
pub extern "C" fn str_trim(s: i64) -> i64 {
    new_str(&[text(s).trim().as_bytes()])
}

fn map_chars(s: i64, upper: bool) -> i64 {
    let t = text(s);
    let mut out = StrBuilder::new(t.len());
    let mut buf = [0u8; 4];
    for c in t.chars() {
        if upper {
            for u in c.to_uppercase() {
                out.push(u.encode_utf8(&mut buf).as_bytes());
            }
        } else {
            for u in c.to_lowercase() {
                out.push(u.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn str_upper(s: i64) -> i64 {
    map_chars(s, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn str_lower(s: i64) -> i64 {
    map_chars(s, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn str_join(xs: i64, sep: i64) -> i64 {
    let n = list_len(xs);
    let mut out = StrBuilder::new(16);
    for i in 0..n {
        if i > 0 {
            out.push(bytes(sep));
        }
        out.push(text(list_at(xs, i)).as_bytes());
    }
    out.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn str_slice(s: i64, from: i64, to: i64) -> i64 {
    let t = text(s);
    if from < 0 || to < from {
        return none();
    }
    let mut start = None;
    let mut end = None;
    for (count, (i, _)) in t
        .char_indices()
        .chain(core::iter::once((t.len(), ' ')))
        .enumerate()
    {
        if count as i64 == from {
            start = Some(i);
        }
        if count as i64 == to {
            end = Some(i);
            break;
        }
    }
    match (start, end) {
        (Some(a), Some(z)) => some(new_str(&[t[a..z].as_bytes()])),
        _ => none(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn int_to_str(n: i64) -> i64 {
    let mut out = StrBuilder::new(20);
    let _ = write!(out, "{n}");
    out.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn int_parse(s: i64) -> i64 {
    match text(s).parse::<i64>() {
        Ok(n) => obj(&[0, n]),
        Err(_) => {
            let msg = new_str(&[b"invalid integer: ", bytes(s)]);
            obj(&[1, obj(&[4, msg])])
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mul(a: i64, b2: i64) -> i64 {
    match a.checked_mul(b2) {
        Some(r) => r,
        None => trap(TRAP_OVERFLOW),
    }
}

fn buf_of(xs: i64) -> i64 {
    word(xs, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn list_new(n: i64) -> i64 {
    if n < 0 {
        trap(TRAP_BAD_VALUE);
    }
    let cap = n.max(4);
    let buf = alloc(16 + 8 * cap);
    set_word(buf, 0, n);
    set_word(buf, 1, cap);
    obj(&[n, buf])
}

#[unsafe(no_mangle)]
pub extern "C" fn list_set_init(xs: i64, i: i64, v: i64) -> i64 {
    if i < 0 || i >= list_len(xs) {
        trap(TRAP_BAD_VALUE);
    }
    set_word(buf_of(xs), 2 + i as usize, v);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn list_len(xs: i64) -> i64 {
    word(xs, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn list_at(xs: i64, i: i64) -> i64 {
    if i < 0 || i >= list_len(xs) {
        trap(TRAP_BAD_VALUE);
    }
    word(buf_of(xs), 2 + i as usize)
}

#[unsafe(no_mangle)]
pub extern "C" fn list_get(xs: i64, i: i64) -> i64 {
    if i < 0 || i >= list_len(xs) {
        none()
    } else {
        some(list_at(xs, i))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn list_push(xs: i64, v: i64) -> i64 {
    let len = list_len(xs);
    let buf = buf_of(xs);
    let used = word(buf, 0);
    let cap = word(buf, 1);
    if used == len && len < cap {
        set_word(buf, 2 + len as usize, v);
        set_word(buf, 0, len + 1);
        return obj(&[len + 1, buf]);
    }
    let ncap = (2 * (len + 1)).max(4);
    let nb2 = alloc(16 + 8 * ncap);
    set_word(nb2, 0, len + 1);
    set_word(nb2, 1, ncap);
    for i in 0..len {
        set_word(nb2, 2 + i as usize, word(buf, 2 + i as usize));
    }
    set_word(nb2, 2 + len as usize, v);
    obj(&[len + 1, nb2])
}

#[unsafe(no_mangle)]
pub extern "C" fn list_concat(a: i64, b2: i64) -> i64 {
    let mut out = a;
    for i in 0..list_len(b2) {
        out = list_push(out, list_at(b2, i));
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn list_range(from: i64, to: i64) -> i64 {
    if to <= from {
        return list_new(0);
    }
    let n = match to.checked_sub(from) {
        Some(n) if n <= (1 << 27) => n,
        _ => trap(TRAP_OUT_OF_MEMORY),
    };
    let xs = list_new(n);
    for i in 0..n {
        set_word(buf_of(xs), 2 + i as usize, from + i);
    }
    xs
}

fn elems<'a>(xs: i64) -> &'a mut [i64] {
    let n = list_len(xs) as usize;
    unsafe { slice::from_raw_parts_mut((buf_of(xs) as usize as *mut i64).add(2), n) }
}

fn copy_list(xs: i64) -> i64 {
    let n = list_len(xs);
    let ys = list_new(n);
    elems(ys).copy_from_slice(elems(xs));
    ys
}

fn compare(kind: i64, a: i64, b2: i64) -> Ordering {
    if kind == 1 {
        bytes(a).cmp(bytes(b2))
    } else {
        a.cmp(&b2)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn list_sort(xs: i64, kind: i64) -> i64 {
    let ys = copy_list(xs);
    elems(ys).sort_unstable_by(|a, b2| compare(kind, *a, *b2));
    ys
}

#[unsafe(no_mangle)]
pub extern "C" fn list_reverse(xs: i64) -> i64 {
    let ys = copy_list(xs);
    elems(ys).reverse();
    ys
}

const KEY: usize = 0;
const VAL: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;
const HEIGHT: usize = 4;

fn height(n: i64) -> i64 {
    if n == 0 { 0 } else { word(n, HEIGHT) }
}

fn node(k: i64, v: i64, l: i64, r: i64) -> i64 {
    obj(&[k, v, l, r, 1 + height(l).max(height(r))])
}

fn rotate_right(n: i64) -> i64 {
    let l = word(n, LEFT);
    let new_right = node(word(n, KEY), word(n, VAL), word(l, RIGHT), word(n, RIGHT));
    node(word(l, KEY), word(l, VAL), word(l, LEFT), new_right)
}

fn rotate_left(n: i64) -> i64 {
    let r = word(n, RIGHT);
    let new_left = node(word(n, KEY), word(n, VAL), word(n, LEFT), word(r, LEFT));
    node(word(r, KEY), word(r, VAL), new_left, word(r, RIGHT))
}

fn balance(k: i64, v: i64, l: i64, r: i64) -> i64 {
    let n = node(k, v, l, r);
    let bf = height(l) - height(r);
    if bf > 1 {
        let l2 = if height(word(l, LEFT)) < height(word(l, RIGHT)) {
            rotate_left(l)
        } else {
            l
        };
        rotate_right(node(k, v, l2, r))
    } else if bf < -1 {
        let r2 = if height(word(r, RIGHT)) < height(word(r, LEFT)) {
            rotate_right(r)
        } else {
            r
        };
        rotate_left(node(k, v, l, r2))
    } else {
        n
    }
}

fn insert(n: i64, k: i64, v: i64, kind: i64) -> i64 {
    if n == 0 {
        return node(k, v, 0, 0);
    }
    match compare(kind, k, word(n, KEY)) {
        Ordering::Less => balance(
            word(n, KEY),
            word(n, VAL),
            insert(word(n, LEFT), k, v, kind),
            word(n, RIGHT),
        ),
        Ordering::Greater => balance(
            word(n, KEY),
            word(n, VAL),
            word(n, LEFT),
            insert(word(n, RIGHT), k, v, kind),
        ),
        Ordering::Equal => node(k, v, word(n, LEFT), word(n, RIGHT)),
    }
}

fn pop_min(n: i64) -> (i64, i64, i64) {
    let l = word(n, LEFT);
    if l == 0 {
        return (word(n, KEY), word(n, VAL), word(n, RIGHT));
    }
    let (k, v, rest) = pop_min(l);
    (
        k,
        v,
        balance(word(n, KEY), word(n, VAL), rest, word(n, RIGHT)),
    )
}

fn delete(n: i64, k: i64, kind: i64) -> i64 {
    if n == 0 {
        return 0;
    }
    match compare(kind, k, word(n, KEY)) {
        Ordering::Less => balance(
            word(n, KEY),
            word(n, VAL),
            delete(word(n, LEFT), k, kind),
            word(n, RIGHT),
        ),
        Ordering::Greater => balance(
            word(n, KEY),
            word(n, VAL),
            word(n, LEFT),
            delete(word(n, RIGHT), k, kind),
        ),
        Ordering::Equal => {
            let (l, r) = (word(n, LEFT), word(n, RIGHT));
            if r == 0 {
                l
            } else if l == 0 {
                r
            } else {
                let (mk, mv, rest) = pop_min(r);
                balance(mk, mv, l, rest)
            }
        }
    }
}

fn find(mut n: i64, k: i64, kind: i64) -> i64 {
    while n != 0 {
        match compare(kind, k, word(n, KEY)) {
            Ordering::Less => n = word(n, LEFT),
            Ordering::Greater => n = word(n, RIGHT),
            Ordering::Equal => return n,
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn map_get(m: i64, k: i64, kind: i64) -> i64 {
    match find(m, k, kind) {
        0 => none(),
        n => some(word(n, VAL)),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn map_has(m: i64, k: i64, kind: i64) -> i64 {
    b(find(m, k, kind) != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn map_set(m: i64, k: i64, v: i64, kind: i64) -> i64 {
    insert(m, k, v, kind)
}

#[unsafe(no_mangle)]
pub extern "C" fn map_remove(m: i64, k: i64, kind: i64) -> i64 {
    if find(m, k, kind) == 0 {
        m
    } else {
        delete(m, k, kind)
    }
}

fn collect_keys(n: i64, mut xs: i64) -> i64 {
    if n == 0 {
        return xs;
    }
    xs = collect_keys(word(n, LEFT), xs);
    xs = list_push(xs, word(n, KEY));
    collect_keys(word(n, RIGHT), xs)
}

#[unsafe(no_mangle)]
pub extern "C" fn map_keys(m: i64) -> i64 {
    collect_keys(m, list_new(0))
}
