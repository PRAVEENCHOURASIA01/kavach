use kavach_interp::{Io, Outcome as IOutcome};
use kavach_perm::Manifest;
use kavach_run::{Options, Outcome as ROutcome};
use std::io::Write;
use std::sync::{Arc, Mutex};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T {
    Int,
    Bool,
    Str,
    LInt,
    LStr,
    OInt,
    Map,
    Shape,
    IntFn,
}

const VALUE_TYPES: [T; 8] = [
    T::Int,
    T::Bool,
    T::Str,
    T::LInt,
    T::LStr,
    T::OInt,
    T::Map,
    T::Shape,
];

fn type_name(t: T) -> &'static str {
    match t {
        T::Int => "Int",
        T::Bool => "Bool",
        T::Str => "Str",
        T::LInt => "List<Int>",
        T::LStr => "List<Str>",
        T::OInt => "Option<Int>",
        T::Map => "Map<Str, Int>",
        T::Shape => "Shape",
        T::IntFn => "IntFn",
    }
}

const STRINGS: &[&str] = &[
    "",
    "a",
    "hello world",
    "  padded  ",
    "a,b,,c",
    "x\\ny\\n",
    "\\u{DC}n\\u{EF}c\\u{F6}d\\u{E9}",
    "stra\\u{DF}e",
    "\\u{1C5}ungla",
    "\\u{3A3}\\u{391}\\u{3A3}",
    "\\u{65E5}\\u{672C}",
    "42",
    "-17",
    "9999999999999999999",
    "+5",
    " 3",
    "a b\\tc",
    "\\u{130}",
    "q\\\"uote",
];

const SEPARATORS: &[&str] = &[",", " ", "", "ab", "\\n"];

const PRELUDE: &str = r#"struct Point {
    x: Int,
    y: Int,
}

enum Shape {
    Circle(Int),
    Rect(Int, Int),
    Dot,
}

type IntFn = fn(Int) -> Int;

fn inc(n: Int) -> Int {
    n + 1
}

fn dbl(n: Int) -> Int {
    n * 2
}

fn neg(n: Int) -> Int {
    -n
}

fn twice(f: IntFn, x: Int) -> Int {
    f(f(x))
}

fn rec(n: Int, acc: Int) -> Int {
    if n <= 0 {
        acc
    } else {
        rec(n - 1, acc + n)
    }
}

fn show_ints(xs: List<Int>) -> Str {
    var out = "";
    var first = true;
    for x in xs {
        if not first {
            out = out ++ ",";
        }
        out = out ++ int.to_str(x);
        first = false;
    }
    "[" ++ out ++ "]"
}

fn show_strs(xs: List<Str>) -> Str {
    "[" ++ str.join(xs, "|") ++ "]"
}

fn show_bool(b: Bool) -> Str {
    if b {
        "true"
    } else {
        "false"
    }
}

fn show_opt(o: Option<Int>) -> Str {
    match o {
        Some(n) => "Some(" ++ int.to_str(n) ++ ")",
        None => "None",
    }
}

fn show_map(m: Map<Str, Int>) -> Str {
    var out = "{";
    for k in map.keys(m) {
        let v = match map.get(m, k) {
            Some(n) => n,
            None => 0,
        };
        out = out ++ k ++ "=" ++ int.to_str(v) ++ ";";
    }
    out ++ "}"
}

fn area(s: Shape) -> Int {
    match s {
        Circle(r) => r * r,
        Rect(w, h) => w * h,
        Dot => 0,
    }
}

fn parse_sum(a: Str, b: Str) -> Result<Int, Error> {
    let x = int.parse(a)?;
    let y = int.parse(b)?;
    Ok(x + y)
}

fn first_word(s: Str) -> Option<Str> {
    let w = list.get(str.words(s), 0)?;
    Some(str.upper(w))
}
"#;

struct Gen {
    rng: Rng,
    locals: Vec<(String, T)>,
    counter: usize,
    fns: Vec<(String, Vec<T>, T)>,
}

impl Gen {
    fn fresh(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}{}", self.counter)
    }

    fn local_of(&mut self, t: T) -> Option<String> {
        let names: Vec<String> = self
            .locals
            .iter()
            .filter(|(_, lt)| *lt == t)
            .map(|(n, _)| n.clone())
            .collect();
        if names.is_empty() {
            None
        } else {
            Some(self.rng.pick(&names).clone())
        }
    }

    fn int_lit(&mut self) -> String {
        if self.rng.chance(8) {
            self.rng
                .pick(&[
                    "9223372036854775807",
                    "4611686018427387904",
                    "(-9223372036854775807 - 1)",
                    "3037000500",
                ])
                .to_string()
        } else {
            let n = self.rng.pick(&[0i64, 1, 2, 3, 5, 7, 10, 13, 100, -1, -4]);
            if *n < 0 {
                format!("-{}", -n)
            } else {
                n.to_string()
            }
        }
    }

    fn str_lit(&mut self) -> String {
        format!("\"{}\"", self.rng.pick(STRINGS))
    }

    fn expr(&mut self, t: T, depth: usize) -> String {
        if depth == 0 || self.rng.chance(25) {
            if let Some(v) = self.local_of(t)
                && self.rng.chance(60)
            {
                return v;
            }
            return self.leaf(t);
        }
        let d = depth - 1;
        match t {
            T::Int => self.int_expr(d),
            T::Bool => self.bool_expr(d),
            T::Str => self.str_expr(d),
            T::LInt => match self.rng.below(6) {
                0 => {
                    let n = self.rng.below(4);
                    let items: Vec<String> = (0..n).map(|_| self.expr(T::Int, d)).collect();
                    format!("[{}]", items.join(", "))
                }
                1 => format!(
                    "list.range({} % 8, {} % 8)",
                    self.paren(T::Int, d),
                    self.paren(T::Int, d)
                ),
                2 => format!(
                    "list.push({}, {})",
                    self.expr(T::LInt, d),
                    self.expr(T::Int, d)
                ),
                3 => format!(
                    "list.concat({}, {})",
                    self.expr(T::LInt, d),
                    self.expr(T::LInt, d)
                ),
                4 => format!("list.sort({})", self.expr(T::LInt, d)),
                _ => format!("list.reverse({})", self.expr(T::LInt, d)),
            },
            T::LStr => match self.rng.below(7) {
                0 => format!(
                    "str.split({}, \"{}\")",
                    self.expr(T::Str, d),
                    self.rng.pick(SEPARATORS)
                ),
                1 => format!("str.words({})", self.expr(T::Str, d)),
                2 => format!("str.lines({})", self.expr(T::Str, d)),
                3 => format!("[{}, {}]", self.expr(T::Str, d), self.expr(T::Str, d)),
                4 => format!("list.sort({})", self.expr(T::LStr, d)),
                5 => format!("map.keys({})", self.expr(T::Map, d)),
                _ => format!(
                    "list.push({}, {})",
                    self.expr(T::LStr, d),
                    self.expr(T::Str, d)
                ),
            },
            T::OInt => match self.rng.below(4) {
                0 => format!("Some({})", self.expr(T::Int, d)),
                1 => "None".to_string(),
                2 => format!(
                    "list.get({}, {})",
                    self.expr(T::LInt, d),
                    self.expr(T::Int, d)
                ),
                _ => format!(
                    "map.get({}, {})",
                    self.expr(T::Map, d),
                    self.expr(T::Str, d)
                ),
            },
            T::Map => match self.rng.below(3) {
                0 => format!(
                    "map.set({}, {}, {})",
                    self.expr(T::Map, d),
                    self.expr(T::Str, d),
                    self.expr(T::Int, d)
                ),
                1 => format!(
                    "map.remove({}, {})",
                    self.expr(T::Map, d),
                    self.expr(T::Str, d)
                ),
                _ => "map.empty()".to_string(),
            },
            T::Shape => match self.rng.below(4) {
                0 => format!("Circle({})", self.expr(T::Int, d)),
                1 => format!("Rect({}, {})", self.expr(T::Int, d), self.expr(T::Int, d)),
                2 => format!(
                    "if {} {{ {} }} else {{ Dot }}",
                    self.expr(T::Bool, d),
                    self.expr(T::Shape, d)
                ),
                _ => "Dot".to_string(),
            },
            T::IntFn => self.rng.pick(&["inc", "dbl", "neg"]).to_string(),
        }
    }

    fn leaf(&mut self, t: T) -> String {
        match t {
            T::Int => self.int_lit(),
            T::Bool => self.rng.pick(&["true", "false"]).to_string(),
            T::Str => self.str_lit(),
            T::LInt => "[1, 2, 3]".to_string(),
            T::LStr => "[\"b\", \"a\"]".to_string(),
            T::OInt => "None".to_string(),
            T::Map => "map.empty()".to_string(),
            T::Shape => "Dot".to_string(),
            T::IntFn => "inc".to_string(),
        }
    }

    fn paren(&mut self, t: T, d: usize) -> String {
        format!("({})", self.expr(t, d))
    }

    fn int_expr(&mut self, d: usize) -> String {
        match self.rng.below(16) {
            0..=3 => {
                let op = self.rng.pick(&["+", "-", "*", "/", "%"]);
                format!("({} {op} {})", self.expr(T::Int, d), self.expr(T::Int, d))
            }
            4 => format!("-{}", self.paren(T::Int, d)),
            5 => format!("str.len({})", self.expr(T::Str, d)),
            6 => format!("list.len({})", self.expr(T::LInt, d)),
            7 => {
                let x = self.fresh("x");
                let o = self.expr(T::OInt, d);
                self.locals.push((x.clone(), T::Int));
                let some = self.expr(T::Int, d);
                self.locals.pop();
                format!(
                    "match {o} {{ Some({x}) => {some}, None => {} }}",
                    self.expr(T::Int, d)
                )
            }
            8 => format!(
                "if {} {{ {} }} else {{ {} }}",
                self.expr(T::Bool, d),
                self.expr(T::Int, d),
                self.expr(T::Int, d)
            ),
            9 => format!("area({})", self.expr(T::Shape, d)),
            10 => format!(
                "Point(x: {}, y: {}).{}",
                self.expr(T::Int, d),
                self.expr(T::Int, d),
                self.rng.pick(&["x", "y"])
            ),
            11 => {
                if let Some(f) = self.local_of(T::IntFn) {
                    format!("{f}({})", self.expr(T::Int, d))
                } else {
                    let f = self.expr(T::IntFn, d);
                    format!("twice({f}, {})", self.expr(T::Int, d))
                }
            }
            12 => format!(
                "rec({} % 30, {})",
                self.paren(T::Int, d),
                self.expr(T::Int, d)
            ),
            13 => format!(
                "match int.parse({}) {{ Ok(n) => n, Err(_) => {} }}",
                self.expr(T::Str, d),
                self.expr(T::Int, d)
            ),
            14 => format!(
                "match {} {{ 0 => {}, 1 => {}, _ => {} }}",
                self.expr(T::Int, d),
                self.expr(T::Int, d),
                self.expr(T::Int, d),
                self.expr(T::Int, d)
            ),
            _ => {
                let candidates: Vec<(String, Vec<T>, T)> =
                    self.fns.iter().filter(|f| f.2 == T::Int).cloned().collect();
                if candidates.is_empty() {
                    return self.int_lit();
                }
                let (name, params, _) = self.rng.pick(&candidates).clone();
                let args: Vec<String> = params.iter().map(|p| self.expr(*p, d)).collect();
                format!("{name}({})", args.join(", "))
            }
        }
    }

    fn bool_expr(&mut self, d: usize) -> String {
        match self.rng.below(11) {
            0 => {
                let op = self.rng.pick(&["<", "<=", ">", ">=", "==", "!="]);
                format!("({} {op} {})", self.expr(T::Int, d), self.expr(T::Int, d))
            }
            1 => {
                let op = self.rng.pick(&["==", "!="]);
                format!("({} {op} {})", self.expr(T::Str, d), self.expr(T::Str, d))
            }
            2 => format!("({} == {})", self.expr(T::Bool, d), self.expr(T::Bool, d)),
            3 => format!("not {}", self.paren(T::Bool, d)),
            4 => format!("({} and {})", self.expr(T::Bool, d), self.expr(T::Bool, d)),
            5 => format!("({} or {})", self.expr(T::Bool, d), self.expr(T::Bool, d)),
            6 => format!(
                "str.contains({}, {})",
                self.expr(T::Str, d),
                self.expr(T::Str, d)
            ),
            7 => format!(
                "str.starts_with({}, {})",
                self.expr(T::Str, d),
                self.expr(T::Str, d)
            ),
            8 => format!(
                "str.ends_with({}, {})",
                self.expr(T::Str, d),
                self.expr(T::Str, d)
            ),
            9 => format!(
                "map.has({}, {})",
                self.expr(T::Map, d),
                self.expr(T::Str, d)
            ),
            _ => format!(
                "(list.len({}) > {})",
                self.expr(T::LInt, d),
                self.expr(T::Int, d)
            ),
        }
    }

    fn str_expr(&mut self, d: usize) -> String {
        match self.rng.below(13) {
            0 | 1 => format!("({} ++ {})", self.expr(T::Str, d), self.expr(T::Str, d)),
            2 => format!("int.to_str({})", self.expr(T::Int, d)),
            3 => format!("str.upper({})", self.expr(T::Str, d)),
            4 => format!("str.lower({})", self.expr(T::Str, d)),
            5 => format!("str.trim({})", self.expr(T::Str, d)),
            6 => format!(
                "str.join({}, {})",
                self.expr(T::LStr, d),
                self.expr(T::Str, d)
            ),
            7 => format!(
                "match str.slice({}, {}, {}) {{ Some(t) => t, None => \"?\" }}",
                self.expr(T::Str, d),
                self.expr(T::Int, d),
                self.expr(T::Int, d)
            ),
            8 => format!(
                "if {} {{ {} }} else {{ {} }}",
                self.expr(T::Bool, d),
                self.expr(T::Str, d),
                self.expr(T::Str, d)
            ),
            9 => format!("show_ints({})", self.expr(T::LInt, d)),
            10 => format!(
                "match first_word({}) {{ Some(w) => w, None => \"\" }}",
                self.expr(T::Str, d)
            ),
            11 => format!(
                "match {} {{ \"a\" => {}, \"\" => {}, _ => {} }}",
                self.expr(T::Str, d),
                self.expr(T::Str, d),
                self.expr(T::Str, d),
                self.expr(T::Str, d)
            ),
            _ => {
                let candidates: Vec<(String, Vec<T>, T)> =
                    self.fns.iter().filter(|f| f.2 == T::Str).cloned().collect();
                if candidates.is_empty() {
                    return self.str_lit();
                }
                let (name, params, _) = self.rng.pick(&candidates).clone();
                let args: Vec<String> = params.iter().map(|p| self.expr(*p, d)).collect();
                format!("{name}({})", args.join(", "))
            }
        }
    }

    fn show(&mut self, t: T, e: &str) -> String {
        match t {
            T::Int => format!("int.to_str({e})"),
            T::Bool => format!("show_bool({e})"),
            T::Str => e.to_string(),
            T::LInt => format!("show_ints({e})"),
            T::LStr => format!("show_strs({e})"),
            T::OInt => format!("show_opt({e})"),
            T::Map => format!("show_map({e})"),
            T::Shape => format!("int.to_str(area({e}))"),
            T::IntFn => format!("int.to_str({e}(1))"),
        }
    }

    fn function(&mut self, index: usize) -> String {
        let ret = *self.rng.pick(&[T::Int, T::Str]);
        let params: Vec<T> = match self.rng.below(3) {
            0 => vec![T::Int, T::Int],
            1 => vec![T::Str, T::Int],
            _ => vec![T::LInt],
        };
        let names: Vec<String> = (0..params.len()).map(|i| format!("p{i}")).collect();
        self.locals = names.iter().cloned().zip(params.iter().copied()).collect();
        let mut body = String::new();
        for _ in 0..self.rng.below(3) {
            let t = *self.rng.pick(&VALUE_TYPES);
            let v = self.fresh("v");
            let e = self.expr(t, 2);
            body.push_str(&format!("    let {v}: {} = {e};\n", type_name(t)));
            self.locals.push((v, t));
        }
        let tail = self.expr(ret, 3);
        let sig: Vec<String> = names
            .iter()
            .zip(&params)
            .map(|(n, t)| format!("{n}: {}", type_name(*t)))
            .collect();
        let name = format!("g{index}");
        let text = format!(
            "fn {name}({}) -> {} {{\n{body}    {tail}\n}}\n",
            sig.join(", "),
            type_name(ret)
        );
        self.fns.push((name, params, ret));
        self.locals.clear();
        text
    }

    fn statement(&mut self, out: &mut String) {
        match self.rng.below(7) {
            0 | 1 => {
                let t = *self.rng.pick(&VALUE_TYPES);
                let v = self.fresh("v");
                let e = self.expr(t, 3);
                out.push_str(&format!("    let {v}: {} = {e};\n", type_name(t)));
                self.locals.push((v.clone(), t));
                let shown = self.show(t, &v);
                out.push_str(&format!("    stdout.println({shown});\n"));
            }
            2 => {
                let t = *self.rng.pick(&VALUE_TYPES);
                let e = self.expr(t, 3);
                let shown = self.show(t, &e);
                out.push_str(&format!("    stdout.println({shown});\n"));
            }
            3 => {
                let acc = self.fresh("acc");
                let i = self.fresh("i");
                let init = self.expr(T::Int, 2);
                let xs = self.expr(T::LInt, 2);
                out.push_str(&format!(
                    "    var {acc} = {init};\n    for {i} in {xs} {{\n"
                ));
                self.locals.push((acc.clone(), T::Int));
                self.locals.push((i.clone(), T::Int));
                let skip = self.expr(T::Bool, 2);
                let step = self.expr(T::Int, 2);
                let stop = self.expr(T::Bool, 2);
                out.push_str(&format!(
                    "        if {skip} {{\n            continue;\n        }}\n        {acc} = {step};\n        if {stop} {{\n            break;\n        }}\n    }}\n"
                ));
                self.locals.pop();
                out.push_str(&format!("    stdout.println(int.to_str({acc}));\n"));
            }
            4 => {
                let k = self.fresh("k");
                let s = self.fresh("s");
                let limit = self.rng.below(6);
                let init = self.expr(T::Str, 2);
                out.push_str(&format!(
                    "    var {k} = 0;\n    var {s} = {init};\n    while {k} < {limit} {{\n"
                ));
                self.locals.push((k.clone(), T::Int));
                let piece = self.expr(T::Str, 2);
                out.push_str(&format!(
                    "        {s} = {s} ++ {piece};\n        {k} = {k} + 1;\n    }}\n    stdout.println({s});\n"
                ));
                self.locals.push((s, T::Str));
            }
            5 => {
                let a = self.expr(T::Str, 2);
                let b = self.expr(T::Str, 2);
                out.push_str(&format!(
                    "    match parse_sum({a}, {b}) {{\n        Ok(n) => stdout.println(int.to_str(n)),\n        Err(BadInput(m)) => stdout.println(m),\n        Err(_) => stdout.println(\"other\"),\n    }}\n"
                ));
            }
            _ => {
                let f = self.fresh("f");
                let target = self.expr(T::IntFn, 1);
                out.push_str(&format!("    let {f}: IntFn = {target};\n"));
                self.locals.push((f, T::IntFn));
            }
        }
    }

    fn program(&mut self) -> String {
        let mut src = String::from(PRELUDE);
        for i in 0..self.rng.below(4) {
            src.push('\n');
            src.push_str(&self.function(i));
        }
        let result_main = self.rng.chance(25);
        let mut body = String::new();
        for _ in 0..(3 + self.rng.below(8)) {
            self.statement(&mut body);
        }
        if result_main {
            let a = self.expr(T::Str, 1);
            body.push_str(&format!("    let total = parse_sum({a}, \"1\")?;\n"));
            body.push_str("    stdout.println(int.to_str(total));\n    Ok(())\n");
            src.push_str(&format!(
                "\nfn main() -> Result<Unit, Error> needs stdout {{\n{body}}}\n"
            ));
        } else {
            src.push_str(&format!("\nfn main() -> Unit needs stdout {{\n{body}}}\n"));
        }
        self.locals.clear();
        src
    }
}

#[derive(Clone, Default)]
struct SharedBuf(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn compare(source: &str, stdin: &str) -> Result<(), String> {
    let manifest =
        Manifest::parse("[package]\nname = \"d\"\n[permissions]\nstdout = true\nstdin = true\n")
            .unwrap();
    let parsed = kavach_syntax::parse(source);
    if !parsed.diagnostics.is_empty() {
        return Err(format!(
            "generated program does not parse: {:?}",
            parsed.diagnostics[0]
        ));
    }
    let checked = kavach_check::check_program_with(&parsed.program, Some(&manifest));
    if let Some(d) = checked.diagnostics.first() {
        return Err(format!(
            "generated program does not check:\n{}",
            d.render("gen.kv", source)
        ));
    }
    let mut io = Io::new(stdin.as_bytes());
    let expected = kavach_interp::run(&parsed.program, &checked, &mut io);
    let wasm = kavach_codegen::compile(&parsed.program, &checked).map_err(|e| e.to_string())?;
    let out = SharedBuf::default();
    let mut opts = Options::new(".");
    opts.stdout = Box::new(out.clone());
    opts.stdin = Box::new(std::io::Cursor::new(stdin.as_bytes().to_vec()));
    opts.env = Vec::new();
    let got = kavach_run::run(&wasm, &manifest, opts);
    let got_out = String::from_utf8_lossy(&out.0.lock().unwrap()).into_owned();
    let want_out = String::from_utf8_lossy(&io.stdout).into_owned();
    let same = match (&expected, &got) {
        (IOutcome::Ok, ROutcome::Ok) => true,
        (IOutcome::Failed(a), ROutcome::Failed(b)) => a == b,
        (IOutcome::Trapped(a), ROutcome::Trapped(b)) => a == b,
        _ => false,
    };
    if !same || got_out != want_out {
        return Err(format!(
            "interpreter: {expected:?}\n{want_out}\ncompiled: {got:?}\n{got_out}"
        ));
    }
    Ok(())
}

fn cases() -> u64 {
    std::env::var("KAVACH_DIFF_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300)
}

#[test]
fn generated_programs_agree() {
    let mut outcomes = std::collections::BTreeMap::new();
    for seed in 0..cases() {
        let mut g = Gen {
            rng: Rng(seed),
            locals: Vec::new(),
            counter: 0,
            fns: Vec::new(),
        };
        let src = g.program();
        if let Err(e) = compare(&src, "") {
            panic!("seed {seed}:\n{e}\n--- program ---\n{src}");
        }
        let parsed = kavach_syntax::parse(&src);
        let checked = kavach_check::check_program(&parsed.program);
        let mut io = Io::new(b"");
        let kind = match kavach_interp::run(&parsed.program, &checked, &mut io) {
            IOutcome::Ok => "ok".to_string(),
            IOutcome::Failed(_) => "failed".to_string(),
            IOutcome::Trapped(m) => format!("trap: {m}"),
        };
        *outcomes.entry(kind).or_insert(0usize) += 1;
    }
    eprintln!("outcomes: {outcomes:?}");
}

#[test]
fn pure_examples_agree() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/accept");
    for (name, stdin) in [
        ("01-hello", ""),
        ("02-pure-math", ""),
        ("12-result-propagation", ""),
        ("13-higher-order", ""),
        ("14-stdin-filter", "ok start\nerror: disk\nok\nerror: net\n"),
    ] {
        let src = std::fs::read_to_string(root.join(name).join("main.kv")).unwrap();
        if let Err(e) = compare(&src, stdin) {
            panic!("{name}: {e}");
        }
    }
}
