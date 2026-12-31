//! Turns tokens into a program.

use crate::ast::*;
use crate::lexer::{Tok, lex};

/// Deeper nesting than any readable program needs. The limit means hostile
/// input gets an error message instead of crashing Kavach.
const MAX_DEPTH: u32 = 48;

/// Read one file and add what it defines to the project.
pub fn parse(file: &str, source: &str, project: &mut Project) -> Result<(), Problem> {
    let mut p = Parser { file, tokens: lex(file, source)?, at: 0, depth: 0 };
    p.skip_newlines();
    while *p.peek() != Tok::End {
        if matches!(p.peek(), Tok::Word("struct" | "enum")) {
            project.data_types.push(p.data_type()?);
        } else {
            project.functions.push(p.function()?);
        }
        p.skip_newlines();
    }
    Ok(())
}

/// Read one value on its own, such as an input on the command line.
pub fn parse_value(text: &str) -> Result<Expr, Problem> {
    let mut p = Parser { file: "input", tokens: lex("input", text)?, at: 0, depth: 0 };
    let value = p.expr()?;
    p.skip_newlines();
    p.expect(Tok::End, "give one value")?;
    Ok(value)
}

struct Parser<'a> {
    file: &'a str,
    tokens: Vec<(Tok, Pos)>,
    at: usize,
    depth: u32,
}

type Parsed<T> = Result<T, Problem>;

fn describe(tok: &Tok) -> String {
    match tok {
        Tok::Int(n) => format!("`{n}`"),
        Tok::Decimal(units, places) => format!("`{}`", show_decimal(units, *places)),
        Tok::Text(t) => format!("the text {}", quoted(t)),
        Tok::Name(n) => format!("`{n}`"),
        Tok::Word(w) | Tok::Sym(w) => format!("`{w}`"),
        Tok::Newline => "the end of the line".into(),
        Tok::End => "the end of the file".into(),
    }
}

impl Parser<'_> {
    fn peek(&self) -> &Tok {
        &self.tokens[self.at].0
    }

    fn pos(&self) -> Pos {
        self.tokens[self.at].1
    }

    fn next(&mut self) -> Tok {
        let tok = self.tokens[self.at].0.clone();
        if self.at + 1 < self.tokens.len() {
            self.at += 1;
        }
        tok
    }

    fn accept(&mut self, tok: Tok) -> bool {
        let found = *self.peek() == tok;
        if found {
            self.next();
        }
        found
    }

    fn skip_newlines(&mut self) {
        while self.accept(Tok::Newline) {}
    }

    fn problem<T>(&self, pos: Pos, message: impl Into<String>, fix: impl Into<String>) -> Parsed<T> {
        Err(Problem {
            file: self.file.to_string(),
            line: pos.line,
            column: pos.col,
            message: message.into(),
            fix: fix.into(),
        })
    }

    fn expect(&mut self, tok: Tok, fix: &str) -> Parsed<()> {
        if self.accept(tok.clone()) {
            return Ok(());
        }
        let message = format!("Expected {} but found {}", describe(&tok), describe(self.peek()));
        self.problem(self.pos(), message, fix)
    }

    fn name(&mut self, what: &str) -> Parsed<String> {
        match self.peek().clone() {
            Tok::Name(name) => {
                self.next();
                Ok(name)
            }
            Tok::Word(w) => self.problem(
                self.pos(),
                format!("`{w}` is a Kavach word, so it cannot be the name of {what}"),
                "choose another name",
            ),
            other => self.problem(
                self.pos(),
                format!("Expected the name of {what} but found {}", describe(&other)),
                "names use letters, digits and `_`, and start with a letter",
            ),
        }
    }

    fn ty(&mut self) -> Parsed<Type> {
        let pos = self.pos();
        match self.next() {
            Tok::Name(n) if n == "Int" => Ok(Type::Int),
            Tok::Name(n) if n == "Bool" => Ok(Type::Bool),
            Tok::Name(n) if n == "Text" => Ok(Type::Text),
            Tok::Name(n) if n == "Decimal" => {
                self.expect(Tok::Sym("("), "say how many digits follow the point, like `Decimal(2)`")?;
                let places = self.places()?;
                self.expect(Tok::Sym(")"), "write it like `Decimal(2)`")?;
                Ok(Type::number(places))
            }
            Tok::Name(n) if n == "List" => {
                self.deeper()?;
                self.expect(Tok::Sym("("), "name the item type, like `List(Int)`")?;
                let element = self.ty()?;
                self.expect(Tok::Sym(")"), "close the list type with `)`")?;
                self.depth -= 1;
                Ok(Type::List(Box::new(element)))
            }
            Tok::Name(name) => Ok(Type::Named(name)),
            other => self.problem(pos, format!("{} is not a type", describe(&other)), "use `Int`, `Decimal(2)`, `Bool`, `List(Int)` or a type declared in the project"),
        }
    }

    fn data_type(&mut self) -> Parsed<DataType> {
        let pos = self.pos();
        let is_struct = self.next() == Tok::Word("struct");
        let name = self.name("a type")?;
        self.skip_newlines();
        self.expect(Tok::Sym("{"), "put the members between braces")?;
        self.skip_newlines();
        let kind = if is_struct {
            DataKind::Struct(self.fields("}")?)
        } else {
            let mut variants = Vec::new();
            while !self.accept(Tok::Sym("}")) {
                let name = self.name("an enum variant")?;
                let fields = if self.accept(Tok::Sym("(")) { self.fields(")")? } else { Vec::new() };
                variants.push(Variant { name, fields });
                if !self.accept(Tok::Sym(",")) && !matches!(self.peek(), Tok::Newline | Tok::Sym("}")) {
                    return self.problem(self.pos(), "Separate enum variants with a newline or comma", "start a new line before the next variant");
                }
                self.skip_newlines();
            }
            DataKind::Enum(variants)
        };
        Ok(DataType { name, kind, pos, file: self.file.to_string() })
    }

    fn fields(&mut self, close: &'static str) -> Parsed<Vec<Param>> {
        let mut fields = Vec::new();
        while !self.accept(Tok::Sym(close)) {
            let pos = self.pos();
            let name = self.name("a field")?;
            self.expect(Tok::Sym(":"), "give the field a type, like `amount: Int`")?;
            fields.push(Param { name, ty: self.ty()?, pos });
            if !self.accept(Tok::Sym(",")) && !matches!(self.peek(), Tok::Newline) {
                self.expect(Tok::Sym(close), "put a comma or newline between fields")?;
                break;
            }
            self.skip_newlines();
        }
        Ok(fields)
    }

    fn places(&mut self) -> Parsed<u32> {
        let pos = self.pos();
        match self.next() {
            Tok::Int(n) if n <= MAX_PLACES.into() => Ok(n.try_into().expect("small")),
            other => self.problem(pos, format!("Expected a number of places but found {}", describe(&other)), format!("use a number from 0 to {MAX_PLACES}")),
        }
    }

    /// `round(x, places, mode)`, after the word `round`.
    fn round(&mut self) -> Parsed<ExprKind> {
        const HOW: &str = "write it like `round(x, 2, half_up)`";
        self.expect(Tok::Sym("("), HOW)?;
        let value = self.expr()?;
        self.expect(Tok::Sym(","), HOW)?;
        let places = self.places()?;
        self.expect(Tok::Sym(","), "say how to round: `down`, `half_up` or `half_even`")?;
        let pos = self.pos();
        let mode = match self.next() {
            Tok::Name(n) if n == "down" => Rounding::Down,
            Tok::Name(n) if n == "half_up" => Rounding::HalfUp,
            Tok::Name(n) if n == "half_even" => Rounding::HalfEven,
            other => return self.problem(pos, format!("{} is not a way to round", describe(&other)), "use `down`, `half_up` or `half_even`"),
        };
        self.expect(Tok::Sym(")"), HOW)?;
        Ok(ExprKind::Round(Box::new(value), places, mode))
    }

    fn function(&mut self) -> Parsed<Function> {
        let (pos, start) = (self.pos(), self.at);
        if !self.accept(Tok::Word("fn")) {
            let found = describe(self.peek());
            return self.problem(pos, format!("Expected a function but found {found}"), "start a declaration with `fn`, `struct` or `enum`");
        }
        let name = self.name("a function")?;
        self.expect(Tok::Sym("("), "write the inputs in brackets, like `fn add(a: Int, b: Int) -> Int`")?;
        let mut params = Vec::new();
        while *self.peek() != Tok::Sym(")") {
            let pos = self.pos();
            let name = self.name("an input")?;
            self.expect(Tok::Sym(":"), "give every input a type, like `amount: Int`")?;
            params.push(Param { name, ty: self.ty()?, pos });
            if !self.accept(Tok::Sym(",")) {
                break;
            }
        }
        self.expect(Tok::Sym(")"), "separate inputs with `,` and close the list with `)`")?;
        self.expect(Tok::Sym("->"), "say what the function returns, like `-> Int`")?;
        let returns = self.ty()?;

        let (mut requires, mut ensures) = (Vec::new(), Vec::new());
        let body = loop {
            self.skip_newlines();
            match self.peek() {
                Tok::Word("requires") if !ensures.is_empty() => {
                    return self.problem(self.pos(), "`requires` comes after `ensures`", "put every `requires` before the first `ensures`");
                }
                Tok::Word("requires") => requires.push(self.rule()?),
                Tok::Word("ensures") => ensures.push(self.rule()?),
                Tok::Sym("{") => break Some(self.block()?),
                _ => break None,
            }
        };
        let source: Vec<String> = self.tokens[start..self.at].iter().map(|(t, _)| describe(t)).collect();
        Ok(Function { name, params, returns, requires, ensures, body, file: self.file.to_string(), pos, source: source.join(" "), ..Function::default() })
    }

    fn rule(&mut self) -> Parsed<Rule> {
        self.next();
        let mut label = None;
        if let Tok::Text(text) = self.peek().clone() {
            if text.trim().is_empty() {
                return self.problem(self.pos(), "This rule has an empty name", "describe the rule, or remove the quotes");
            }
            label = Some(text);
            self.next();
            self.expect(Tok::Sym(":"), "put `:` between the rule's name and its formula")?;
        }
        let expr = self.expr()?;
        if *self.peek() == Tok::Sym("=>") {
            return self.problem(self.pos(), "`=>` is not used in rules", "for \"greater or equal\" write `>=`; for \"whenever A, B\" write `A implies B`");
        }
        if !matches!(self.peek(), Tok::Newline | Tok::Sym("{")) {
            let found = describe(self.peek());
            return self.problem(self.pos(), format!("This rule should have ended, but {found} follows it"), "put each rule on its own line; join conditions with `and` or `or`");
        }
        Ok(Rule { label, expr })
    }

    fn deeper(&mut self) -> Parsed<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.problem(self.pos(), "This is nested too deeply", "split it into smaller steps with `let`");
        }
        Ok(())
    }

    fn block(&mut self) -> Parsed<Vec<Stmt>> {
        self.deeper()?;
        self.expect(Tok::Sym("{"), "put the code between `{` and `}`")?;
        let mut stmts = Vec::new();
        loop {
            self.skip_newlines();
            if self.accept(Tok::Sym("}")) {
                self.depth -= 1;
                return Ok(stmts);
            }
            stmts.push(self.stmt()?);
            if !matches!(self.peek(), Tok::Newline | Tok::Sym("}")) {
                let found = describe(self.peek());
                return self.problem(self.pos(), format!("This statement should have ended, but {found} follows it"), "put each statement on its own line");
            }
        }
    }

    fn stmt(&mut self) -> Parsed<Stmt> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Word(word @ ("let" | "var")) => {
                self.next();
                if *self.peek() == Tok::Name("mut".into()) {
                    return self.problem(pos, "`let mut` is not used in Kavach", "write `var` for a variable that changes");
                }
                let name = self.name("a variable")?;
                let ty = if self.accept(Tok::Sym(":")) { Some(self.ty()?) } else { None };
                self.expect(Tok::Sym("="), "give the variable a value, like `let x = 1`")?;
                Ok(Stmt::Declare { name, mutable: word == "var", ty, value: self.expr()?, pos })
            }
            Tok::Word("return") => {
                self.next();
                if matches!(self.peek(), Tok::Newline | Tok::Sym("}")) {
                    return self.problem(pos, "`return` needs a value", "write the value on the same line, like `return total`");
                }
                Ok(Stmt::Return { value: self.expr()?, pos })
            }
            Tok::Word("if") => self.if_stmt(),
            Tok::Word("for" | "while") => self.loop_stmt(),
            Tok::Word("match") => self.match_stmt(),
            Tok::Word("push") => {
                self.next();
                self.expect(Tok::Sym("("), "write `push(list, value)`")?;
                let name = self.name("a list variable")?;
                self.expect(Tok::Sym(","), "give the value to add after the comma")?;
                let value = self.expr()?;
                self.expect(Tok::Sym(")"), "close `push(list, value)` with `)`")?;
                let list = Expr::new(ExprKind::Name(name.clone()), pos);
                let value = Expr::new(ExprKind::Append(Box::new(list), Box::new(value)), pos);
                Ok(Stmt::Assign { name, value, pos })
            }
            Tok::Name(name) => {
                self.next();
                if *self.peek() == Tok::Sym("(") {
                    return self.problem(pos, format!("The result of `{name}(...)` is not used"), format!("give it a name, like `let x = {name}(...)`, or remove this line"));
                }
                self.expect(Tok::Sym("="), "a statement starts with `let`, `var`, `if`, `return` or `name = value`")?;
                Ok(Stmt::Assign { name, value: self.expr()?, pos })
            }
            Tok::Word("requires" | "ensures") => self.problem(pos, "Rules cannot go inside the code", "move this line above the opening `{`"),
            other => self.problem(pos, format!("A statement cannot start with {}", describe(&other)), "use `let`, `var`, `if`, `return` or `name = value`"),
        }
    }

    fn if_stmt(&mut self) -> Parsed<Stmt> {
        self.deeper()?;
        let pos = self.pos();
        self.next();
        let cond = self.expr()?;
        if *self.peek() == Tok::Sym("=") {
            return self.problem(self.pos(), "`=` gives a variable a value; it does not compare", "write `==` to compare");
        }
        let then = self.block()?;
        let otherwise = if self.accept(Tok::Word("else")) {
            if *self.peek() == Tok::Word("if") { Some(vec![self.if_stmt()?]) } else { Some(self.block()?) }
        } else {
            None
        };
        self.depth -= 1;
        Ok(Stmt::If { cond, then, otherwise, pos })
    }

    fn loop_stmt(&mut self) -> Parsed<Stmt> {
        let pos = self.pos();
        let range = if self.accept(Tok::Word("for")) {
            let name = self.name("a loop counter")?;
            self.expect(Tok::Word("in"), "write a range like `for i in 0..n`")?;
            let start = self.expr()?;
            self.expect(Tok::Sym(".."), "separate the bounds with `..`, like `0..n`")?;
            LoopRange::For { name, start, end: self.expr()? }
        } else {
            self.next();
            LoopRange::While(self.expr()?)
        };
        self.skip_newlines();
        let mut invariants = Vec::new();
        while *self.peek() == Tok::Word("invariant") {
            invariants.push(self.rule()?);
            self.skip_newlines();
        }
        Ok(Stmt::Loop { range, invariants, body: self.block()?, pos })
    }

    fn match_stmt(&mut self) -> Parsed<Stmt> {
        self.deeper()?;
        let pos = self.pos();
        self.next();
        let value = self.expr()?;
        self.skip_newlines();
        self.expect(Tok::Sym("{"), "put the match arms inside braces")?;
        let mut arms = Vec::new();
        loop {
            self.skip_newlines();
            if self.accept(Tok::Sym("}")) { break; }
            let pos = self.pos();
            let enum_name = self.name("an enum type")?;
            self.expect(Tok::Sym("."), "name the variant, like `Plan.Pro`")?;
            let variant = self.name("a variant")?;
            let mut bindings = Vec::new();
            if self.accept(Tok::Sym("(")) {
                while *self.peek() != Tok::Sym(")") {
                    bindings.push(self.name("a variant field binding")?);
                    if !self.accept(Tok::Sym(",")) { break; }
                }
                self.expect(Tok::Sym(")"), "close the variant with `)`")?;
            }
            self.expect(Tok::Sym("=>"), "put `=>` before the arm body")?;
            let body = self.block()?;
            arms.push(Arm { enum_name, variant, bindings, types: Vec::new(), tag: 0, body, pos });
        }
        self.depth -= 1;
        Ok(Stmt::Match { value, arms, pos })
    }

    // Expressions, weakest first: implies, or, and, not, comparison, + -, * / %, minus sign.

    fn expr(&mut self) -> Parsed<Expr> {
        self.deeper()?;
        let left = self.chain(Self::and_expr, |t| (*t == Tok::Word("or")).then_some(()), |_, a, b| ExprKind::Or(a, b))?;
        let result = if *self.peek() == Tok::Word("implies") {
            let pos = self.pos();
            self.next();
            let right = self.expr()?;
            Expr::new(ExprKind::Implies(Box::new(left), Box::new(right)), pos)
        } else {
            left
        };
        self.depth -= 1;
        Ok(result)
    }

    /// One level of operators that group to the left.
    fn chain<Op>(
        &mut self,
        operand: fn(&mut Self) -> Parsed<Expr>,
        operator: fn(&Tok) -> Option<Op>,
        build: fn(Op, Box<Expr>, Box<Expr>) -> ExprKind,
    ) -> Parsed<Expr> {
        let mut left = operand(self)?;
        let before = self.depth;
        while let Some(op) = operator(self.peek()) {
            self.deeper()?;
            let pos = self.pos();
            self.next();
            let right = operand(self)?;
            left = Expr::new(build(op, Box::new(left), Box::new(right)), pos);
        }
        self.depth = before;
        Ok(left)
    }

    fn and_expr(&mut self) -> Parsed<Expr> {
        self.chain(Self::not_expr, |t| (*t == Tok::Word("and")).then_some(()), |_, a, b| ExprKind::And(a, b))
    }

    fn not_expr(&mut self) -> Parsed<Expr> {
        let pos = self.pos();
        if self.accept(Tok::Word("not")) {
            self.deeper()?;
            let inner = self.not_expr()?;
            self.depth -= 1;
            return Ok(Expr::new(ExprKind::Not(Box::new(inner)), pos));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Parsed<Expr> {
        let first = self.sum()?;
        let pos = self.pos();
        let mut rest: Vec<(Cmp, Expr)> = Vec::new();
        loop {
            let op = match self.peek() {
                Tok::Sym("==") => Cmp::Eq,
                Tok::Sym("!=") => Cmp::Ne,
                Tok::Sym("<") => Cmp::Lt,
                Tok::Sym("<=") => Cmp::Le,
                Tok::Sym(">") => Cmp::Gt,
                Tok::Sym(">=") => Cmp::Ge,
                _ => break,
            };
            let rising = |c: &Cmp| matches!(c, Cmp::Lt | Cmp::Le);
            let falling = |c: &Cmp| matches!(c, Cmp::Gt | Cmp::Ge);
            if let Some((last, _)) = rest.last()
                && !(rising(last) && rising(&op) || falling(last) && falling(&op))
            {
                return self.problem(self.pos(), format!("`{last}` and `{op}` cannot be chained"), "only ranges like `0 <= x <= 10` can be chained; otherwise join two comparisons with `and`");
            }
            self.next();
            rest.push((op, self.sum()?));
        }
        if rest.is_empty() {
            return Ok(first);
        }
        Ok(Expr::new(ExprKind::Compare(Box::new(first), rest), pos))
    }

    fn sum(&mut self) -> Parsed<Expr> {
        let operator = |t: &Tok| match t {
            Tok::Sym("+") => Some(Arith::Add),
            Tok::Sym("-") => Some(Arith::Sub),
            _ => None,
        };
        self.chain(Self::product, operator, ExprKind::Arith)
    }

    fn product(&mut self) -> Parsed<Expr> {
        let operator = |t: &Tok| match t {
            Tok::Sym("*") => Some(Arith::Mul),
            Tok::Sym("/") => Some(Arith::Div),
            Tok::Sym("%") => Some(Arith::Rem),
            _ => None,
        };
        self.chain(Self::unary, operator, ExprKind::Arith)
    }

    fn unary(&mut self) -> Parsed<Expr> {
        let pos = self.pos();
        if !self.accept(Tok::Sym("-")) {
            let mut item = self.atom()?;
            let before = self.depth;
            while matches!(self.peek(), Tok::Sym("[" | ".")) {
                self.deeper()?;
                let pos = self.pos();
                let kind = if self.accept(Tok::Sym("[")) {
                    let index = self.expr()?;
                    self.expect(Tok::Sym("]"), "close the index with `]`")?;
                    ExprKind::Index(Box::new(item), Box::new(index))
                } else {
                    self.next();
                    let name = self.name("a struct field or enum variant")?;
                    match &item.kind {
                        ExprKind::Name(ty) if name.starts_with(|c: char| c.is_ascii_uppercase()) => {
                            let args = if self.accept(Tok::Sym("(")) { self.list(")")? } else { Vec::new() };
                            ExprKind::MakeVariant(ty.clone(), name, args, 0)
                        }
                        _ => ExprKind::Field(Box::new(item), name, 0),
                    }
                };
                item = Expr::new(kind, pos);
            }
            self.depth = before;
            return Ok(item);
        }
        // `-5` is one number, so the smallest Int can be written down.
        if let Tok::Int(n) = self.peek().clone() {
            self.next();
            return Ok(Expr::new(ExprKind::Int(-n), pos));
        }
        if let Tok::Decimal(units, places) = self.peek().clone() {
            self.next();
            return Ok(Expr::new(ExprKind::Decimal(-units, places), pos));
        }
        self.deeper()?;
        let inner = self.unary()?;
        self.depth -= 1;
        Ok(Expr::new(ExprKind::Neg(Box::new(inner)), pos))
    }

    fn atom(&mut self) -> Parsed<Expr> {
        let pos = self.pos();
        let kind = match self.next() {
            Tok::Int(n) => ExprKind::Int(n),
            Tok::Text(text) => ExprKind::Text(text),
            Tok::Decimal(units, places) => ExprKind::Decimal(units, places),
            Tok::Word("round") => self.round()?,
            Tok::Sym("[") => ExprKind::List(self.list("]")?),
            Tok::Word("len") => {
                self.expect(Tok::Sym("("), "write `len(list)`")?;
                let list = self.expr()?;
                self.expect(Tok::Sym(")"), "close `len(list)` with `)`")?;
                ExprKind::Len(Box::new(list))
            }
            Tok::Word(word @ ("all" | "any" | "sum")) => {
                let kind = match word { "all" => Across::All, "any" => Across::Any, _ => Across::Sum };
                self.expect(Tok::Sym("("), "write it like `all(x in items: x >= 0)`")?;
                let name = self.name("an item")?;
                self.expect(Tok::Word("in"), "say which list supplies the items")?;
                let list = Box::new(self.expr()?);
                self.expect(Tok::Sym(":"), "put `:` between the list and the item expression")?;
                let body = Box::new(self.expr()?);
                self.expect(Tok::Sym(")"), "close the expression with `)`")?;
                ExprKind::Across { kind, name, list, body }
            }
            Tok::Word("true") => ExprKind::Bool(true),
            Tok::Word("false") => ExprKind::Bool(false),
            Tok::Word("result") => ExprKind::Result,
            Tok::Name(name) => {
                if self.accept(Tok::Sym("(")) {
                    ExprKind::Call(name, self.list(")")?)
                } else if self.start_of_record() {
                    self.next();
                    let mut fields = Vec::new();
                    loop {
                        self.skip_newlines();
                        if self.accept(Tok::Sym("}")) { break; }
                        let field = self.name("a struct field")?;
                        self.expect(Tok::Sym(":"), "put `:` before the field value")?;
                        fields.push((field, self.expr()?));
                        if !self.accept(Tok::Sym(",")) && !matches!(self.peek(), Tok::Newline | Tok::Sym("}")) {
                            return self.problem(self.pos(), "Separate struct fields with a comma or newline", "add `,` before the next field");
                        }
                    }
                    ExprKind::MakeRecord(name, fields)
                } else {
                    ExprKind::Name(name)
                }
            }
            Tok::Sym("(") => {
                let inner = self.expr()?;
                self.expect(Tok::Sym(")"), "close the bracket with `)`")?;
                return Ok(inner);
            }
            other => {
                return self.problem(pos, format!("Expected a value but found {}", describe(&other)), "write a number, a name, `true`, `false` or a calculation");
            }
        };
        Ok(Expr::new(kind, pos))
    }

    fn start_of_record(&self) -> bool {
        if *self.peek() != Tok::Sym("{") { return false; }
        let after = self.tokens[self.at + 1..].iter().filter(|(token, _)| *token != Tok::Newline);
        let mut after = after.map(|(token, _)| token);
        matches!((after.next(), after.next()), (Some(Tok::Name(_)), Some(Tok::Sym(":"))))
    }

    /// Values separated by commas, up to and including the closing bracket.
    fn list(&mut self, close: &'static str) -> Parsed<Vec<Expr>> {
        let mut items = Vec::new();
        while *self.peek() != Tok::Sym(close) {
            items.push(self.expr()?);
            if !self.accept(Tok::Sym(",")) {
                break;
            }
        }
        self.expect(Tok::Sym(close), "separate values with `,` and close the list")?;
        Ok(items)
    }
}
