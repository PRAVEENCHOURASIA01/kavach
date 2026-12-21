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
            return bad_input(new_str(&[b"csv: the header has `", bytes(*name), b"` twice"]));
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
                    out.push(if *c == b'"' { b"\"\"" } else { core::slice::from_ref(c) });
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
