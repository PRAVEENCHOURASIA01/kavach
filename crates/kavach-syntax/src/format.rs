use crate::ast::*;
use crate::doc::{Doc, concat, group, nest, render, text};
use crate::lexer::Comment;
use crate::parser::parse;
use crate::span::LineIndex;

pub const WIDTH: usize = 100;

pub enum FormatError {
    Syntax(Vec<crate::diag::Diagnostic>),
}

pub fn format_source(source: &str) -> Result<String, FormatError> {
    let parsed = parse(source);
    if !parsed.diagnostics.is_empty() {
        return Err(FormatError::Syntax(parsed.diagnostics));
    }
    Ok(format_program(&parsed.program, source, &parsed.comments))
}

pub fn format_ast(program: &Program) -> String {
    format_program(program, "", &[])
}

pub fn format_program(program: &Program, source: &str, comments: &[Comment]) -> String {
    let mut f = Formatter {
        source,
        index: LineIndex::new(source),
        comments,
        next: 0,
        last_end: 0,
    };
    let doc = f.program(program);
    let mut out = render(&doc, WIDTH);
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

struct Formatter<'a> {
    source: &'a str,
    index: LineIndex<'a>,
    comments: &'a [Comment],
    next: usize,
    last_end: usize,
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn comma_list(items: Vec<Doc>, open: &str, close: &str) -> Doc {
    if items.is_empty() {
        return text(format!("{open}{close}"));
    }
    let mut inner = vec![Doc::SoftLine];
    let n = items.len();
    for (i, item) in items.into_iter().enumerate() {
        inner.push(item);
        if i + 1 < n {
            inner.push(text(","));
            inner.push(Doc::Line);
        }
    }
    inner.push(Doc::IfBreak(",", ""));
    group(concat(vec![
        text(open),
        nest(concat(inner)),
        Doc::SoftLine,
        text(close),
    ]))
}

impl<'a> Formatter<'a> {
    fn gap_has_blank(&self, from: usize, to: usize) -> bool {
        if self.source.is_empty() || from >= to || to > self.source.len() {
            return false;
        }
        self.source[from..to].matches('\n').count() >= 2
    }

    fn leading(&mut self, start: u32, out: &mut Vec<Doc>, allow_blank: bool) -> bool {
        let mut first = true;
        let mut wrote_blank = false;
        while self.next < self.comments.len() && self.comments[self.next].span.start < start {
            let c = &self.comments[self.next];
            if (allow_blank || !first) && self.gap_has_blank(self.last_end, c.span.start as usize) {
                out.push(Doc::HardLine);
                wrote_blank |= first;
            }
            out.push(text(c.text.clone()));
            out.push(Doc::HardLine);
            self.last_end = c.span.end as usize;
            self.next += 1;
            first = false;
        }
        if (allow_blank || !first) && self.gap_has_blank(self.last_end, start as usize) {
            out.push(Doc::HardLine);
            if first {
                wrote_blank = true;
            }
        }
        wrote_blank
    }

    fn trailing(&mut self, end: u32, out: &mut Vec<Doc>) {
        self.last_end = self.last_end.max(end as usize);
        if self.next < self.comments.len() && !self.source.is_empty() {
            let c = &self.comments[self.next];
            if c.span.start >= end
                && self.index.line_of(c.span.start as usize) == self.index.line_of(end as usize)
            {
                out.push(text(format!(" {}", c.text)));
                self.last_end = c.span.end as usize;
                self.next += 1;
            }
        }
    }

    fn remaining_before(&mut self, end: u32, out: &mut Vec<Doc>, allow_blank: bool) {
        let mut first = true;
        while self.next < self.comments.len() && self.comments[self.next].span.start < end {
            let c = &self.comments[self.next];
            if (allow_blank || !first) && self.gap_has_blank(self.last_end, c.span.start as usize) {
                out.push(Doc::HardLine);
            }
            first = false;
            out.push(Doc::HardLine);
            out.push(text(c.text.clone()));
            self.last_end = c.span.end as usize;
            self.next += 1;
        }
    }

    fn program(&mut self, program: &Program) -> Doc {
        let mut out = Vec::new();
        for (i, item) in program.items.iter().enumerate() {
            if i > 0 {
                out.push(Doc::HardLine);
                out.push(Doc::HardLine);
            }
            self.leading(item.span().start, &mut out, false);
            out.push(self.item(item));
            self.trailing(item.span().end, &mut out);
        }
        let mut tail = Vec::new();
        self.remaining_before(u32::MAX, &mut tail, !program.items.is_empty());
        if program.items.is_empty() {
            let leading = tail
                .iter()
                .take_while(|d| matches!(d, Doc::HardLine))
                .count();
            tail.drain(..leading);
        }
        out.extend(tail);
        concat(out)
    }

    fn item(&mut self, item: &Item) -> Doc {
        match item {
            Item::Fn(f) => self.fn_decl(f),
            Item::Struct(s) => {
                let mut body = Vec::new();
                for (i, field) in s.fields.iter().enumerate() {
                    body.push(Doc::HardLine);
                    self.leading(field.span.start, &mut body, i > 0);
                    body.push(concat(vec![
                        text(format!("{}: ", field.name.text)),
                        type_doc(&field.ty),
                        text(","),
                    ]));
                    self.trailing(field.span.end, &mut body);
                }
                self.remaining_before(s.span.end, &mut body, !s.fields.is_empty());
                concat(vec![
                    text(format!("struct {} {{", s.name.text)),
                    nest(concat(body)),
                    Doc::HardLine,
                    text("}"),
                ])
            }
            Item::Enum(e) => {
                let mut body = Vec::new();
                for (i, v) in e.variants.iter().enumerate() {
                    body.push(Doc::HardLine);
                    self.leading(v.span.start, &mut body, i > 0);
                    let mut parts = vec![text(v.name.text.clone())];
                    if !v.fields.is_empty() {
                        parts.push(text("("));
                        for (i, t) in v.fields.iter().enumerate() {
                            if i > 0 {
                                parts.push(text(", "));
                            }
                            parts.push(type_doc(t));
                        }
                        parts.push(text(")"));
                    }
                    parts.push(text(","));
                    body.push(concat(parts));
                    self.trailing(v.span.end, &mut body);
                }
                self.remaining_before(e.span.end, &mut body, !e.variants.is_empty());
                concat(vec![
                    text(format!("enum {} {{", e.name.text)),
                    nest(concat(body)),
                    Doc::HardLine,
                    text("}"),
                ])
            }
            Item::TypeAlias(t) => {
                let mut parts = vec![text(format!("type {} = fn(", t.name.text))];
                for (i, p) in t.params.iter().enumerate() {
                    if i > 0 {
                        parts.push(text(", "));
                    }
                    parts.push(type_doc(p));
                }
                parts.push(text(") -> "));
                parts.push(type_doc(&t.ret));
                if !t.needs.is_empty() {
                    parts.push(text(" needs"));
                    parts.push(needs_group(&t.needs, Doc::SoftLine));
                }
                parts.push(text(";"));
                concat(parts)
            }
            Item::Const(c) => concat(vec![
                text(format!("const {}: ", c.name.text)),
                type_doc(&c.ty),
                text(" = "),
                self.expr(&c.value),
                text(";"),
            ]),
            Item::Example(e) => concat(vec![
                text(format!("example {} ", quote(&e.name.text))),
                self.block(&e.body),
            ]),
        }
    }

    fn fn_decl(&mut self, f: &FnDecl) -> Doc {
        let params: Vec<Doc> = f
            .params
            .iter()
            .map(|p| concat(vec![text(format!("{}: ", p.name.text)), type_doc(&p.ty)]))
            .collect();
        let mut parts = vec![
            text(format!("fn {}", f.name.text)),
            comma_list(params, "(", ")"),
            text(" -> "),
            type_doc(&f.ret),
        ];
        if f.needs.is_empty() {
            parts.push(text(" "));
        } else {
            parts.push(text(" needs"));
            parts.push(needs_group(&f.needs, Doc::Line));
        }
        parts.push(self.block(&f.body));
        concat(parts)
    }

    fn block(&mut self, b: &Block) -> Doc {
        let has_comments =
            self.next < self.comments.len() && self.comments[self.next].span.start < b.span.end;
        if b.stmts.is_empty() && b.tail.is_none() && !has_comments {
            return text("{}");
        }
        let mut body = Vec::new();
        let mut first = true;
        for s in &b.stmts {
            body.push(Doc::HardLine);
            self.leading(s.span.start, &mut body, !first);
            body.push(self.stmt(s));
            self.trailing(s.span.end, &mut body);
            first = false;
        }
        if let Some(t) = &b.tail {
            body.push(Doc::HardLine);
            self.leading(t.span.start, &mut body, !first);
            body.push(self.expr(t));
            self.trailing(t.span.end, &mut body);
        }
        self.remaining_before(
            b.span.end,
            &mut body,
            !(b.stmts.is_empty() && b.tail.is_none()),
        );
        self.last_end = self.last_end.max(b.span.end as usize);
        concat(vec![
            text("{"),
            nest(concat(body)),
            Doc::HardLine,
            text("}"),
        ])
    }

    fn stmt(&mut self, s: &Stmt) -> Doc {
        match &s.kind {
            StmtKind::Let { target, ty, value } => {
                let name = match target {
                    LetTarget::Name(n) => n.text.clone(),
                    LetTarget::Discard(_) => "_".to_string(),
                };
                let mut parts = vec![text(format!("let {name}"))];
                if let Some(t) = ty {
                    parts.push(text(": "));
                    parts.push(type_doc(t));
                }
                parts.push(text(" = "));
                parts.push(self.expr(value));
                parts.push(text(";"));
                concat(parts)
            }
            StmtKind::Var { name, ty, value } => {
                let mut parts = vec![text(format!("var {}", name.text))];
                if let Some(t) = ty {
                    parts.push(text(": "));
                    parts.push(type_doc(t));
                }
                parts.push(text(" = "));
                parts.push(self.expr(value));
                parts.push(text(";"));
                concat(parts)
            }
            StmtKind::Assign { name, value } => concat(vec![
                text(format!("{} = ", name.text)),
                self.expr(value),
                text(";"),
            ]),
            StmtKind::Expr { expr, semi } => {
                let e = self.expr(expr);
                if *semi { concat(vec![e, text(";")]) } else { e }
            }
            StmtKind::While { cond, body } => concat(vec![
                text("while "),
                self.expr(cond),
                text(" "),
                self.block(body),
            ]),
            StmtKind::For { var, iter, body } => concat(vec![
                text(format!("for {} in ", var.text)),
                self.expr(iter),
                text(" "),
                self.block(body),
            ]),
            StmtKind::Return { value } => {
                concat(vec![text("return "), self.expr(value), text(";")])
            }
            StmtKind::Break => text("break;"),
            StmtKind::Continue => text("continue;"),
        }
    }

    fn expr(&mut self, e: &Expr) -> Doc {
        match &e.kind {
            ExprKind::Int(n) => text(n.to_string()),
            ExprKind::Dec(d) => text(d.clone()),
            ExprKind::Str(s) => text(quote(s)),
            ExprKind::Bool(b) => text(b.to_string()),
            ExprKind::Unit => text("()"),
            ExprKind::Name(n) | ExprKind::TypeName(n) => text(n.clone()),
            ExprKind::Paren(inner) => concat(vec![text("("), self.expr(inner), text(")")]),
            ExprKind::List(items) => {
                let docs = items.iter().map(|i| self.expr(i)).collect();
                comma_list(docs, "[", "]")
            }
            ExprKind::Binary { op, .. } => {
                let mut operands = Vec::new();
                collect_chain(e, *op, &mut operands);
                let mut first = None;
                let mut rest = Vec::new();
                for operand in operands {
                    let d = self.expr(operand);
                    if first.is_none() {
                        first = Some(d);
                    } else {
                        rest.push(Doc::Line);
                        rest.push(text(format!("{} ", op.text())));
                        rest.push(d);
                    }
                }
                group(concat(vec![
                    first.unwrap_or_else(|| text("")),
                    nest(concat(rest)),
                ]))
            }
            ExprKind::Unary { op, expr } => {
                let prefix = match op {
                    UnOp::Neg => "-",
                    UnOp::Not => "not ",
                };
                concat(vec![text(prefix), self.expr(expr)])
            }
            ExprKind::Call { callee, args } => {
                let c = self.expr(callee);
                let docs = args
                    .iter()
                    .map(|a| match &a.label {
                        Some(l) => concat(vec![text(format!("{}: ", l.text)), self.expr(&a.value)]),
                        None => self.expr(&a.value),
                    })
                    .collect();
                concat(vec![c, comma_list(docs, "(", ")")])
            }
            ExprKind::Field { expr, name } => {
                concat(vec![self.expr(expr), text(format!(".{}", name.text))])
            }
            ExprKind::Try(inner) => concat(vec![self.expr(inner), text("?")]),
            ExprKind::If { cond, then, els } => {
                let mut parts = vec![text("if "), self.expr(cond), text(" "), self.block(then)];
                match els {
                    Some(Else::Block(b)) => {
                        parts.push(text(" else "));
                        parts.push(self.block(b));
                    }
                    Some(Else::If(nested)) => {
                        parts.push(text(" else "));
                        parts.push(self.expr(nested));
                    }
                    None => {}
                }
                concat(parts)
            }
            ExprKind::Match { scrutinee, arms } => {
                let head = concat(vec![text("match "), self.expr(scrutinee)]);
                let mut body = Vec::new();
                for arm in arms {
                    body.push(Doc::HardLine);
                    self.leading(arm.span.start, &mut body, false);
                    body.push(concat(vec![
                        pattern_doc(&arm.pattern),
                        text(" => "),
                        self.expr(&arm.body),
                        text(","),
                    ]));
                    self.trailing(arm.span.end, &mut body);
                }
                self.remaining_before(e.span.end, &mut body, !arms.is_empty());
                if body.is_empty() {
                    return concat(vec![head, text(" {}")]);
                }
                concat(vec![
                    head,
                    text(" {"),
                    nest(concat(body)),
                    Doc::HardLine,
                    text("}"),
                ])
            }
            ExprKind::Block(b) => self.block(b),
        }
    }
}

fn collect_chain<'e>(e: &'e Expr, op: BinOp, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary { op: o, lhs, rhs } if *o == op => {
            collect_chain(lhs, op, out);
            out.push(rhs);
        }
        _ => out.push(e),
    }
}

fn needs_group(perms: &[Perm], closing: Doc) -> Doc {
    let mut inner = vec![Doc::Line];
    for (i, p) in perms.iter().enumerate() {
        if i > 0 {
            inner.push(text(","));
            inner.push(Doc::Line);
        }
        inner.push(text(perm_text(p)));
    }
    inner.push(Doc::IfBreak(",", ""));
    group(concat(vec![nest(concat(inner)), closing]))
}

pub fn perm_text(p: &Perm) -> String {
    let mut s = p.kind_text();
    if let Some(arg) = &p.arg {
        s.push('(');
        s.push_str(&quote(&arg.value));
        s.push(')');
    }
    s
}

pub fn type_text(t: &TypeExpr) -> String {
    if t.args.is_empty() {
        t.name.text.clone()
    } else {
        let args: Vec<String> = t.args.iter().map(type_text).collect();
        format!("{}<{}>", t.name.text, args.join(", "))
    }
}

fn type_doc(t: &TypeExpr) -> Doc {
    text(type_text(t))
}

pub fn pattern_text(p: &Pattern) -> String {
    match &p.kind {
        PatternKind::Wildcard => "_".to_string(),
        PatternKind::Bind(n) => n.clone(),
        PatternKind::Int(n) => n.to_string(),
        PatternKind::Str(s) => quote(s),
        PatternKind::Bool(b) => b.to_string(),
        PatternKind::Unit => "()".to_string(),
        PatternKind::Variant { name, args } => {
            if args.is_empty() {
                name.text.clone()
            } else {
                let a: Vec<String> = args.iter().map(pattern_text).collect();
                format!("{}({})", name.text, a.join(", "))
            }
        }
    }
}

fn pattern_doc(p: &Pattern) -> Doc {
    text(pattern_text(p))
}
