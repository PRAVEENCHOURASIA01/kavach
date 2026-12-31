//! The parsed program, and the one canonical way to print it.
//!
//! Printing matters: a contract is locked by its canonical text, so two
//! contracts are the same exactly when they print the same.

use num_bigint::BigInt;
use num_traits::Signed;
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Type {
    #[default]
    Int,
    Bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
    /// Filled in by the type checker.
    pub ty: Type,
}

impl Expr {
    pub fn new(kind: ExprKind, pos: Pos) -> Expr {
        Expr { kind, pos, ty: Type::default() }
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(BigInt),
    Bool(bool),
    Name(String),
    /// `result` inside an `ensures`.
    Result,
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Arith(Arith, Box<Expr>, Box<Expr>),
    /// `a < b <= c` is one comparison with two links.
    Compare(Box<Expr>, Vec<(Cmp, Expr)>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Implies(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Declare { name: String, mutable: bool, ty: Option<Type>, value: Expr, pos: Pos },
    Assign { name: String, value: Expr, pos: Pos },
    If { cond: Expr, then: Vec<Stmt>, otherwise: Option<Vec<Stmt>>, pos: Pos },
    Return { value: Expr, pos: Pos },
}

impl Stmt {
    pub fn pos(&self) -> Pos {
        match self {
            Stmt::Declare { pos, .. } | Stmt::Assign { pos, .. } | Stmt::If { pos, .. } | Stmt::Return { pos, .. } => *pos,
        }
    }
}

/// One `requires` or `ensures` line.
#[derive(Clone, Debug)]
pub struct Rule {
    pub label: Option<String>,
    pub expr: Expr,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub returns: Type,
    pub requires: Vec<Rule>,
    pub ensures: Vec<Rule>,
    /// `None` when only the contract has been written so far.
    pub body: Option<Vec<Stmt>>,
    pub file: String,
    pub pos: Pos,
    /// The whole function without layout or comments, to tell if it changed.
    pub source: String,
    /// The functions it calls directly. Filled in by the type checker.
    pub calls: Vec<String>,
    /// The function without code that keeps this one from running, if any.
    /// That can be this one, or one it needs. Filled in by the type checker.
    pub missing_code: Option<String>,
}

/// Everything in a folder.
#[derive(Clone, Debug, Default)]
pub struct Project {
    /// After type checking, every function comes after the ones it calls.
    pub functions: Vec<Function>,
    /// Where each function is in the list. Filled in by the type checker.
    pub index: HashMap<String, usize>,
}

impl Project {
    pub fn get(&self, name: &str) -> &Function {
        &self.functions[self.index[name]]
    }
}

impl Function {
    /// The locked part: everything a person approves, and nothing else.
    pub fn contract(&self) -> String {
        let params: Vec<String> =
            self.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
        let mut text = format!("fn {}({}) -> {}", self.name, params.join(", "), self.returns);
        for (word, rules) in [("requires", &self.requires), ("ensures", &self.ensures)] {
            for rule in rules {
                text.push_str(&format!("\n  {word} {rule}"));
            }
        }
        text
    }
}

impl Rule {
    /// What to call this rule in a report.
    pub fn name(&self) -> String {
        self.label.clone().unwrap_or_else(|| self.expr.to_string())
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(label) = &self.label {
            write!(f, "\"{label}\": ")?;
        }
        write!(f, "{}", self.expr)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Type::Int => "Int",
            Type::Bool => "Bool",
        })
    }
}

impl fmt::Display for Arith {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Arith::Add => "+",
            Arith::Sub => "-",
            Arith::Mul => "*",
            Arith::Div => "/",
            Arith::Rem => "%",
        })
    }
}

impl fmt::Display for Cmp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Cmp::Eq => "==",
            Cmp::Ne => "!=",
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
        })
    }
}

impl Expr {
    /// How tightly this expression holds together. Higher binds tighter.
    fn strength(&self) -> u8 {
        match &self.kind {
            ExprKind::Implies(..) => 1,
            ExprKind::Or(..) => 2,
            ExprKind::And(..) => 3,
            ExprKind::Not(_) => 4,
            ExprKind::Compare(..) => 5,
            ExprKind::Arith(Arith::Add | Arith::Sub, ..) => 6,
            ExprKind::Arith(..) => 7,
            ExprKind::Neg(_) => 8,
            ExprKind::Int(n) if n.is_negative() => 8,
            _ => 9,
        }
    }

    /// Print, adding brackets if this is weaker than its surroundings need.
    fn print(&self, f: &mut fmt::Formatter<'_>, needed: u8) -> fmt::Result {
        if self.strength() < needed {
            f.write_str("(")?;
            self.print(f, 0)?;
            return f.write_str(")");
        }
        let infix = |f: &mut fmt::Formatter<'_>, a: &Expr, op: &str, b: &Expr, l: u8, r: u8| {
            a.print(f, l)?;
            write!(f, " {op} ")?;
            b.print(f, r)
        };
        match &self.kind {
            ExprKind::Int(n) => write!(f, "{n}"),
            ExprKind::Bool(b) => write!(f, "{b}"),
            ExprKind::Name(name) => f.write_str(name),
            ExprKind::Result => f.write_str("result"),
            ExprKind::Neg(a) => {
                f.write_str("-")?;
                a.print(f, 8)
            }
            ExprKind::Not(a) => {
                f.write_str("not ")?;
                a.print(f, 4)
            }
            ExprKind::Arith(op, a, b) => {
                let s = self.strength();
                infix(f, a, &op.to_string(), b, s, s + 1)
            }
            ExprKind::Compare(first, rest) => {
                first.print(f, 6)?;
                for (op, e) in rest {
                    write!(f, " {op} ")?;
                    e.print(f, 6)?;
                }
                Ok(())
            }
            ExprKind::And(a, b) => infix(f, a, "and", b, 3, 4),
            ExprKind::Or(a, b) => infix(f, a, "or", b, 2, 3),
            ExprKind::Implies(a, b) => infix(f, a, "implies", b, 2, 1),
            ExprKind::Call(name, args) => {
                write!(f, "{name}(")?;
                for (i, arg) in args.iter().enumerate() {
                    f.write_str(if i > 0 { ", " } else { "" })?;
                    arg.print(f, 0)?;
                }
                f.write_str(")")
            }
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.print(f, 0)
    }
}

/// A mistake in the source, in plain words, with a way to fix it.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Problem {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub message: String,
    pub fix: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}\n  fix: {}",
            self.file, self.line, self.column, self.message, self.fix
        )
    }
}
