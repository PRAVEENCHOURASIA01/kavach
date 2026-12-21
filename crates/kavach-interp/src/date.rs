pub const OUT_OF_RANGE: &str = "date out of range: years run from 1 to 9999";
const EPOCH: i64 = 719_162;
const DAY_MS: i64 = 86_400_000;

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn month_len(y: i64, m: i64) -> i64 {
    [
        31,
        if leap(y) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ][(m - 1) as usize]
}

fn before_year(y: i64) -> i64 {
    let p = y - 1;
    365 * p + p / 4 - p / 100 + p / 400
}

pub fn from_parts(y: i64, m: i64, d: i64) -> Option<i64> {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > month_len(y, m) {
        return None;
    }
    Some(before_year(y) + (1..m).map(|k| month_len(y, k)).sum::<i64>() + d - 1 - EPOCH)
}

pub fn in_range(n: i64) -> bool {
    from_parts(1, 1, 1) <= Some(n) && Some(n) <= from_parts(9999, 12, 31)
}

pub fn parts(n: i64) -> (i64, i64, i64) {
    assert!(in_range(n), "date {n} out of range");
    let t = n + EPOCH;
    let (mut lo, mut hi) = (1, 9999);
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if before_year(mid) <= t {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut rest = t - before_year(lo);
    let mut m = 1;
    while rest >= month_len(lo, m) {
        rest -= month_len(lo, m);
        m += 1;
    }
    (lo, m, rest + 1)
}

pub fn weekday(n: i64) -> i64 {
    (n + EPOCH).rem_euclid(7) + 1
}

pub fn render(n: i64) -> String {
    let (y, m, d) = parts(n);
    format!("{y:04}-{m:02}-{d:02}")
}

fn digits(s: &str, n: usize) -> Option<i64> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

pub fn parse(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.split('-').collect();
    match p.as_slice() {
        [y, m, d] => from_parts(digits(y, 4)?, digits(m, 2)?, digits(d, 2)?),
        _ => None,
    }
}

pub fn add_months(n: i64, k: i64) -> Option<i64> {
    let (y, m, d) = parts(n);
    let months = (y * 12 + m - 1).checked_add(k)?;
    let (ny, nm) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    if !(1..=9999).contains(&ny) {
        return None;
    }
    from_parts(ny, nm, d.min(month_len(ny, nm)))
}

pub fn from_ms(ms: i64) -> Option<i64> {
    let n = ms.div_euclid(DAY_MS);
    in_range(n).then_some(n)
}

pub fn to_ms(n: i64) -> i64 {
    n * DAY_MS
}

pub fn parse_datetime(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let day = parse(std::str::from_utf8(b.get(..10)?).ok()?)?;
    if !matches!(b.get(10), Some(b'T' | b't' | b' ')) {
        return None;
    }
    let hms: Vec<&str> = std::str::from_utf8(b.get(11..19)?)
        .ok()?
        .split(':')
        .collect();
    let [h, mi, sec] = hms.as_slice() else {
        return None;
    };
    let (h, mi, sec) = (digits(h, 2)?, digits(mi, 2)?, digits(sec, 2)?);
    if h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    let mut rest = std::str::from_utf8(&b[19..]).ok()?;
    let mut milli = 0;
    if let Some(r) = rest.strip_prefix('.') {
        let n = r.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 || n > 9 {
            return None;
        }
        milli = format!("{:0<3}", &r[..n.min(3)]).parse().ok()?;
        rest = &r[n..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.bytes().next()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (oh, om) = rest[1..].split_once(':')?;
            let (oh, om) = (digits(oh, 2)?, digits(om, 2)?);
            if oh > 23 || om > 59 {
                return None;
            }
            sign * (oh * 60 + om) * 60_000
        }
    };
    Some(day * DAY_MS + ((h * 60 + mi) * 60 + sec) * 1000 + milli - offset)
}

pub fn format_datetime(ms: i64) -> Option<String> {
    let day = from_ms(ms)?;
    let r = ms.rem_euclid(DAY_MS);
    Some(format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z",
        render(day),
        r / 3_600_000,
        (r / 60_000) % 60,
        (r / 1000) % 60,
        r % 1000
    ))
}
