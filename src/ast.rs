//! The parsed program, and the one canonical way to print it.
//!
//! Printing matters: a contract is locked by its canonical text, so two
//! contracts are the same exactly when they print the same.

use num_bigint::BigInt;
use num_traits::Signed;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Type {
    #[default]
    Int,
    Bool,
    Text,
    /// An exact number with this many digits after the point. Never 0, because
    /// a decimal without places is an `Int`.
    Decimal(u32),
    List(Box<Type>),
    Named(String),
    Data(Arc<DataType>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataType {
    pub name: String,
    pub file: String,
    pub pos: Pos,
    pub kind: DataKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataKind {
    Struct(Vec<Param>),
    Enum(Vec<Variant>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Param>,
}

impl DataType {
    pub fn dependencies(&self) -> impl Iterator<Item = &Type> {
        let fields: Vec<_> = match &self.kind {
            DataKind::Struct(fields) => fields.iter().collect(),
            DataKind::Enum(variants) => variants.iter().flat_map(|v| &v.fields).collect(),
        };
        fields.into_iter().map(|field| &field.ty)
    }

    pub fn declaration(&self) -> String {
        let fields = |fields: &[Param]| fields.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect::<Vec<_>>().join(", ");
        match &self.kind {
            DataKind::Struct(members) => format!("struct {} {{ {} }}", self.name, fields(members)),
            DataKind::Enum(variants) => {
                let variants = variants.iter().map(|v| if v.fields.is_empty() { v.name.clone() } else { format!("{}({})", v.name, fields(&v.fields)) }).collect::<Vec<_>>().join(", ");
                format!("enum {} {{ {variants} }}", self.name)
            }
        }
    }
}

/// The most places a stored decimal can have.
pub const MAX_PLACES: u32 = 9;

impl Type {
    /// The number type with this many places.
    pub fn number(places: u32) -> Type {
        if places == 0 { Type::Int } else { Type::Decimal(places) }
    }

    /// How many places a number has. `None` if this is not a number.
    pub fn places(&self) -> Option<u32> {
        match self {
            Type::Int => Some(0),
            Type::Decimal(places) => Some(*places),
            _ => None,
        }
    }

    pub fn contains_text(&self) -> bool {
        match self {
            Type::Text => true,
            Type::List(element) => element.contains_text(),
            Type::Data(data) => data.dependencies().any(Type::contains_text),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    /// Drop the extra digits, which moves toward zero.
    Down,
    /// To the nearest, and halves away from zero.
    HalfUp,
    /// To the nearest, and halves to the even digit.
    HalfEven,
}

pub fn power_of_ten(places: u32) -> BigInt {
    BigInt::from(10).pow(places)
}

/// Write `units` with a point before the last `places` digits.
pub fn show_decimal(units: &BigInt, places: u32) -> String {
    let digits = format!("{:0>width$}", units.magnitude().to_string(), width = places as usize + 1);
    let (whole, part) = digits.split_at(digits.len() - places as usize);
    let sign = if units.is_negative() { "-" } else { "" };
    if places == 0 { format!("{sign}{whole}") } else { format!("{sign}{whole}.{part}") }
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
    /// `1.50` is 150 units with 2 places.
    Decimal(BigInt, u32),
    Bool(bool),
    Text(String),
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
    /// `round(x, places, mode)`. If `x` is a division, it is exact inside here.
    Round(Box<Expr>, u32, Rounding),
    /// The same number with more places. The type checker adds these, and they
    /// are never shown.
    Widen(Box<Expr>),
    List(Vec<Expr>),
    Len(Box<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Append(Box<Expr>, Box<Expr>),
    Across { kind: Across, name: String, list: Box<Expr>, body: Box<Expr> },
    MakeRecord(String, Vec<(String, Expr)>),
    MakeVariant(String, String, Vec<Expr>, usize),
    Field(Box<Expr>, String, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Across { All, Any, Sum }

impl Across {
    pub fn word(self) -> &'static str {
        match self { Self::All => "all", Self::Any => "any", Self::Sum => "sum" }
    }
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Declare { name: String, mutable: bool, ty: Option<Type>, value: Expr, pos: Pos },
    Assign { name: String, value: Expr, pos: Pos },
    If { cond: Expr, then: Vec<Stmt>, otherwise: Option<Vec<Stmt>>, pos: Pos },
    Loop { range: LoopRange, invariants: Vec<Rule>, body: Vec<Stmt>, pos: Pos },
    Match { value: Expr, arms: Vec<Arm>, pos: Pos },
    Return { value: Expr, pos: Pos },
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub enum_name: String,
    pub variant: String,
    pub bindings: Vec<String>,
    pub types: Vec<Type>,
    pub tag: usize,
    pub body: Vec<Stmt>,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub enum LoopRange {
    While(Expr),
    For { name: String, start: Expr, end: Expr },
}

/// Iterations shared by all loops and calls in one execution.
pub const LOOP_LIMIT: i32 = 10_000;

impl Stmt {
    pub fn pos(&self) -> Pos {
        match self {
            Stmt::Declare { pos, .. } | Stmt::Assign { pos, .. } | Stmt::If { pos, .. }
            | Stmt::Loop { pos, .. } | Stmt::Match { pos, .. } | Stmt::Return { pos, .. } => *pos,
        }
    }

    fn visit_loops<'a>(stmts: &'a [Stmt], visit: &mut impl FnMut(&'a [Rule])) {
        for stmt in stmts {
            match stmt {
                Stmt::If { then, otherwise, .. } => {
                    Self::visit_loops(then, visit);
                    if let Some(otherwise) = otherwise {
                        Self::visit_loops(otherwise, visit);
                    }
                }
                Stmt::Loop { invariants, body, .. } => {
                    visit(invariants);
                    Self::visit_loops(body, visit);
                }
                Stmt::Match { arms, .. } => {
                    for arm in arms { Self::visit_loops(&arm.body, visit); }
                }
                _ => {}
            }
        }
    }
}

/// One `requires` or `ensures` line.
#[derive(Clone, Debug)]
pub struct Rule {
    pub label: Option<String>,
    pub expr: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub pos: Pos,
}

#[derive(Clone, Debug, Default)]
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
    /// Whether the contract uses a collection rule without an SMT translation.
    pub collection_rules: bool,
    pub uses_text: bool,
    /// User-defined types included in the signed contract and in code.
    pub contract_types: Vec<Arc<DataType>>,
    pub used_types: Vec<Arc<DataType>>,
}

/// Everything in a folder.
#[derive(Clone, Debug, Default)]
pub struct Project {
    /// After type checking, every function comes after the ones it calls.
    pub functions: Vec<Function>,
    /// Where each function is in the list. Filled in by the type checker.
    pub index: HashMap<String, usize>,
    pub data_types: Vec<DataType>,
}

impl Project {
    pub fn get(&self, name: &str) -> &Function {
        &self.functions[self.index[name]]
    }
}

impl Function {
    pub fn invariants(&self) -> Vec<&Rule> {
        let mut rules = Vec::new();
        if let Some(body) = &self.body {
            Stmt::visit_loops(body, &mut |invariants| rules.extend(invariants));
        }
        rules
    }

    pub fn has_loops(&self) -> bool {
        let mut found = false;
        if let Some(body) = &self.body {
            Stmt::visit_loops(body, &mut |_| found = true);
        }
        found
    }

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
        for data in &self.contract_types {
            text.push_str(&format!("\n  uses {}", data.declaration()));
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
            write!(f, "{}: ", quoted(label))?;
        }
        write!(f, "{}", self.expr)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Type::Int => "Int",
            Type::Bool => "Bool",
            Type::Text => "Text",
            Type::Decimal(places) => return write!(f, "Decimal({places})"),
            Type::List(element) => return write!(f, "List({element})"),
            Type::Named(name) => name,
            Type::Data(data) => &data.name,
        })
    }
}

impl fmt::Display for Rounding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Rounding::Down => "down",
            Rounding::HalfUp => "half_up",
            Rounding::HalfEven => "half_even",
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
            ExprKind::Int(n) | ExprKind::Decimal(n, _) if n.is_negative() => 8,
            ExprKind::Widen(a) => a.strength(),
            ExprKind::Index(..) | ExprKind::Field(..) => 9,
            _ => 10,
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
            ExprKind::Decimal(units, places) => f.write_str(&show_decimal(units, *places)),
            ExprKind::Widen(a) => a.print(f, needed),
            ExprKind::Round(a, places, mode) => {
                f.write_str("round(")?;
                a.print(f, 0)?;
                write!(f, ", {places}, {mode})")
            }
            ExprKind::Bool(b) => write!(f, "{b}"),
            ExprKind::Text(text) => f.write_str(&quoted(text)),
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
            ExprKind::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 { f.write_str(", ")?; }
                    item.print(f, 0)?;
                }
                f.write_str("]")
            }
            ExprKind::Len(list) => write!(f, "len({list})"),
            ExprKind::Index(list, index) => {
                list.print(f, 9)?;
                write!(f, "[{index}]")
            }
            ExprKind::Append(list, value) => write!(f, "push({list}, {value})"),
            ExprKind::Across { kind, name, list, body } => write!(f, "{}({name} in {list}: {body})", kind.word()),
            ExprKind::MakeRecord(name, fields) => {
                write!(f, "{name} {{ ")?;
                for (i, (name, value)) in fields.iter().enumerate() {
                    if i > 0 { f.write_str(", ")?; }
                    write!(f, "{name}: {value}")?;
                }
                f.write_str(" }")
            }
            ExprKind::MakeVariant(name, variant, args, _) => {
                write!(f, "{name}.{variant}")?;
                if !args.is_empty() {
                    f.write_str("(")?;
                    for (i, value) in args.iter().enumerate() {
                        if i > 0 { f.write_str(", ")?; }
                        value.print(f, 0)?;
                    }
                    f.write_str(")")?;
                }
                Ok(())
            }
            ExprKind::Field(record, name, _) => {
                record.print(f, 9)?;
                write!(f, ".{name}")
            }
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.print(f, 0)
    }
}

pub fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("text has a JSON string representation")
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
