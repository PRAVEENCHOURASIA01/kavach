use std::cmp::Ordering;

pub const MAX_SCALE: u32 = 18;
const MAX_DIGITS: usize = 38;

#[derive(Debug, Clone, Copy)]
pub struct Dec {
    pub m: i128,
    pub s: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Overflow,
    Places,
    DivideByZero,
}

impl Fault {
    pub fn message(self) -> &'static str {
        match self {
            Fault::Overflow => "decimal overflow",
            Fault::Places => "decimal places must be between 0 and 18",
            Fault::DivideByZero => "division by zero",
        }
    }
}

type D = Result<Dec, Fault>;

fn ten(n: u32) -> i128 {
    10i128.pow(n)
}

fn make(m: Option<i128>, s: u32) -> D {
    match m {
        Some(m) if m.unsigned_abs() < ten(38) as u128 => Ok(Dec { m, s }),
        _ => Err(Fault::Overflow),
    }
}

fn rounded(n: i128, d: i128) -> Option<i128> {
    let q = n.checked_div(d)?;
    let r = n.checked_rem(d)?;
    if r.unsigned_abs() * 2 >= d.unsigned_abs() && r != 0 {
        Some(if (n < 0) == (d < 0) { q + 1 } else { q - 1 })
    } else {
        Some(q)
    }
}

fn places(p: i64) -> Result<u32, Fault> {
    u32::try_from(p)
        .ok()
        .filter(|p| *p <= MAX_SCALE)
        .ok_or(Fault::Places)
}

impl Dec {
    pub fn from_int(n: i64) -> Dec {
        Dec {
            m: i128::from(n),
            s: 0,
        }
    }

    fn at(self, s: u32) -> Option<i128> {
        self.m.checked_mul(ten(s - self.s))
    }

    pub fn add(self, o: Dec) -> D {
        let s = self.s.max(o.s);
        make(
            self.at(s).zip(o.at(s)).and_then(|(a, b)| a.checked_add(b)),
            s,
        )
    }

    pub fn sub(self, o: Dec) -> D {
        let s = self.s.max(o.s);
        make(
            self.at(s).zip(o.at(s)).and_then(|(a, b)| a.checked_sub(b)),
            s,
        )
    }

    pub fn mul(self, o: Dec) -> D {
        let p = self.m.checked_mul(o.m).ok_or(Fault::Overflow)?;
        let s = self.s + o.s;
        if s <= MAX_SCALE {
            make(Some(p), s)
        } else {
            make(rounded(p, ten(s - MAX_SCALE)), MAX_SCALE)
        }
    }

    pub fn neg(self) -> Dec {
        Dec {
            m: -self.m,
            s: self.s,
        }
    }

    pub fn abs(self) -> Dec {
        Dec {
            m: self.m.abs(),
            s: self.s,
        }
    }

    pub fn cmp(self, o: Dec) -> Ordering {
        let whole = |d: Dec| d.m / ten(d.s);
        let frac = |d: Dec| (d.m % ten(d.s)) * ten(MAX_SCALE - d.s);
        self.m
            .signum()
            .cmp(&o.m.signum())
            .then(whole(self).cmp(&whole(o)))
            .then(frac(self).cmp(&frac(o)))
    }

    pub fn round(self, p: i64) -> D {
        let p = places(p)?;
        if p >= self.s {
            make(self.at(p), p)
        } else {
            make(rounded(self.m, ten(self.s - p)), p)
        }
    }

    pub fn div(self, o: Dec, p: i64) -> D {
        let p = places(p)?;
        if o.m == 0 {
            return Err(Fault::DivideByZero);
        }
        let k = i64::from(o.s) + i64::from(p) - i64::from(self.s);
        let (n, d) = if k >= 0 {
            (self.m.checked_mul(ten(k as u32)), Some(o.m))
        } else {
            (Some(self.m), o.m.checked_mul(ten((-k) as u32)))
        };
        let (n, d) = n.zip(d).ok_or(Fault::Overflow)?;
        make(rounded(n, d), p)
    }

    pub fn to_int(self) -> Option<i64> {
        i64::try_from(self.m / ten(self.s)).ok()
    }

    pub fn render(self) -> String {
        let digits = format!(
            "{:0>width$}",
            self.m.unsigned_abs(),
            width = self.s as usize + 1
        );
        let (whole, frac) = digits.split_at(digits.len() - self.s as usize);
        let sign = if self.m < 0 { "-" } else { "" };
        if frac.is_empty() {
            format!("{sign}{whole}")
        } else {
            format!("{sign}{whole}.{frac}")
        }
    }

    pub fn parse(text: &str) -> Option<Dec> {
        let (neg, rest) = match text.as_bytes().first() {
            Some(b'-') => (true, &text[1..]),
            Some(b'+') => (false, &text[1..]),
            _ => (false, text),
        };
        let (num, exp) = match rest.find(['e', 'E']) {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        let (whole, frac) = num.split_once('.').unwrap_or((num, ""));
        let all_digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        if !all_digits(whole) || !all_digits(frac) || whole.len() + frac.len() == 0 {
            return None;
        }
        let exponent = match exp {
            None => 0,
            Some(e) => {
                let (eneg, ed) = match e.as_bytes().first() {
                    Some(b'-') => (true, &e[1..]),
                    Some(b'+') => (false, &e[1..]),
                    _ => (false, e),
                };
                if ed.is_empty() || !all_digits(ed) {
                    return None;
                }
                let v = ed
                    .bytes()
                    .fold(0i64, |acc, b| (acc * 10 + i64::from(b - b'0')).min(100_000));
                if eneg { -v } else { v }
            }
        };
        let digits = format!("{whole}{frac}");
        let significant = digits.trim_start_matches('0');
        if significant.len() > MAX_DIGITS {
            return None;
        }
        let m: i128 = if significant.is_empty() {
            0
        } else {
            significant.parse().ok()?
        };
        let scale = frac.len() as i64 - exponent;
        if m == 0 {
            return Some(Dec {
                m: 0,
                s: scale.clamp(0, i64::from(MAX_SCALE)) as u32,
            });
        }
        let (m, scale) = if scale < 0 {
            if significant.len() as i64 - scale > MAX_DIGITS as i64 {
                return None;
            }
            (m * ten((-scale) as u32), 0)
        } else {
            (m, scale)
        };
        if scale > i64::from(MAX_SCALE) {
            return None;
        }
        Some(Dec {
            m: if neg { -m } else { m },
            s: scale as u32,
        })
    }
}
