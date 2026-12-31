/// Writes random programs that are valid Kavach. Most use numbers near the
/// limits of Int, so that many of them stop with an error.
pub struct Writer {
    random: u64,
    names: usize,
}

impl Writer {
    pub fn new(seed: u64) -> Writer {
        Writer { random: seed, names: 0 }
    }

    pub fn below(&mut self, n: u64) -> u64 {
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

    /// The code of `fn f(a: Int, b: Int, flag: Bool) -> Int`.
    pub fn body(&mut self) -> String {
        let mut vars = vec!["a".to_string(), "b".to_string()];
        self.names += 1;
        let first = format!("v{}", self.names);
        vars.push(first.clone());
        let start = self.number(1, &vars[..2]);
        let code = self.block(2, &mut vars);
        format!("{{\nvar {first} = {start}\n{code}return {}\n}}", self.number(2, &vars))
    }
}
