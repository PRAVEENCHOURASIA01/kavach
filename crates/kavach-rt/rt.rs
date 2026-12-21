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
pub const TRAP_DIVIDE_BY_ZERO: i64 = 2;
pub const TRAP_DECIMAL_OVERFLOW: i64 = 7;
pub const TRAP_DECIMAL_PLACES: i64 = 8;
pub const TRAP_JSON_DEPTH: i64 = 9;
pub const TRAP_DATE_RANGE: i64 = 10;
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
    match kind {
        1 => bytes(a).cmp(bytes(b2)),
        2 => dec_order(dec_of(a), dec_of(b2)),
        _ => a.cmp(&b2),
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

const DEC_MAX_SCALE: u32 = 18;
const DEC_MAX_DIGITS: usize = 38;
const DEC_LIMIT: i128 = 100_000_000_000_000_000_000_000_000_000_000_000_000;

fn pow10(n: u32) -> i128 {
    10i128.pow(n)
}

fn mk_dec(m: i128, s: u32) -> i64 {
    if m >= DEC_LIMIT || m <= -DEC_LIMIT {
        trap(TRAP_DECIMAL_OVERFLOW)
    }
    obj(&[m as i64, (m >> 64) as i64, s as i64])
}

fn join_i128(lo: i64, hi: i64) -> i128 {
    (((hi as u64 as u128) << 64) | (lo as u64 as u128)) as i128
}

fn dec_of(p: i64) -> (i128, u32) {
    let m = join_i128(word(p, 0), word(p, 1));
    let s = word(p, 2);
    if !(0..=DEC_MAX_SCALE as i64).contains(&s) || m >= DEC_LIMIT || m <= -DEC_LIMIT {
        trap(TRAP_BAD_VALUE)
    }
    (m, s as u32)
}

fn dec_scale_up(m: i128, by: u32) -> i128 {
    match m.checked_mul(pow10(by)) {
        Some(v) => v,
        None => trap(TRAP_DECIMAL_OVERFLOW),
    }
}

fn div_half_away(n: i128, d: i128) -> i128 {
    let q = match n.checked_div(d) {
        Some(q) => q,
        None => trap(TRAP_DECIMAL_OVERFLOW),
    };
    let r = (n % d).unsigned_abs();
    let da = d.unsigned_abs();
    if r != 0 && r >= da - r {
        if (n < 0) != (d < 0) { q - 1 } else { q + 1 }
    } else {
        q
    }
}

fn dec_places(places: i64) -> u32 {
    if !(0..=DEC_MAX_SCALE as i64).contains(&places) {
        trap(TRAP_DECIMAL_PLACES)
    }
    places as u32
}

fn dec_order(a: (i128, u32), b2: (i128, u32)) -> Ordering {
    let ((ma, sa), (mb, sb)) = (a, b2);
    if ma.signum() != mb.signum() {
        return ma.signum().cmp(&mb.signum());
    }
    let (ia, ib) = (ma / pow10(sa), mb / pow10(sb));
    if ia != ib {
        return ia.cmp(&ib);
    }
    let fa = (ma % pow10(sa)) * pow10(DEC_MAX_SCALE - sa);
    let fb = (mb % pow10(sb)) * pow10(DEC_MAX_SCALE - sb);
    fa.cmp(&fb)
}

fn dec_align(a: i64, b2: i64) -> (i128, i128, u32) {
    let ((ma, sa), (mb, sb)) = (dec_of(a), dec_of(b2));
    let s = if sa > sb { sa } else { sb };
    (dec_scale_up(ma, s - sa), dec_scale_up(mb, s - sb), s)
}

fn dec_checked(v: Option<i128>) -> i128 {
    match v {
        Some(v) => v,
        None => trap(TRAP_DECIMAL_OVERFLOW),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_new(lo: i64, hi: i64, scale: i64) -> i64 {
    if !(0..=DEC_MAX_SCALE as i64).contains(&scale) {
        trap(TRAP_BAD_VALUE)
    }
    mk_dec(join_i128(lo, hi), scale as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_add(a: i64, b2: i64) -> i64 {
    let (x, y, s) = dec_align(a, b2);
    mk_dec(dec_checked(x.checked_add(y)), s)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_sub(a: i64, b2: i64) -> i64 {
    let (x, y, s) = dec_align(a, b2);
    mk_dec(dec_checked(x.checked_sub(y)), s)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_mul(a: i64, b2: i64) -> i64 {
    let ((ma, sa), (mb, sb)) = (dec_of(a), dec_of(b2));
    let p = dec_checked(ma.checked_mul(mb));
    let s = sa + sb;
    if s > DEC_MAX_SCALE {
        mk_dec(div_half_away(p, pow10(s - DEC_MAX_SCALE)), DEC_MAX_SCALE)
    } else {
        mk_dec(p, s)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_neg(a: i64) -> i64 {
    let (m, s) = dec_of(a);
    mk_dec(-m, s)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_abs(a: i64) -> i64 {
    let (m, s) = dec_of(a);
    mk_dec(m.abs(), s)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_cmp(a: i64, b2: i64) -> i64 {
    match dec_order(dec_of(a), dec_of(b2)) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_from_int(n: i64) -> i64 {
    mk_dec(n as i128, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_to_int(a: i64) -> i64 {
    let (m, s) = dec_of(a);
    let q = m / pow10(s);
    if q > i64::MAX as i128 || q < i64::MIN as i128 {
        trap(TRAP_OVERFLOW)
    }
    q as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_round(a: i64, places: i64) -> i64 {
    let p = dec_places(places);
    let (m, s) = dec_of(a);
    if p >= s {
        mk_dec(dec_scale_up(m, p - s), p)
    } else {
        mk_dec(div_half_away(m, pow10(s - p)), p)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_div(a: i64, b2: i64, places: i64) -> i64 {
    let p = dec_places(places);
    let ((ma, sa), (mb, sb)) = (dec_of(a), dec_of(b2));
    if mb == 0 {
        trap(TRAP_DIVIDE_BY_ZERO)
    }
    let k = sb as i64 + p as i64 - sa as i64;
    let (n, d) = if k >= 0 {
        (dec_scale_up(ma, k as u32), mb)
    } else {
        (ma, dec_scale_up(mb, (-k) as u32))
    };
    mk_dec(div_half_away(n, d), p)
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_to_str(a: i64) -> i64 {
    let (m, s) = dec_of(a);
    let mut digits = [0u8; 40];
    let mut n = m.unsigned_abs();
    let mut len = 0;
    loop {
        digits[len] = b'0' + (n % 10) as u8;
        n /= 10;
        len += 1;
        if n == 0 {
            break;
        }
    }
    while len < s as usize + 1 {
        digits[len] = b'0';
        len += 1;
    }
    let mut out = StrBuilder::new(len + 2);
    if m < 0 {
        out.push(b"-");
    }
    for i in (0..len).rev() {
        if s > 0 && i + 1 == s as usize {
            out.push(b".");
        }
        out.push(&digits[i..i + 1]);
    }
    out.finish()
}

fn parse_decimal(t: &[u8]) -> Option<(i128, u32)> {
    let mut i = 0;
    let neg = match t.first() {
        Some(b'-') => {
            i = 1;
            true
        }
        Some(b'+') => {
            i = 1;
            false
        }
        _ => false,
    };
    let (mut m, mut digits, mut scale) = (0i128, 0usize, 0i64);
    let (mut any, mut dot) = (false, false);
    while i < t.len() {
        match t[i] {
            c @ b'0'..=b'9' => {
                any = true;
                if m != 0 || c != b'0' {
                    digits += 1;
                }
                if digits > DEC_MAX_DIGITS {
                    return None;
                }
                m = m * 10 + (c - b'0') as i128;
                if dot {
                    scale += 1;
                }
            }
            b'.' if !dot => dot = true,
            _ => break,
        }
        i += 1;
    }
    if !any {
        return None;
    }
    if i < t.len() {
        if t[i] != b'e' && t[i] != b'E' {
            return None;
        }
        i += 1;
        let eneg = match t.get(i) {
            Some(b'-') => {
                i += 1;
                true
            }
            Some(b'+') => {
                i += 1;
                false
            }
            _ => false,
        };
        let (mut e, mut edigits) = (0i64, false);
        while i < t.len() && t[i].is_ascii_digit() {
            e = (e * 10 + (t[i] - b'0') as i64).min(100_000);
            edigits = true;
            i += 1;
        }
        if !edigits || i != t.len() {
            return None;
        }
        scale = if eneg { scale + e } else { scale - e };
    }
    if m == 0 {
        return Some((0, scale.clamp(0, DEC_MAX_SCALE as i64) as u32));
    }
    if scale < 0 {
        let up = -scale;
        if digits as i64 + up > DEC_MAX_DIGITS as i64 {
            return None;
        }
        m *= pow10(up as u32);
        scale = 0;
    }
    if scale > DEC_MAX_SCALE as i64 {
        return None;
    }
    Some((if neg { -m } else { m }, scale as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn dec_parse(s: i64) -> i64 {
    match parse_decimal(bytes(s)) {
        Some((m, sc)) => obj(&[0, mk_dec(m, sc)]),
        None => {
            let msg = new_str(&[b"invalid decimal: ", bytes(s)]);
            obj(&[1, obj(&[4, msg])])
        }
    }
}

fn ok_v(v: i64) -> i64 {
    obj(&[0, v])
}

fn bad_input(msg: i64) -> i64 {
    obj(&[1, obj(&[4, msg])])
}

fn csv_line_end(t: &[u8], i: usize) -> usize {
    if t[i] == b'\n' {
        1
    } else if t[i] == b'\r' && i + 1 < t.len() && t[i + 1] == b'\n' {
        2
    } else {
        0
    }
}

fn csv_table(t: &[u8], sep: u8) -> Result<(i64, i64), i64> {
    let t = t.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(t);
    let (mut rows, mut starts) = (list_new(0), list_new(0));
    let (mut i, mut line) = (0usize, 1i64);
    while i < t.len() {
        let end = csv_line_end(t, i);
        if end > 0 {
            i += end;
            line += 1;
            continue;
        }
        starts = list_push(starts, line);
        let mut row = list_new(0);
        loop {
            let mut f = StrBuilder::new(16);
            if i < t.len() && t[i] == b'"' {
                let quote_line = line;
                i += 1;
                loop {
                    if i >= t.len() {
                        let mut m = StrBuilder::new(48);
                        let _ = write!(m, "csv: unterminated quote starting on line {quote_line}");
                        return Err(bad_input(m.finish()));
                    }
                    if t[i] == b'"' {
                        if i + 1 < t.len() && t[i + 1] == b'"' {
                            f.push(b"\"");
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    if t[i] == b'\n' {
                        line += 1;
                    }
                    f.push(&t[i..i + 1]);
                    i += 1;
                }
            }
            let start = i;
            while i < t.len() && t[i] != sep && csv_line_end(t, i) == 0 {
                i += 1;
            }
            f.push(&t[start..i]);
            row = list_push(row, f.finish());
            if i < t.len() && t[i] == sep {
                i += 1;
                continue;
            }
            if i < t.len() {
                i += csv_line_end(t, i);
                line += 1;
            }
            break;
        }
        rows = list_push(rows, row);
    }
    Ok((rows, starts))
}

fn csv_result(t: &[u8], sep: u8) -> i64 {
    match csv_table(t, sep) {
        Ok((rows, _)) => ok_v(rows),
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn csv_parse(s: i64) -> i64 {
    csv_result(bytes(s), b',')
}

fn csv_sep(sep: i64) -> Result<u8, i64> {
    match bytes(sep) {
        [c] if c.is_ascii() && !matches!(c, b'"' | b'\r' | b'\n') => Ok(*c),
        _ => Err(bad_input(new_str(&[
            b"csv: the separator must be one ASCII character other than a quote or a line break",
        ]))),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn csv_parse_sep(s: i64, sep: i64) -> i64 {
    match csv_sep(sep) {
        Ok(c) => csv_result(bytes(s), c),
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn csv_records(s: i64) -> i64 {
    csv_records_of(bytes(s), b',')
}

#[unsafe(no_mangle)]
pub extern "C" fn csv_records_sep(s: i64, sep: i64) -> i64 {
    match csv_sep(sep) {
        Ok(c) => csv_records_of(bytes(s), c),
        Err(e) => e,
    }
}

fn csv_records_of(t: &[u8], sep: u8) -> i64 {
    let (rows, starts) = match csv_table(t, sep) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let mut out = list_new(0);
    if list_len(rows) == 0 {
        return ok_v(out);
    }
    let header = list_at(rows, 0);
    let names = elems(header);
    for (j, name) in names.iter().enumerate() {
        if names[..j].iter().any(|n| bytes(*n) == bytes(*name)) {
            return bad_input(new_str(&[
                b"csv: the header has `",
                bytes(*name),
                b"` twice",
            ]));
        }
    }
    for r in 1..list_len(rows) {
        let row = list_at(rows, r);
        if list_len(row) != list_len(header) {
            let mut m = StrBuilder::new(64);
            let n = list_len(row);
            let _ = write!(
                m,
                "csv: line {} has {} field{}, but the header has {}",
                list_at(starts, r),
                n,
                if n == 1 { "" } else { "s" },
                list_len(header)
            );
            return bad_input(m.finish());
        }
        let mut rec = 0;
        for (j, v) in elems(row).iter().enumerate() {
            rec = map_set(rec, names[j], *v, 1);
        }
        out = list_push(out, rec);
    }
    ok_v(out)
}

#[unsafe(no_mangle)]
pub extern "C" fn csv_to_str(rows: i64) -> i64 {
    let mut out = StrBuilder::new(64);
    for row in elems(rows).iter() {
        let fields = elems(*row);
        for (j, f) in fields.iter().enumerate() {
            if j > 0 {
                out.push(b",");
            }
            let b2 = bytes(*f);
            let quote = b2.iter().any(|c| matches!(c, b',' | b'"' | b'\n' | b'\r'))
                || (b2.is_empty() && fields.len() == 1);
            if quote {
                out.push(b"\"");
                for c in b2 {
                    out.push(if *c == b'"' {
                        b"\"\""
                    } else {
                        core::slice::from_ref(c)
                    });
                }
                out.push(b"\"");
            } else {
                out.push(b2);
            }
        }
        out.push(b"\n");
    }
    out.finish()
}

const JSON_MAX_DEPTH: i64 = 128;

fn json_node(tag: i64, payload: i64, depth: i64) -> i64 {
    obj(&[tag, payload, depth])
}

fn json_tag(j: i64) -> i64 {
    let t = word(j, 0);
    if !(0..=5).contains(&t) {
        trap(TRAP_BAD_VALUE);
    }
    t
}

fn json_payload(j: i64) -> i64 {
    word(j, 1)
}

fn json_depth(j: i64) -> i64 {
    json_tag(j);
    word(j, 2)
}

fn max_value_depth(n: i64) -> i64 {
    if n == 0 {
        return 0;
    }
    json_depth(word(n, VAL))
        .max(max_value_depth(word(n, LEFT)))
        .max(max_value_depth(word(n, RIGHT)))
}

fn json_wrap(tag: i64, payload: i64) -> i64 {
    json_container(tag, payload).unwrap_or_else(|| trap(TRAP_JSON_DEPTH))
}

fn json_container(tag: i64, payload: i64) -> Option<i64> {
    let inner = if tag == 4 {
        elems(payload)
            .iter()
            .map(|x| json_depth(*x))
            .max()
            .unwrap_or(0)
    } else {
        max_value_depth(payload)
    };
    if inner >= JSON_MAX_DEPTH {
        None
    } else {
        Some(json_node(tag, payload, inner + 1))
    }
}

struct JsonReader<'a> {
    t: &'a [u8],
    i: usize,
}

impl JsonReader<'_> {
    fn fail(&self, at: usize, what: &[u8]) -> i64 {
        let (mut line, mut col) = (1, 1);
        for &c in &self.t[..at] {
            if c == b'\n' {
                line += 1;
                col = 1;
            } else if c & 0xC0 != 0x80 {
                col += 1;
            }
        }
        let mut m = StrBuilder::new(64);
        m.push(b"json: ");
        m.push(what);
        let _ = write!(m, " at line {line}, column {col}");
        bad_input(m.finish())
    }

    fn at(&self, k: usize) -> Option<u8> {
        self.t.get(k).copied()
    }

    fn space(&mut self) {
        while matches!(self.at(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn literal(&mut self, w: &[u8], node: (i64, i64)) -> Result<i64, i64> {
        if self.t[self.i..].starts_with(w) {
            self.i += w.len();
            Ok(json_node(node.0, node.1, 0))
        } else {
            Err(self.fail(self.i, b"expected a value"))
        }
    }

    fn value(&mut self, level: i64) -> Result<i64, i64> {
        self.space();
        match self.at(self.i) {
            Some(b'[') => self.array(level),
            Some(b'{') => self.object(level),
            Some(b'"') => Ok(json_node(3, self.string()?, 0)),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.literal(b"true", (1, 1)),
            Some(b'f') => self.literal(b"false", (1, 0)),
            Some(b'n') => self.literal(b"null", (0, 0)),
            _ => Err(self.fail(self.i, b"expected a value")),
        }
    }

    fn array(&mut self, level: i64) -> Result<i64, i64> {
        if level >= JSON_MAX_DEPTH {
            return Err(self.fail(self.i, b"nesting deeper than 128 levels"));
        }
        self.i += 1;
        let mut xs = list_new(0);
        self.space();
        if self.at(self.i) == Some(b']') {
            self.i += 1;
            return Ok(json_node(4, xs, 1));
        }
        loop {
            xs = list_push(xs, self.value(level + 1)?);
            self.space();
            match self.at(self.i) {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(json_wrap(4, xs));
                }
                _ => return Err(self.fail(self.i, b"expected `,` or `]`")),
            }
        }
    }

    fn object(&mut self, level: i64) -> Result<i64, i64> {
        if level >= JSON_MAX_DEPTH {
            return Err(self.fail(self.i, b"nesting deeper than 128 levels"));
        }
        self.i += 1;
        let mut m = 0;
        self.space();
        if self.at(self.i) == Some(b'}') {
            self.i += 1;
            return Ok(json_node(5, 0, 1));
        }
        loop {
            self.space();
            if self.at(self.i) != Some(b'"') {
                return Err(self.fail(self.i, b"expected a string key"));
            }
            let k = self.string()?;
            self.space();
            if self.at(self.i) != Some(b':') {
                return Err(self.fail(self.i, b"expected `:`"));
            }
            self.i += 1;
            let v = self.value(level + 1)?;
            m = map_set(m, k, v, 1);
            self.space();
            match self.at(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(json_wrap(5, m));
                }
                _ => return Err(self.fail(self.i, b"expected `,` or `}`")),
            }
        }
    }

    fn hex4(&self, k: usize) -> Option<u32> {
        let h = self.t.get(k..k + 4)?;
        let mut v = 0;
        for &c in h {
            v = v * 16 + (c as char).to_digit(16)?;
        }
        Some(v)
    }

    fn string(&mut self) -> Result<i64, i64> {
        let open = self.i;
        self.i += 1;
        let mut out = StrBuilder::new(16);
        loop {
            let Some(c) = self.at(self.i) else {
                return Err(self.fail(open, b"unterminated string"));
            };
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok(out.finish());
                }
                b'\\' => {
                    let start = self.i;
                    let simple = match self.at(self.i + 1) {
                        Some(b'"') => Some(b'"'),
                        Some(b'\\') => Some(b'\\'),
                        Some(b'/') => Some(b'/'),
                        Some(b'b') => Some(8),
                        Some(b'f') => Some(12),
                        Some(b'n') => Some(b'\n'),
                        Some(b'r') => Some(b'\r'),
                        Some(b't') => Some(b'\t'),
                        _ => None,
                    };
                    if let Some(e) = simple {
                        out.push(&[e]);
                        self.i += 2;
                        continue;
                    }
                    let bad = |r: &Self| r.fail(start, b"invalid escape");
                    if self.at(self.i + 1) != Some(b'u') {
                        return Err(bad(self));
                    }
                    let Some(hi) = self.hex4(self.i + 2) else {
                        return Err(bad(self));
                    };
                    self.i += 6;
                    let code = if (0xD800..0xDC00).contains(&hi) {
                        let lo = if self.at(self.i) == Some(b'\\')
                            && self.at(self.i + 1) == Some(b'u')
                        {
                            self.hex4(self.i + 2)
                        } else {
                            None
                        };
                        match lo {
                            Some(lo) if (0xDC00..0xE000).contains(&lo) => {
                                self.i += 6;
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            }
                            _ => return Err(bad(self)),
                        }
                    } else if (0xDC00..0xE000).contains(&hi) {
                        return Err(bad(self));
                    } else {
                        hi
                    };
                    let mut buf = [0u8; 4];
                    let ch = char::from_u32(code).unwrap_or('\u{fffd}');
                    out.push(ch.encode_utf8(&mut buf).as_bytes());
                }
                0..=0x1F => return Err(self.fail(self.i, b"control character in string")),
                _ => {
                    let start = self.i;
                    while matches!(self.at(self.i), Some(c) if c != b'"' && c != b'\\' && c >= 0x20)
                    {
                        self.i += 1;
                    }
                    out.push(&self.t[start..self.i]);
                }
            }
        }
    }

    fn number(&mut self) -> Result<i64, i64> {
        let start = self.i;
        while matches!(
            self.at(self.i),
            Some(b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E')
        ) {
            self.i += 1;
        }
        let s = &self.t[start..self.i];
        if !json_number_ok(s) {
            return Err(self.fail(start, b"invalid number"));
        }
        Ok(json_node(2, new_str(&[s]), 0))
    }
}

fn json_number_ok(s: &[u8]) -> bool {
    let digits = |i: &mut usize| {
        let from = *i;
        while matches!(s.get(*i), Some(b'0'..=b'9')) {
            *i += 1;
        }
        *i > from
    };
    let mut i = usize::from(s.first() == Some(&b'-'));
    match s.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => {
            digits(&mut i);
        }
        _ => return false,
    }
    if s.get(i) == Some(&b'.') {
        i += 1;
        if !digits(&mut i) {
            return false;
        }
    }
    if matches!(s.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(s.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if !digits(&mut i) {
            return false;
        }
    }
    i == s.len()
}

#[unsafe(no_mangle)]
pub extern "C" fn json_parse(s: i64) -> i64 {
    let t = bytes(s);
    let t = t.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(t);
    let mut r = JsonReader { t, i: 0 };
    let v = match r.value(0) {
        Ok(v) => v,
        Err(e) => return e,
    };
    r.space();
    if r.i < t.len() {
        return r.fail(r.i, b"unexpected text after the value");
    }
    ok_v(v)
}

fn json_quote(out: &mut StrBuilder, s: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(b"\"");
    let mut from = 0;
    for (i, &c) in s.iter().enumerate() {
        let esc: &[u8] = match c {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            b'\n' => b"\\n",
            b'\r' => b"\\r",
            b'\t' => b"\\t",
            8 => b"\\b",
            12 => b"\\f",
            0..=0x1F => &[
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[(c >> 4) as usize],
                HEX[(c & 15) as usize],
            ],
            _ => continue,
        };
        out.push(&s[from..i]);
        out.push(esc);
        from = i + 1;
    }
    out.push(&s[from..]);
    out.push(b"\"");
}

fn json_break(out: &mut StrBuilder, indent: usize, level: usize) {
    if indent > 0 {
        out.push(b"\n");
        for _ in 0..indent * level {
            out.push(b" ");
        }
    }
}

fn json_members(out: &mut StrBuilder, n: i64, first: &mut bool, indent: usize, level: usize) {
    if n == 0 {
        return;
    }
    json_members(out, word(n, LEFT), first, indent, level);
    if !*first {
        out.push(b",");
    }
    *first = false;
    json_break(out, indent, level + 1);
    json_quote(out, bytes(word(n, KEY)));
    out.push(if indent > 0 { &b": "[..] } else { &b":"[..] });
    json_write(out, word(n, VAL), indent, level + 1);
    json_members(out, word(n, RIGHT), first, indent, level);
}

fn json_write(out: &mut StrBuilder, j: i64, indent: usize, level: usize) {
    let p = json_payload(j);
    match json_tag(j) {
        0 => out.push(b"null"),
        1 => out.push(if p != 0 { &b"true"[..] } else { &b"false"[..] }),
        2 => out.push(bytes(p)),
        3 => json_quote(out, bytes(p)),
        4 => {
            let xs = elems(p);
            if xs.is_empty() {
                out.push(b"[]");
                return;
            }
            out.push(b"[");
            for (k, x) in xs.iter().enumerate() {
                if k > 0 {
                    out.push(b",");
                }
                json_break(out, indent, level + 1);
                json_write(out, *x, indent, level + 1);
            }
            json_break(out, indent, level);
            out.push(b"]");
        }
        _ => {
            if p == 0 {
                out.push(b"{}");
                return;
            }
            out.push(b"{");
            json_members(out, p, &mut true, indent, level);
            json_break(out, indent, level);
            out.push(b"}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn json_to_str(j: i64) -> i64 {
    let mut out = StrBuilder::new(64);
    json_write(&mut out, j, 0, 0);
    out.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn json_pretty(j: i64) -> i64 {
    let mut out = StrBuilder::new(64);
    json_write(&mut out, j, 2, 0);
    out.finish()
}

fn json_found(tag: i64) -> &'static [u8] {
    match tag {
        0 => b"null",
        1 => b"a boolean",
        2 => b"a number",
        3 => b"a string",
        4 => b"an array",
        _ => b"an object",
    }
}

fn json_want(j: i64, tag: i64, want: &[u8]) -> Result<i64, i64> {
    let t = json_tag(j);
    if t == tag {
        Ok(json_payload(j))
    } else {
        Err(bad_input(new_str(&[
            b"json: expected ",
            want,
            b", found ",
            json_found(t),
        ])))
    }
}

fn json_result(r: Result<i64, i64>) -> i64 {
    match r {
        Ok(v) => ok_v(v),
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn json_get(j: i64, key: i64) -> i64 {
    json_result(
        json_want(j, 5, b"an object").and_then(|m| match find(m, key, 1) {
            0 => Err(bad_input(new_str(&[
                b"json: field `",
                bytes(key),
                b"` is missing",
            ]))),
            n => Ok(word(n, VAL)),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn json_at(j: i64, i: i64) -> i64 {
    json_result(json_want(j, 4, b"an array").and_then(|xs| {
        if i >= 0 && i < list_len(xs) {
            Ok(list_at(xs, i))
        } else {
            let mut m = StrBuilder::new(64);
            let _ = write!(
                m,
                "json: index {i} is out of range for an array of length {}",
                list_len(xs)
            );
            Err(bad_input(m.finish()))
        }
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn json_has(j: i64, key: i64) -> i64 {
    b(json_tag(j) == 5 && find(json_payload(j), key, 1) != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_kind(j: i64) -> i64 {
    let name: &[u8] = match json_tag(j) {
        0 => b"null",
        1 => b"boolean",
        2 => b"number",
        3 => b"string",
        4 => b"array",
        _ => b"object",
    };
    new_str(&[name])
}

#[unsafe(no_mangle)]
pub extern "C" fn json_as_str(j: i64) -> i64 {
    json_result(json_want(j, 3, b"a string"))
}

#[unsafe(no_mangle)]
pub extern "C" fn json_as_bool(j: i64) -> i64 {
    json_result(json_want(j, 1, b"a boolean"))
}

#[unsafe(no_mangle)]
pub extern "C" fn json_as_list(j: i64) -> i64 {
    json_result(json_want(j, 4, b"an array"))
}

#[unsafe(no_mangle)]
pub extern "C" fn json_as_map(j: i64) -> i64 {
    json_result(json_want(j, 5, b"an object"))
}

#[unsafe(no_mangle)]
pub extern "C" fn json_as_dec(j: i64) -> i64 {
    json_result(
        json_want(j, 2, b"a number").and_then(|t| match parse_decimal(bytes(t)) {
            Some((m, s)) => Ok(mk_dec(m, s)),
            None => Err(bad_input(new_str(&[
                b"json: number `",
                bytes(t),
                b"` does not fit a Dec",
            ]))),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn json_as_int(j: i64) -> i64 {
    json_result(json_want(j, 2, b"a number").and_then(|t| {
        let fail = |why: &[u8]| Err(bad_input(new_str(&[b"json: number `", bytes(t), why])));
        match parse_decimal(bytes(t)) {
            Some((m, s)) if m % pow10(s) != 0 => fail(b"` is not a whole number"),
            Some((m, s)) => match i64::try_from(m / pow10(s)) {
                Ok(n) => Ok(n),
                Err(_) => fail(b"` does not fit an Int"),
            },
            None => fail(b"` does not fit an Int"),
        }
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn json_null() -> i64 {
    json_node(0, 0, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_bool(v: i64) -> i64 {
    json_node(1, i64::from(v != 0), 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_int(n: i64) -> i64 {
    json_node(2, int_to_str(n), 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_dec(d: i64) -> i64 {
    json_node(2, dec_to_str(d), 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_string(s: i64) -> i64 {
    text(s);
    json_node(3, s, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_array(xs: i64) -> i64 {
    json_wrap(4, xs)
}

#[unsafe(no_mangle)]
pub extern "C" fn json_object(m: i64) -> i64 {
    json_wrap(5, m)
}

const DATE_MIN: i64 = -719_162;
const DATE_MAX: i64 = 2_932_896;
const MS_PER_DAY: i64 = 86_400_000;

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn date_ok(d: i64) -> i64 {
    if !(DATE_MIN..=DATE_MAX).contains(&d) {
        trap(TRAP_BAD_VALUE);
    }
    d
}

fn date_in_range(d: Option<i64>) -> i64 {
    match d {
        Some(d) if (DATE_MIN..=DATE_MAX).contains(&d) => d,
        _ => trap(TRAP_DATE_RANGE),
    }
}

fn civil_ok(y: i64, m: i64, d: i64) -> Option<i64> {
    let valid =
        (1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m);
    valid.then(|| days_from_civil(y, m, d))
}

fn two_digits_at(t: &[u8], from: usize, n: usize) -> Option<i64> {
    let mut v = 0;
    for &c in t.get(from..from + n)? {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + i64::from(c - b'0');
    }
    Some(v)
}

fn parse_ymd(t: &[u8]) -> Option<i64> {
    if t.get(4) != Some(&b'-') || t.get(7) != Some(&b'-') {
        return None;
    }
    civil_ok(
        two_digits_at(t, 0, 4)?,
        two_digits_at(t, 5, 2)?,
        two_digits_at(t, 8, 2)?,
    )
}

fn write_ymd(out: &mut StrBuilder, d: i64) {
    let (y, m, dd) = civil_from_days(d);
    let _ = write!(out, "{y:04}-{m:02}-{dd:02}");
}

#[unsafe(no_mangle)]
pub extern "C" fn date_parse(s: i64) -> i64 {
    let t = bytes(s);
    match parse_ymd(t).filter(|_| t.len() == 10) {
        Some(d) => ok_v(d),
        None => bad_input(new_str(&[b"invalid date: ", t, b" (expected YYYY-MM-DD)"])),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn date_to_str(d: i64) -> i64 {
    let mut out = StrBuilder::new(10);
    write_ymd(&mut out, date_ok(d));
    out.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn date_new(y: i64, m: i64, d: i64) -> i64 {
    match civil_ok(y, m, d) {
        Some(n) => ok_v(n),
        None => {
            let mut msg = StrBuilder::new(48);
            let _ = write!(msg, "invalid date: year {y}, month {m}, day {d}");
            bad_input(msg.finish())
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn date_year(d: i64) -> i64 {
    civil_from_days(date_ok(d)).0
}

#[unsafe(no_mangle)]
pub extern "C" fn date_month(d: i64) -> i64 {
    civil_from_days(date_ok(d)).1
}

#[unsafe(no_mangle)]
pub extern "C" fn date_day(d: i64) -> i64 {
    civil_from_days(date_ok(d)).2
}

#[unsafe(no_mangle)]
pub extern "C" fn date_weekday(d: i64) -> i64 {
    (date_ok(d) + 3).rem_euclid(7) + 1
}

#[unsafe(no_mangle)]
pub extern "C" fn date_add_days(d: i64, n: i64) -> i64 {
    date_in_range(date_ok(d).checked_add(n))
}

#[unsafe(no_mangle)]
pub extern "C" fn date_add_months(d: i64, n: i64) -> i64 {
    let (y, m, day) = civil_from_days(date_ok(d));
    let total = match (y * 12 + m - 1).checked_add(n) {
        Some(t) => t,
        None => trap(TRAP_DATE_RANGE),
    };
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    if !(1..=9999).contains(&ny) {
        trap(TRAP_DATE_RANGE);
    }
    days_from_civil(ny, nm, day.min(days_in_month(ny, nm)))
}

#[unsafe(no_mangle)]
pub extern "C" fn date_days_between(a: i64, b: i64) -> i64 {
    date_ok(b) - date_ok(a)
}

#[unsafe(no_mangle)]
pub extern "C" fn date_from_ms(ms: i64) -> i64 {
    date_in_range(Some(ms.div_euclid(MS_PER_DAY)))
}

#[unsafe(no_mangle)]
pub extern "C" fn date_to_ms(d: i64) -> i64 {
    date_ok(d) * MS_PER_DAY
}

fn parse_datetime(t: &[u8]) -> Option<i64> {
    let day = parse_ymd(t)?;
    if !matches!(t.get(10), Some(b'T' | b't' | b' '))
        || t.get(13) != Some(&b':')
        || t.get(16) != Some(&b':')
    {
        return None;
    }
    let (h, mi, s) = (
        two_digits_at(t, 11, 2)?,
        two_digits_at(t, 14, 2)?,
        two_digits_at(t, 17, 2)?,
    );
    if h > 23 || mi > 59 || s > 59 {
        return None;
    }
    let mut i = 19;
    let mut milli = 0;
    if t.get(i) == Some(&b'.') {
        let start = i + 1;
        i = start;
        while matches!(t.get(i), Some(c) if c.is_ascii_digit()) {
            i += 1;
        }
        let n = i - start;
        if n == 0 || n > 9 {
            return None;
        }
        for k in 0..3 {
            milli = milli * 10
                + if k < n {
                    i64::from(t[start + k] - b'0')
                } else {
                    0
                };
        }
    }
    let offset = match t.get(i) {
        Some(b'Z' | b'z') => {
            i += 1;
            0
        }
        Some(&c @ (b'+' | b'-')) => {
            if t.get(i + 3) != Some(&b':') {
                return None;
            }
            let (oh, om) = (two_digits_at(t, i + 1, 2)?, two_digits_at(t, i + 4, 2)?);
            if oh > 23 || om > 59 {
                return None;
            }
            i += 6;
            let o = (oh * 60 + om) * 60_000;
            if c == b'+' { o } else { -o }
        }
        _ => return None,
    };
    if i != t.len() {
        return None;
    }
    Some(day * MS_PER_DAY + ((h * 60 + mi) * 60 + s) * 1000 + milli - offset)
}

#[unsafe(no_mangle)]
pub extern "C" fn date_parse_datetime(s: i64) -> i64 {
    let t = bytes(s);
    match parse_datetime(t) {
        Some(ms) => ok_v(ms),
        None => bad_input(new_str(&[
            b"invalid date and time: ",
            t,
            b" (expected YYYY-MM-DDTHH:MM:SS with Z or an offset such as +05:30)",
        ])),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn date_format_datetime(ms: i64) -> i64 {
    let d = date_in_range(Some(ms.div_euclid(MS_PER_DAY)));
    let r = ms.rem_euclid(MS_PER_DAY);
    let mut out = StrBuilder::new(24);
    write_ymd(&mut out, d);
    let _ = write!(
        out,
        "T{:02}:{:02}:{:02}.{:03}Z",
        r / 3_600_000,
        r / 60_000 % 60,
        r / 1000 % 60,
        r % 1000
    );
    out.finish()
}
