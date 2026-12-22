use crate::ast::*;
use crate::diag::{Code, Diagnostic};
use crate::lexer::{Comment, Tok, Token, lex};
use crate::span::Span;

pub const MAX_DEPTH: usize = 128;

pub struct Parsed {
    pub program: Program,
    pub comments: Vec<Comment>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse(source: &str) -> Parsed {
    let lexed = lex(source);
    let mut p = Parser {
        tokens: lexed.tokens,
        pos: 0,
        diags: lexed.diagnostics,
        depth: 0,
        too_deep: false,
    };
    let program = p.program();
    let mut diagnostics = p.diags;
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end, d.code));
    diagnostics.dedup();
    Parsed {
        program,
        comments: lexed.comments,
        diagnostics,
    }
}

type PResult<T> = Result<T, ()>;

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    diags: Vec<Diagnostic>,
    depth: usize,
    too_deep: bool,
}

fn type_hint(word: &str) -> Option<&'static str> {
    Some(match word {
        "str" | "string" | "String" => "Str",
        "int" | "i64" | "i32" | "u64" | "usize" | "isize" => "Int",
        "bool" => "Bool",
        "unit" => "Unit",
        "list" | "vec" | "Vec" => "List",
        "map" | "HashMap" | "BTreeMap" => "Map",
        "option" => "Option",
        "result" => "Result",
        "error" | "err" | "Err" => "Error",
        _ => return None,
    })
}

fn binop(tok: &Tok) -> Option<BinOp> {
    Some(match tok {
        Tok::Plus => BinOp::Add,
        Tok::Minus => BinOp::Sub,
        Tok::Star => BinOp::Mul,
        Tok::Slash => BinOp::Div,
        Tok::Percent => BinOp::Rem,
        Tok::PlusPlus => BinOp::Concat,
        Tok::EqEq => BinOp::Eq,
        Tok::Ne => BinOp::Ne,
        Tok::Lt => BinOp::Lt,
        Tok::Le => BinOp::Le,
        Tok::Gt => BinOp::Gt,
        Tok::Ge => BinOp::Ge,
        Tok::And => BinOp::And,
        Tok::Or => BinOp::Or,
        _ => return None,
    })
}

fn is_item_start(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Fn | Tok::Struct | Tok::Enum | Tok::Type | Tok::Const
    ) || matches!(tok, Tok::Ident(s) if s == "example")
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        let i = (self.pos + n).min(self.tokens.len() - 1);
        &self.tokens[i].tok
    }

    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }

    fn prev_end(&self) -> u32 {
        if self.pos == 0 {
            0
        } else {
            self.tokens[self.pos - 1].span.end
        }
    }

    fn since(&self, start: Span) -> Span {
        Span {
            start: start.start,
            end: self.prev_end().max(start.start),
        }
    }

    fn bump(&mut self) -> Token {
        let t = self.tokens[self.pos].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn at(&self, tok: &Tok) -> bool {
        self.peek() == tok
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.at(tok) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error(&mut self, code: Code, span: Span, message: impl Into<String>) {
        self.diags.push(Diagnostic::new(code, span, message));
    }

    fn unexpected(&mut self, expected: &str) {
        let found = self.peek().describe();
        let span = self.span();
        self.error(
            Code::E0101,
            span,
            format!("expected {expected}, found {found}"),
        );
    }

    fn expect(&mut self, tok: &Tok) -> PResult<Span> {
        if self.at(tok) {
            Ok(self.bump().span)
        } else if *tok == Tok::Semi && self.pos > 0 {
            let end = self.prev_end() as usize;
            let found = self.peek().describe();
            self.error(
                Code::E0101,
                Span::new(end, end),
                format!("expected `;` after this, found {found}"),
            );
            Err(())
        } else {
            self.unexpected(&format!("`{}`", tok.text()));
            Err(())
        }
    }

    fn enter(&mut self) -> PResult<()> {
        if self.depth >= MAX_DEPTH {
            if !self.too_deep {
                let span = self.span();
                self.error(
                    Code::E0101,
                    span,
                    format!("nesting is deeper than {MAX_DEPTH} levels"),
                );
            }
            self.too_deep = true;
            Err(())
        } else {
            self.depth += 1;
            Ok(())
        }
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn value_name(&mut self, what: &str) -> PResult<Name> {
        match self.peek().clone() {
            Tok::Ident(text) => {
                let span = self.bump().span;
                Ok(Name { text, span })
            }
            Tok::TypeIdent(text) => {
                let span = self.bump().span;
                let lower = text.to_ascii_lowercase();
                self.diags.push(
                    Diagnostic::new(
                        Code::E0103,
                        span,
                        format!("{what} `{text}` must be lower_snake_case"),
                    )
                    .with_suggestion(format!("rename it to `{lower}`")),
                );
                Ok(Name { text, span })
            }
            _ => {
                self.unexpected(what);
                Err(())
            }
        }
    }

    fn type_name(&mut self, what: &str) -> PResult<Name> {
        match self.peek().clone() {
            Tok::TypeIdent(text) => {
                let span = self.bump().span;
                Ok(Name { text, span })
            }
            Tok::Ident(text) => {
                let span = self.bump().span;
                let mut upper = text.clone();
                if let Some(first) = upper.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let upper = upper.replace('_', "");
                self.diags.push(
                    Diagnostic::new(
                        Code::E0103,
                        span,
                        format!("{what} `{text}` must be UpperCamelCase"),
                    )
                    .with_suggestion(format!("rename it to `{upper}`")),
                );
                Ok(Name { text, span })
            }
            _ => {
                self.unexpected(what);
                Err(())
            }
        }
    }

    fn program(&mut self) -> Program {
        let mut items = Vec::new();
        while !self.at(&Tok::Eof) {
            let start = self.pos;
            let item = match self.peek() {
                Tok::Fn => self.fn_decl().map(Item::Fn),
                Tok::Struct => self.struct_decl().map(Item::Struct),
                Tok::Enum => self.enum_decl().map(Item::Enum),
                Tok::Type => self.type_alias().map(Item::TypeAlias),
                Tok::Const => self.const_decl().map(Item::Const),
                Tok::Ident(s) if s == "example" => self.example_decl().map(Item::Example),
                _ => {
                    self.unexpected(
                        "an item (`fn`, `struct`, `enum`, `type`, `const` or `example`)",
                    );
                    Err(())
                }
            };
            match item {
                Ok(item) => items.push(item),
                Err(()) => {
                    if self.pos == start {
                        self.bump();
                    }
                    while !self.at(&Tok::Eof) && !is_item_start(self.peek()) {
                        self.bump();
                    }
                }
            }
            self.depth = 0;
            self.too_deep = false;
        }
        Program { items }
    }

    fn fn_decl(&mut self) -> PResult<FnDecl> {
        let start = self.expect(&Tok::Fn)?;
        let name = self.value_name("a function name")?;
        self.expect(&Tok::LParen)?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            let pstart = self.span();
            let pname = self.value_name("a parameter name")?;
            self.expect(&Tok::Colon)?;
            let ty = self.type_expr()?;
            params.push(Param {
                name: pname,
                ty,
                span: self.since(pstart),
            });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        if !self.at(&Tok::Arrow) {
            let span = self.span();
            self.diags.push(
                Diagnostic::new(
                    Code::E0101,
                    span,
                    format!(
                        "expected `->` and a return type, found {}",
                        self.peek().describe()
                    ),
                )
                .with_suggestion("every function declares its return type; write `-> Unit` if it returns nothing"),
            );
            return Err(());
        }
        self.bump();
        let ret = self.type_expr()?;
        let needs = if self.at(&Tok::Needs) {
            self.needs()?
        } else {
            Vec::new()
        };
        let body = self.block()?;
        Ok(FnDecl {
            name,
            params,
            ret,
            needs,
            body,
            span: self.since(start),
        })
    }

    fn needs(&mut self) -> PResult<Vec<Perm>> {
        self.expect(&Tok::Needs)?;
        let mut perms = vec![self.perm()?];
        while self.eat(&Tok::Comma) {
            if matches!(self.peek(), Tok::LBrace | Tok::Semi) {
                break;
            }
            perms.push(self.perm()?);
        }
        Ok(perms)
    }

    fn perm(&mut self) -> PResult<Perm> {
        let start = self.span();
        let kind = self.value_name("a permission")?;
        let member = if self.eat(&Tok::Dot) {
            Some(self.value_name("a permission name")?)
        } else {
            None
        };
        let arg = if self.eat(&Tok::LParen) {
            match self.peek().clone() {
                Tok::Str(value) => {
                    let span = self.bump().span;
                    self.expect(&Tok::RParen)?;
                    Some(StrLit { value, span })
                }
                _ => {
                    let bad_start = self.span();
                    while !matches!(
                        self.peek(),
                        Tok::RParen | Tok::LBrace | Tok::Semi | Tok::Eof
                    ) {
                        self.bump();
                    }
                    let span = self.since(bad_start);
                    self.diags.push(
                        Diagnostic::new(
                            Code::E0311,
                            span,
                            "permission arguments must be string literals",
                        )
                        .with_suggestion("write the exact path, host or name in quotes, for example fs.read(\"./data\")"),
                    );
                    self.eat(&Tok::RParen);
                    None
                }
            }
        } else {
            None
        };
        Ok(Perm {
            kind,
            member,
            arg,
            span: self.since(start),
        })
    }

    fn type_expr(&mut self) -> PResult<TypeExpr> {
        self.enter()?;
        let r = self.type_expr_inner();
        self.leave();
        r
    }

    fn type_expr_inner(&mut self) -> PResult<TypeExpr> {
        let start = self.span();
        let name = match self.peek().clone() {
            Tok::TypeIdent(text) => {
                let span = self.bump().span;
                Name { text, span }
            }
            Tok::Ident(text) => {
                let span = self.span();
                let mut d = Diagnostic::new(
                    Code::E0101,
                    span,
                    format!("expected a type, found identifier `{text}`"),
                );
                d = match type_hint(&text) {
                    Some(h) => d.with_suggestion(format!("use `{h}`")),
                    None => d.with_suggestion("type names start with an uppercase letter"),
                };
                self.diags.push(d);
                return Err(());
            }
            Tok::Fn => {
                let span = self.span();
                self.diags.push(
                    Diagnostic::new(
                        Code::E0101,
                        span,
                        "function types can only be written in a `type` declaration",
                    )
                    .with_suggestion("declare `type Name = fn(...) -> ...;` and use `Name` here"),
                );
                return Err(());
            }
            Tok::LParen if self.peek_at(1) == &Tok::RParen => {
                let span = Span::new(
                    self.tokens[self.pos].span.start as usize,
                    self.tokens[self.pos + 1].span.end as usize,
                );
                self.diags.push(
                    Diagnostic::new(
                        Code::E0101,
                        span,
                        "`()` is a value; its type is written `Unit`",
                    )
                    .with_suggestion("use `Unit`"),
                );
                return Err(());
            }
            _ => {
                self.unexpected("a type");
                return Err(());
            }
        };
        let mut args = Vec::new();
        if self.eat(&Tok::Lt) {
            loop {
                args.push(self.type_expr()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            if self.at(&Tok::Ge) {
                let s = self.tokens[self.pos].span;
                self.tokens[self.pos] = Token {
                    tok: Tok::Eq,
                    span: Span {
                        start: s.start + 1,
                        end: s.end,
                    },
                };
                return Ok(TypeExpr {
                    name,
                    args,
                    span: Span {
                        start: start.start,
                        end: s.start + 1,
                    },
                });
            }
            self.expect(&Tok::Gt)?;
        }
        Ok(TypeExpr {
            name,
            args,
            span: self.since(start),
        })
    }

    fn struct_decl(&mut self) -> PResult<StructDecl> {
        let start = self.expect(&Tok::Struct)?;
        let name = self.type_name("a struct name")?;
        self.expect(&Tok::LBrace)?;
        let mut fields = Vec::new();
        loop {
            let fstart = self.span();
            let fname = self.value_name("a field name")?;
            self.expect(&Tok::Colon)?;
            let ty = self.type_expr()?;
            fields.push(Field {
                name: fname,
                ty,
                span: self.since(fstart),
            });
            if !self.eat(&Tok::Comma) || self.at(&Tok::RBrace) {
                break;
            }
        }
        self.expect(&Tok::RBrace)?;
        Ok(StructDecl {
            name,
            fields,
            span: self.since(start),
        })
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        let start = self.expect(&Tok::Enum)?;
        let name = self.type_name("an enum name")?;
        self.expect(&Tok::LBrace)?;
        let mut variants = Vec::new();
        loop {
            let vstart = self.span();
            let vname = self.type_name("a variant name")?;
            let mut fields = Vec::new();
            if self.eat(&Tok::LParen) {
                loop {
                    fields.push(self.type_expr()?);
                    if !self.eat(&Tok::Comma) || self.at(&Tok::RParen) {
                        break;
                    }
                }
                self.expect(&Tok::RParen)?;
            }
            variants.push(Variant {
                name: vname,
                fields,
                span: self.since(vstart),
            });
            if !self.eat(&Tok::Comma) || self.at(&Tok::RBrace) {
                break;
            }
        }
        self.expect(&Tok::RBrace)?;
        Ok(EnumDecl {
            name,
            variants,
            span: self.since(start),
        })
    }

    fn type_alias(&mut self) -> PResult<TypeAliasDecl> {
        let start = self.expect(&Tok::Type)?;
        let name = self.type_name("a type name")?;
        self.expect(&Tok::Eq)?;
        self.expect(&Tok::Fn)?;
        self.expect(&Tok::LParen)?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            params.push(self.type_expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        self.expect(&Tok::Arrow)?;
        let ret = self.type_expr()?;
        let needs = if self.at(&Tok::Needs) {
            self.needs()?
        } else {
            Vec::new()
        };
        self.expect(&Tok::Semi)?;
        Ok(TypeAliasDecl {
            name,
            params,
            ret,
            needs,
            span: self.since(start),
        })
    }

    fn example_decl(&mut self) -> PResult<ExampleDecl> {
        let start = self.span();
        self.bump();
        let name = match self.peek().clone() {
            Tok::Str(text) => {
                let span = self.span();
                self.bump();
                Name { text, span }
            }
            _ => {
                self.unexpected(
                    "a quoted description after `example`, like example \"adds two numbers\"",
                );
                return Err(());
            }
        };
        let body = self.block()?;
        Ok(ExampleDecl {
            name,
            body,
            span: self.since(start),
        })
    }

    fn const_decl(&mut self) -> PResult<ConstDecl> {
        let start = self.expect(&Tok::Const)?;
        let name = self.value_name("a constant name")?;
        self.expect(&Tok::Colon)?;
        let ty = self.type_expr()?;
        self.expect(&Tok::Eq)?;
        let lstart = self.span();
        let kind = match self.peek().clone() {
            Tok::Int(n) => {
                self.bump();
                ExprKind::Int(n)
            }
            Tok::Dec(d) => {
                self.bump();
                ExprKind::Dec(d)
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Str(s)
            }
            Tok::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::LParen if self.peek_at(1) == &Tok::RParen => {
                self.bump();
                self.bump();
                ExprKind::Unit
            }
            _ => {
                self.unexpected("a literal (constants hold literals only)");
                return Err(());
            }
        };
        let value = Expr {
            kind,
            span: self.since(lstart),
        };
        self.expect(&Tok::Semi)?;
        Ok(ConstDecl {
            name,
            ty,
            value,
            span: self.since(start),
        })
    }

    fn block(&mut self) -> PResult<Block> {
        self.enter()?;
        let r = self.block_inner();
        self.leave();
        r
    }

    fn block_inner(&mut self) -> PResult<Block> {
        let start = self.expect(&Tok::LBrace)?;
        let mut stmts = Vec::new();
        let mut tail = None;
        loop {
            if self.eat(&Tok::RBrace) {
                break;
            }
            if self.at(&Tok::Eof) {
                self.unexpected("`}`");
                return Err(());
            }
            if tail.is_some() {
                self.unexpected("`}` after the block's final expression");
                return Err(());
            }
            let before = self.pos;
            match self.stmt() {
                Ok(StmtOrTail::Stmt(s)) => stmts.push(s),
                Ok(StmtOrTail::Tail(e)) => tail = Some(Box::new(e)),
                Err(()) => {
                    if self.too_deep {
                        return Err(());
                    }
                    self.recover_stmt(before)?;
                }
            }
        }
        Ok(Block {
            stmts,
            tail,
            span: self.since(start),
        })
    }

    fn recover_stmt(&mut self, before: usize) -> PResult<()> {
        if self.pos == before {
            self.bump();
        }
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return Err(()),
                Tok::Semi if depth == 0 => {
                    self.bump();
                    return Ok(());
                }
                Tok::RBrace if depth == 0 => return Ok(()),
                Tok::LBrace => {
                    depth += 1;
                    self.bump();
                }
                Tok::RBrace => {
                    depth -= 1;
                    self.bump();
                }
                t if is_item_start(t) => return Err(()),
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn stmt(&mut self) -> PResult<StmtOrTail> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Let if matches!(self.peek_at(1), Tok::Ident(m) if m == "mut") => {
                self.bump();
                let span = self.bump().span;
                self.diags.push(
                    Diagnostic::new(Code::E0101, span, "Kavach has no `let mut`")
                        .with_suggestion("write `var name = value;` for a variable you assign again later; `let` is for values that never change"),
                );
                let name = self.value_name("a variable name")?;
                let ty = if self.eat(&Tok::Colon) {
                    Some(self.type_expr()?)
                } else {
                    None
                };
                self.expect(&Tok::Eq)?;
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                StmtKind::Var { name, ty, value }
            }
            Tok::Let => {
                self.bump();
                let target = if self.at(&Tok::Underscore) {
                    LetTarget::Discard(self.bump().span)
                } else {
                    LetTarget::Name(self.value_name("a variable name")?)
                };
                let ty = if self.eat(&Tok::Colon) {
                    Some(self.type_expr()?)
                } else {
                    None
                };
                self.expect(&Tok::Eq)?;
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                StmtKind::Let { target, ty, value }
            }
            Tok::Var => {
                self.bump();
                let name = self.value_name("a variable name")?;
                let ty = if self.eat(&Tok::Colon) {
                    Some(self.type_expr()?)
                } else {
                    None
                };
                self.expect(&Tok::Eq)?;
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                StmtKind::Var { name, ty, value }
            }
            Tok::While => {
                self.bump();
                if self.at(&Tok::Let) {
                    let span = self.span();
                    self.diags.push(
                        Diagnostic::new(Code::E0101, span, "Kavach has no `while let`")
                            .with_suggestion("loop with a flag and a `match`: `var done = false; while not done { match stdin.read_line() { Some(line) => { ... } None => { done = true; } } }`"),
                    );
                    return Err(());
                }
                let cond = self.expr()?;
                self.expect_block_start()?;
                let body = self.block()?;
                StmtKind::While { cond, body }
            }
            Tok::For => {
                self.bump();
                let var = self.value_name("a loop variable")?;
                self.expect(&Tok::In)?;
                let iter = self.expr()?;
                self.expect_block_start()?;
                let body = self.block()?;
                StmtKind::For { var, iter, body }
            }
            Tok::Return => {
                self.bump();
                if self.at(&Tok::Semi) {
                    let span = self.span();
                    self.diags.push(
                        Diagnostic::new(Code::E0101, span, "`return` needs a value")
                            .with_suggestion("write `return ();` in a function that returns Unit"),
                    );
                    return Err(());
                }
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                StmtKind::Return { value }
            }
            Tok::Break => {
                self.bump();
                self.expect(&Tok::Semi)?;
                StmtKind::Break
            }
            Tok::Continue => {
                self.bump();
                self.expect(&Tok::Semi)?;
                StmtKind::Continue
            }
            Tok::Ident(name)
                if matches!(
                    self.peek_at(1),
                    Tok::Plus | Tok::Minus | Tok::Star | Tok::Slash | Tok::Percent | Tok::PlusPlus
                ) && self.peek_at(2) == &Tok::Eq
                    && self.tokens[self.pos + 1].span.end
                        == self.tokens[self.pos + 2].span.start =>
            {
                let op = self.peek_at(1).text();
                let span = Span::new(
                    self.tokens[self.pos + 1].span.start as usize,
                    self.tokens[self.pos + 2].span.end as usize,
                );
                self.diags.push(
                    Diagnostic::new(Code::E0101, span, format!("Kavach has no `{op}=`"))
                        .with_suggestion(format!("write `{name} = {name} {op} value;`")),
                );
                return Err(());
            }
            Tok::Ident(_) if self.peek_at(1) == &Tok::Eq => {
                let name = self.value_name("a variable name")?;
                self.bump();
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                StmtKind::Assign { name, value }
            }
            Tok::If | Tok::Match | Tok::LBrace => {
                let expr = self.block_like()?;
                if self.eat(&Tok::Semi) {
                    StmtKind::Expr { expr, semi: true }
                } else if self.at(&Tok::RBrace) {
                    return Ok(StmtOrTail::Tail(expr));
                } else {
                    StmtKind::Expr { expr, semi: false }
                }
            }
            _ => {
                let expr = self.expr()?;
                if self.eat(&Tok::Semi) {
                    StmtKind::Expr { expr, semi: true }
                } else if self.at(&Tok::RBrace) {
                    return Ok(StmtOrTail::Tail(expr));
                } else {
                    let span = self.span();
                    let mut d = Diagnostic::new(
                        Code::E0101,
                        span,
                        format!("expected `;` or `}}`, found {}", self.peek().describe()),
                    );
                    if self.at(&Tok::Eq) {
                        d = d.with_suggestion(
                            "only a plain variable can be assigned: `name = value;`",
                        );
                    }
                    self.diags.push(d);
                    return Err(());
                }
            }
        };
        Ok(StmtOrTail::Stmt(Stmt {
            kind,
            span: self.since(start),
        }))
    }

    fn expect_block_start(&mut self) -> PResult<()> {
        if self.at(&Tok::LBrace) {
            return Ok(());
        }
        let span = self.span();
        let mut d = Diagnostic::new(
            Code::E0101,
            span,
            format!("expected `{{`, found {}", self.peek().describe()),
        );
        if self.at(&Tok::Eq) {
            d = d.with_suggestion("use `==` to compare");
        }
        self.diags.push(d);
        Err(())
    }

    fn block_like(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = match self.peek() {
            Tok::If => self.if_expr(),
            Tok::Match => self.match_expr(),
            _ => {
                let b = self.block()?;
                let span = b.span;
                Ok(Expr {
                    kind: ExprKind::Block(b),
                    span,
                })
            }
        };
        self.leave();
        r
    }

    fn expr(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = self.expr_inner();
        self.leave();
        r
    }

    fn expr_inner(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.unary()?;
        let mut first: Option<BinOp> = None;
        let mut reported = false;
        while let Some(op) = binop(self.peek()) {
            let op_span = self.bump().span;
            let rhs = self.unary()?;
            match first {
                None => first = Some(op),
                Some(f) if !reported => {
                    if f != op {
                        let logic = |o: BinOp| matches!(o, BinOp::And | BinOp::Or);
                        let compare = |o: BinOp| {
                            matches!(
                                o,
                                BinOp::Eq
                                    | BinOp::Ne
                                    | BinOp::Lt
                                    | BinOp::Le
                                    | BinOp::Gt
                                    | BinOp::Ge
                            )
                        };
                        let hint = if (logic(f) && compare(op)) || (compare(f) && logic(op)) {
                            "Kavach has no operator precedence; wrap each comparison in parentheses, for example `(a < b) and (b < c)`".to_string()
                        } else {
                            format!(
                                "Kavach has no operator precedence; write `(a {} b) {} c` or `a {} (b {} c)`",
                                f.text(),
                                op.text(),
                                f.text(),
                                op.text()
                            )
                        };
                        self.diags.push(
                            Diagnostic::new(
                                Code::E0102,
                                op_span,
                                format!(
                                    "`{}` and `{}` cannot be mixed without parentheses",
                                    f.text(),
                                    op.text()
                                ),
                            )
                            .with_suggestion(hint),
                        );
                        reported = true;
                    } else if !op.is_associative() {
                        self.diags.push(
                            Diagnostic::new(
                                Code::E0102,
                                op_span,
                                format!("`{}` cannot be chained without parentheses", op.text()),
                            )
                            .with_suggestion(format!(
                                "write `(a {} b) {} c`",
                                op.text(),
                                op.text()
                            )),
                        );
                        reported = true;
                    }
                }
                Some(_) => {}
            }
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span: self.since(start),
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<Expr> {
        let start = self.span();
        let op = match self.peek() {
            Tok::Minus => Some(UnOp::Neg),
            Tok::Not => Some(UnOp::Not),
            _ => None,
        };
        match op {
            Some(op) => {
                self.bump();
                if matches!(self.peek(), Tok::Minus | Tok::Not) {
                    let span = self.span();
                    self.diags.push(
                        Diagnostic::new(Code::E0101, span, "prefix operators cannot be stacked")
                            .with_suggestion("add parentheses, for example `-(-x)`"),
                    );
                    return Err(());
                }
                let expr = self.postfix()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op,
                        expr: Box::new(expr),
                    },
                    span: self.since(start),
                })
            }
            None => self.postfix(),
        }
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut e = self.primary()?;
        loop {
            match self.peek() {
                Tok::LParen => {
                    self.bump();
                    let mut args = Vec::new();
                    while !self.at(&Tok::RParen) {
                        let label = match (self.peek().clone(), self.peek_at(1)) {
                            (Tok::Ident(text), Tok::Colon) => {
                                let span = self.bump().span;
                                self.bump();
                                Some(Name { text, span })
                            }
                            _ => None,
                        };
                        let value = self.expr()?;
                        args.push(Arg { label, value });
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(&Tok::RParen)?;
                    e = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(e),
                            args,
                        },
                        span: self.since(start),
                    };
                }
                Tok::Dot if self.peek_at(1) == &Tok::Dot => {
                    let span = self.span();
                    self.diags.push(
                        Diagnostic::new(Code::E0101, span, "Kavach has no `..` ranges")
                            .with_suggestion("use `list.range(from, to)`, which excludes `to`: `for i in list.range(0, n) { ... }`"),
                    );
                    return Err(());
                }
                Tok::Colon if self.peek_at(1) == &Tok::Colon => {
                    let span = self.span();
                    self.diags.push(
                        Diagnostic::new(Code::E0101, span, "Kavach has no `::` paths")
                            .with_suggestion("write enum variants bare, as in `Circle(2)` or `None`, and call library functions as `module.function(...)`"),
                    );
                    return Err(());
                }
                Tok::LBracket => {
                    let span = self.span();
                    self.diags.push(
                        Diagnostic::new(Code::E0101, span, "Kavach has no indexing with `[...]`")
                            .with_suggestion(
                                "use `list.get(xs, i)`, which returns `Option`, and `match` on it",
                            ),
                    );
                    return Err(());
                }
                Tok::Dot => {
                    self.bump();
                    let name = match self.peek().clone() {
                        Tok::Ident(text) => {
                            let span = self.bump().span;
                            Name { text, span }
                        }
                        _ => {
                            self.unexpected("a field or function name after `.`");
                            return Err(());
                        }
                    };
                    e = Expr {
                        kind: ExprKind::Field {
                            expr: Box::new(e),
                            name,
                        },
                        span: self.since(start),
                    };
                }
                Tok::Question => {
                    self.bump();
                    e = Expr {
                        kind: ExprKind::Try(Box::new(e)),
                        span: self.since(start),
                    };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn primary(&mut self) -> PResult<Expr> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Int(n) => {
                self.bump();
                ExprKind::Int(n)
            }
            Tok::Dec(d) => {
                self.bump();
                ExprKind::Dec(d)
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Str(s)
            }
            Tok::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::Ident(s) => {
                self.bump();
                ExprKind::Name(s)
            }
            Tok::TypeIdent(s) => {
                self.bump();
                ExprKind::TypeName(s)
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    ExprKind::Unit
                } else {
                    let inner = self.expr()?;
                    self.expect(&Tok::RParen)?;
                    ExprKind::Paren(Box::new(inner))
                }
            }
            Tok::LBracket => {
                self.bump();
                let mut items = Vec::new();
                while !self.at(&Tok::RBracket) {
                    items.push(self.expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RBracket)?;
                ExprKind::List(items)
            }
            Tok::If | Tok::Match | Tok::LBrace => return self.block_like(),
            _ => {
                self.unexpected("an expression");
                return Err(());
            }
        };
        Ok(Expr {
            kind,
            span: self.since(start),
        })
    }

    fn if_expr(&mut self) -> PResult<Expr> {
        let start = self.expect(&Tok::If)?;
        if self.at(&Tok::Let) {
            let span = self.span();
            self.diags.push(
                Diagnostic::new(Code::E0101, span, "Kavach has no `if let`")
                    .with_suggestion("use `match value { Some(x) => ..., None => ... }`"),
            );
            return Err(());
        }
        let cond = self.expr()?;
        self.expect_block_start()?;
        let then = self.block()?;
        let els = if self.eat(&Tok::Else) {
            if self.at(&Tok::If) {
                self.enter()?;
                let nested = self.if_expr();
                self.leave();
                Some(Else::If(Box::new(nested?)))
            } else {
                Some(Else::Block(self.block()?))
            }
        } else {
            None
        };
        Ok(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then,
                els,
            },
            span: self.since(start),
        })
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let start = self.expect(&Tok::Match)?;
        let scrutinee = self.expr()?;
        self.expect_block_start()?;
        self.bump();
        let mut arms = Vec::new();
        while !self.at(&Tok::RBrace) {
            let astart = self.span();
            let pattern = self.pattern()?;
            self.expect(&Tok::FatArrow)?;
            let body = self.expr()?;
            let block_body = body.is_block_like();
            arms.push(Arm {
                pattern,
                body,
                span: self.since(astart),
            });
            if self.eat(&Tok::Comma) || block_body {
                continue;
            }
            if !self.at(&Tok::RBrace) {
                self.unexpected("`,` or `}` after a match arm");
                return Err(());
            }
        }
        self.expect(&Tok::RBrace)?;
        Ok(Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: self.since(start),
        })
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        self.enter()?;
        let r = self.pattern_inner();
        self.leave();
        r
    }

    fn pattern_inner(&mut self) -> PResult<Pattern> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Underscore => {
                self.bump();
                PatternKind::Wildcard
            }
            Tok::Ident(s) => {
                self.bump();
                PatternKind::Bind(s)
            }
            Tok::Int(n) => {
                self.bump();
                PatternKind::Int(n)
            }
            Tok::Str(s) => {
                self.bump();
                PatternKind::Str(s)
            }
            Tok::True => {
                self.bump();
                PatternKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                PatternKind::Bool(false)
            }
            Tok::LParen if self.peek_at(1) == &Tok::RParen => {
                self.bump();
                self.bump();
                PatternKind::Unit
            }
            Tok::TypeIdent(text) => {
                let span = self.bump().span;
                let mut args = Vec::new();
                if self.eat(&Tok::LParen) {
                    loop {
                        args.push(self.pattern()?);
                        if !self.eat(&Tok::Comma) || self.at(&Tok::RParen) {
                            break;
                        }
                    }
                    self.expect(&Tok::RParen)?;
                }
                PatternKind::Variant {
                    name: Name { text, span },
                    args,
                }
            }
            _ => {
                self.unexpected("a pattern");
                return Err(());
            }
        };
        Ok(Pattern {
            kind,
            span: self.since(start),
        })
    }
}

enum StmtOrTail {
    Stmt(Stmt),
    Tail(Expr),
}
