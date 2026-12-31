//! Writes random programs that are valid Kavach. Many use numbers near the
//! limits of what can be stored, so that many of them stop with an error.

use kavach::ast::Type;

pub struct Writer {
    random: u64,
    names: usize,
}

#[derive(Clone)]
struct Var {
    name: String,
    ty: Type,
    mutable: bool,
}

impl Writer {
    pub fn new(seed: u64) -> Writer {
        Writer { random: seed, names: 0 }
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn name(&mut self) -> String {
        self.names += 1;
        format!("v{}", self.names)
    }

    fn ty(&mut self) -> Type {
        self.pick(&[Type::Int, Type::Int, Type::Decimal(2), Type::Decimal(2), Type::Decimal(4), Type::Bool]).clone()
    }

    fn number_type(&mut self) -> Type {
        self.pick(&[Type::Int, Type::Decimal(1), Type::Decimal(2), Type::Decimal(4)]).clone()
    }

    /// A whole function named `f`. `rules` goes between its inputs and its code.
    pub fn function(&mut self) -> (String, String) {
        let vars: Vec<Var> = (0..1 + self.below(3)).map(|_| Var { name: self.name(), ty: self.ty(), mutable: false }).collect();
        let returns = self.ty();
        let params: Vec<String> = vars.iter().map(|v| format!("{}: {}", v.name, v.ty)).collect();
        let mut scope = vars;
        let code = self.block(2, &mut scope, &returns, true);
        (format!("fn f({}) -> {returns}\n", params.join(", ")), format!("{{\n{code}}}\n"))
    }

    fn block(&mut self, depth: usize, vars: &mut Vec<Var>, returns: &Type, must_return: bool) -> String {
        let outer = vars.len();
        let mut code = String::new();
        for _ in 0..1 + self.below(3) {
            let changeable: Vec<Var> = vars.iter().filter(|v| v.mutable).cloned().collect();
            match self.below(4) {
                0 | 1 => {
                    let var = Var { name: self.name(), ty: self.ty(), mutable: self.below(3) > 0 };
                    code += &format!("{} {}: {} = {}\n", if var.mutable { "var" } else { "let" }, var.name, var.ty, self.expr(&var.ty, 2, vars));
                    vars.push(var);
                }
                2 if !changeable.is_empty() => {
                    let var = self.pick(&changeable).clone();
                    code += &format!("{} = {}\n", var.name, self.expr(&var.ty, 2, vars));
                }
                _ if depth > 0 => {
                    code += &format!("if {} {{\n", self.expr(&Type::Bool, 2, vars));
                    let returns_here = self.below(3) == 0;
                    code += &self.block(depth - 1, vars, returns, returns_here);
                    code += "}";
                    if self.below(2) == 0 {
                        code += &format!(" else {{\n{}}}", self.block(depth - 1, vars, returns, false));
                    }
                    code += "\n";
                }
                _ => {}
            }
        }
        if must_return {
            code += &format!("return {}\n", self.expr(returns, 2, vars));
        }
        vars.truncate(outer);
        code
    }

    fn literal(&mut self, ty: &Type) -> String {
        match ty {
            Type::Bool => self.pick(&["true", "false"]).to_string(),
            _ => {
                let units = match self.below(5) {
                    0 => *self.pick(&[i64::MAX, i64::MIN, 4611686018427387904, 3037000500]),
                    1 => self.below(2000) as i64 - 1000,
                    _ => self.below(9) as i64 - 4,
                };
                kavach::ast::show_decimal(&units.into(), ty.places().unwrap())
            }
        }
    }

    /// Something that can be used where `ty` is needed. A number may have fewer
    /// places than asked for, because Kavach then adds them.
    fn expr(&mut self, ty: &Type, depth: usize, vars: &[Var]) -> String {
        let usable: Vec<&Var> = vars.iter().filter(|v| v.ty == *ty || matches!((v.ty.places(), ty.places()), (Some(a), Some(b)) if a < b)).collect();
        if depth == 0 || self.below(5) == 0 {
            return if usable.is_empty() || self.below(4) == 0 { self.literal(ty) } else { self.pick(&usable).name.clone() };
        }
        let d = depth - 1;
        let Some(places) = ty.places() else {
            return match self.below(6) {
                0 => format!("({} and {})", self.expr(ty, d, vars), self.expr(ty, d, vars)),
                1 => format!("({} or {})", self.expr(ty, d, vars), self.expr(ty, d, vars)),
                2 => format!("(not {})", self.expr(ty, d, vars)),
                3 => format!("({} {} {})", self.expr(ty, d, vars), self.pick(&["==", "!="]), self.expr(ty, d, vars)),
                4 => {
                    let (a, b, c) = (self.number_type(), self.number_type(), self.number_type());
                    format!("({} <= {} < {})", self.expr(&a, d, vars), self.expr(&b, d, vars), self.expr(&c, d, vars))
                }
                _ => {
                    let (a, b) = (self.number_type(), self.number_type());
                    format!("({} {} {})", self.expr(&a, d, vars), self.pick(&["==", "!=", "<", "<=", ">", ">="]), self.expr(&b, d, vars))
                }
            };
        };
        match self.below(8) {
            0 => format!("-({})", self.expr(ty, d, vars)),
            1 | 2 => format!("({} {} {})", self.expr(ty, d, vars), self.pick(&["+", "-"]), self.expr(ty, d, vars)),
            3 => {
                let left = self.below(places as usize + 1) as u32;
                format!("({} * {})", self.expr(&Type::number(left), d, vars), self.expr(&Type::number(places - left), d, vars))
            }
            4 if places == 0 => format!("({} {} {})", self.expr(ty, d, vars), self.pick(&["/", "%"]), self.expr(ty, d, vars)),
            4 | 5 => {
                let from = self.number_type();
                format!("round({}, {places}, {})", self.expr(&from, d, vars), self.pick(&["down", "half_up", "half_even"]))
            }
            _ => {
                let (a, b) = (self.number_type(), self.number_type());
                format!("round({} / {}, {places}, {})", self.expr(&a, d, vars), self.expr(&b, d, vars), self.pick(&["down", "half_up", "half_even"]))
            }
        }
    }
}
