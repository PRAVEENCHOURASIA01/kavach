//! The proof is about Kavach's translation of the code, so the translation must
//! mean the same as the code. This writes random programs, runs each one, and
//! asks Z3 what the translated program does with the same input.

mod common;
use common::*;
use kavach::interp::{Value, run};
use kavach::solver::{self, Answer};

struct Writer {
    random: u64,
    names: usize,
}

impl Writer {
    fn below(&mut self, n: u64) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % n
    }

    fn number(&mut self, depth: u32, vars: &[String]) -> String {
        if depth == 0 || self.below(4) == 0 {
            return match self.below(6) {
                0 => ["9223372036854775807", "-9223372036854775808", "4611686018427387904", "3037000500"][self.below(4) as usize].into(),
                1 => (self.below(9) as i64 - 4).to_string(),
                _ => vars[self.below(vars.len() as u64) as usize].clone(),
            };
        }
        if self.below(8) == 0 {
            return format!("-({})", self.number(depth - 1, vars));
        }
        let op = ["+", "-", "*", "/", "%"][self.below(5) as usize];
        format!("({} {op} {})", self.number(depth - 1, vars), self.number(depth - 1, vars))
    }

    fn truth(&mut self, depth: u32, vars: &[String]) -> String {
        match if depth == 0 { 0 } else { self.below(6) } {
            1 => format!("({} and {})", self.truth(depth - 1, vars), self.truth(depth - 1, vars)),
            2 => format!("({} or {})", self.truth(depth - 1, vars), self.truth(depth - 1, vars)),
            3 => format!("not {}", self.truth(depth - 1, vars)),
            4 => "flag".into(),
            5 => format!("({} <= {} < {})", self.number(1, vars), self.number(1, vars), self.number(1, vars)),
            _ => {
                let op = ["==", "!=", "<", "<=", ">", ">="][self.below(6) as usize];
                format!("({} {op} {})", self.number(1, vars), self.number(1, vars))
            }
        }
    }

    /// `vars` starts with the inputs `a` and `b`, which cannot be assigned.
    fn block(&mut self, depth: u32, vars: &mut Vec<String>) -> String {
        let outer = vars.len();
        let mut code = String::new();
        for _ in 0..1 + self.below(3) {
            match self.below(4) {
                0 | 1 => {
                    self.names += 1;
                    let name = format!("v{}", self.names);
                    code += &format!("var {name} = {}\n", self.number(2, vars));
                    vars.push(name);
                }
                2 if vars.len() > 2 => {
                    let name = vars[2 + self.below(vars.len() as u64 - 2) as usize].clone();
                    code += &format!("{name} = {}\n", self.number(2, vars));
                }
                _ if depth > 0 => {
                    code += &format!("if {} {{\n{}", self.truth(2, vars), self.block(depth - 1, vars));
                    if self.below(3) == 0 {
                        code += &format!("return {}\n", self.number(1, vars));
                    }
                    code += "}";
                    if self.below(2) == 0 {
                        code += &format!(" else {{\n{}}}", self.block(depth - 1, vars));
                    }
                    code += "\n";
                }
                _ => {}
            }
        }
        vars.truncate(outer);
        code
    }

    fn body(&mut self) -> String {
        let mut vars = vec!["a".to_string(), "b".to_string()];
        self.names += 1;
        let first = format!("v{}", self.names);
        vars.push(first.clone());
        let start = self.number(1, &vars[..2]);
        let code = self.block(2, &mut vars);
        format!("{{\nvar {first} = {start}\n{code}return {}\n}}", self.number(2, &vars))
    }
}

#[test]
fn translated_programs_do_the_same_as_the_real_ones() {
    let mut w = Writer { random: 0x5eed_1234_5678, names: 0 };
    let (mut returned, mut stopped) = (0, 0);
    for _ in 0..400 {
        let body = w.body();
        let (a, b, flag) = (w.below(13) as i64 - 6, [0, 1, -1, 7, i64::MAX, i64::MIN][w.below(6) as usize], w.below(2) == 0);
        let with = |rules: &str| {
            format!("fn f(a: Int, b: Int, flag: Bool) -> Int\n  requires a == {a} and b == {b} and flag == {flag}\n{rules}{body}")
        };
        match run(&function(&with("")), &[int(a), int(b), Value::Bool(flag)]) {
            Ok(r) => {
                returned += 1;
                let Value::Int(n) = r.value else { unreachable!() };
                let source = with(&format!("  ensures result == {n}\n  ensures result != {n}\n"));
                let answers = solver::ask(&function(&source));
                assert_eq!(answers.safe, Answer::Holds, "{source}");
                assert_eq!(answers.ensures[0], Answer::Holds, "{source}");
                assert!(matches!(answers.ensures[1], Answer::Suspect(_)), "{:?}\n{source}", answers.ensures[1]);
            }
            Err(stop) => {
                stopped += 1;
                let source = with("");
                assert!(matches!(solver::ask(&function(&source)).safe, Answer::Suspect(_)), "{stop:?}\n{source}");
            }
        }
    }
    println!("{returned} programs returned and {stopped} stopped with an error");
    assert!(returned > 50 && stopped > 50, "both kinds must be covered: {returned}, {stopped}");
}
