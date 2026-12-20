use kavach_syntax::ast::*;
use kavach_syntax::format::{format_ast, format_source};
use kavach_syntax::lexer::keyword;
use kavach_syntax::{Span, parse};
use proptest::prelude::*;

fn sp() -> Span {
    Span::default()
}

fn name(text: String) -> Name {
    Name { text, span: sp() }
}

fn ex(kind: ExprKind) -> Expr {
    Expr { kind, span: sp() }
}

fn value_ident() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9_]{0,6}".prop_filter("not a keyword", |s| keyword(s).is_none())
}

fn type_ident() -> impl Strategy<Value = String> {
    "[A-Z][A-Za-z0-9]{0,6}"
}

fn string_lit() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z ./:]{0,12}",
        any::<String>().prop_map(|s| s.chars().take(8).collect()),
        "[\"\\\\\n\t\r]{0,4}",
        "[a-z]{60,120}",
    ]
}

fn type_expr() -> impl Strategy<Value = TypeExpr> {
    let leaf = type_ident().prop_map(|n| TypeExpr {
        name: name(n),
        args: vec![],
        span: sp(),
    });
    leaf.prop_recursive(3, 8, 3, |inner| {
        (type_ident(), prop::collection::vec(inner, 1..3)).prop_map(|(n, args)| TypeExpr {
            name: name(n),
            args,
            span: sp(),
        })
    })
}

fn paren(e: Expr) -> Expr {
    ex(ExprKind::Paren(Box::new(e)))
}

fn as_operand(e: Expr) -> Expr {
    match e.kind {
        ExprKind::Binary { .. } | ExprKind::Unary { .. } => paren(e),
        _ if e.is_block_like() => paren(e),
        _ => e,
    }
}

fn as_postfix_target(e: Expr) -> Expr {
    as_operand(e)
}

fn as_condition(e: Expr) -> Expr {
    if e.is_block_like() { paren(e) } else { e }
}

fn binary(op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
    let lhs = match &lhs.kind {
        ExprKind::Binary { op: o, .. } if *o == op && op.is_associative() => lhs,
        _ => as_operand(lhs),
    };
    ex(ExprKind::Binary {
        op,
        lhs: Box::new(lhs),
        rhs: Box::new(as_operand(rhs)),
    })
}

fn binop() -> impl Strategy<Value = BinOp> {
    prop::sample::select(vec![
        BinOp::Add,
        BinOp::Sub,
        BinOp::Mul,
        BinOp::Div,
        BinOp::Rem,
        BinOp::Concat,
        BinOp::Eq,
        BinOp::Ne,
        BinOp::Lt,
        BinOp::Le,
        BinOp::Gt,
        BinOp::Ge,
        BinOp::And,
        BinOp::Or,
    ])
}

fn pattern() -> impl Strategy<Value = Pattern> {
    let leaf = prop_oneof![
        Just(PatternKind::Wildcard),
        value_ident().prop_map(PatternKind::Bind),
        (0i64..1000).prop_map(PatternKind::Int),
        string_lit().prop_map(PatternKind::Str),
        any::<bool>().prop_map(PatternKind::Bool),
        Just(PatternKind::Unit),
        type_ident().prop_map(|n| PatternKind::Variant {
            name: name(n),
            args: vec![]
        }),
    ]
    .prop_map(|kind| Pattern { kind, span: sp() });
    leaf.prop_recursive(3, 8, 3, |inner| {
        (type_ident(), prop::collection::vec(inner, 1..3)).prop_map(|(n, args)| Pattern {
            kind: PatternKind::Variant {
                name: name(n),
                args,
            },
            span: sp(),
        })
    })
}

fn fix_block(mut stmts: Vec<Stmt>, tail: Option<Expr>) -> Block {
    if tail.is_none()
        && let Some(last) = stmts.last_mut()
        && let StmtKind::Expr { expr, semi } = &mut last.kind
        && expr.is_block_like()
    {
        *semi = true;
    }
    Block {
        stmts,
        tail: tail.map(Box::new),
        span: sp(),
    }
}

fn stmt(e: BoxedStrategy<Expr>, b: BoxedStrategy<Block>) -> impl Strategy<Value = Stmt> {
    let kind = prop_oneof![
        (value_ident(), prop::option::of(type_expr()), e.clone()).prop_map(|(n, ty, value)| {
            StmtKind::Let {
                target: LetTarget::Name(name(n)),
                ty,
                value,
            }
        }),
        e.clone().prop_map(|value| StmtKind::Let {
            target: LetTarget::Discard(sp()),
            ty: None,
            value
        }),
        (value_ident(), prop::option::of(type_expr()), e.clone()).prop_map(|(n, ty, value)| {
            StmtKind::Var {
                name: name(n),
                ty,
                value,
            }
        }),
        (value_ident(), e.clone()).prop_map(|(n, value)| StmtKind::Assign {
            name: name(n),
            value
        }),
        (e.clone(), any::<bool>()).prop_map(|(expr, semi)| {
            let semi = semi || !expr.is_block_like();
            StmtKind::Expr { expr, semi }
        }),
        (e.clone(), b.clone()).prop_map(|(c, body)| StmtKind::While {
            cond: as_condition(c),
            body
        }),
        (value_ident(), e.clone(), b.clone()).prop_map(|(v, it, body)| StmtKind::For {
            var: name(v),
            iter: as_condition(it),
            body
        }),
        e.prop_map(|value| StmtKind::Return { value }),
        Just(StmtKind::Break),
        Just(StmtKind::Continue),
    ];
    kind.prop_map(|kind| Stmt { kind, span: sp() })
}

fn expr() -> BoxedStrategy<Expr> {
    let leaf = prop_oneof![
        (0i64..=i64::MAX).prop_map(ExprKind::Int),
        string_lit().prop_map(ExprKind::Str),
        any::<bool>().prop_map(ExprKind::Bool),
        Just(ExprKind::Unit),
        value_ident().prop_map(ExprKind::Name),
        type_ident().prop_map(ExprKind::TypeName),
    ]
    .prop_map(ex);
    leaf.prop_recursive(4, 48, 4, |inner| {
        let block = (
            prop::collection::vec(
                stmt(inner.clone(), Just(fix_block(vec![], None)).boxed()),
                0..3,
            ),
            prop::option::of(inner.clone()),
        )
            .prop_map(|(s, t)| fix_block(s, t))
            .boxed();
        let arg = (prop::option::of(value_ident()), inner.clone()).prop_map(|(l, v)| Arg {
            label: l.map(name),
            value: v,
        });
        prop_oneof![
            (binop(), inner.clone(), inner.clone()).prop_map(|(op, l, r)| binary(op, l, r)),
            (any::<bool>(), inner.clone()).prop_map(|(neg, e)| ex(ExprKind::Unary {
                op: if neg { UnOp::Neg } else { UnOp::Not },
                expr: Box::new(as_operand(e)),
            })),
            (inner.clone(), prop::collection::vec(arg, 0..4)).prop_map(|(c, args)| ex(
                ExprKind::Call {
                    callee: Box::new(as_postfix_target(c)),
                    args
                }
            )),
            (inner.clone(), value_ident()).prop_map(|(e, f)| ex(ExprKind::Field {
                expr: Box::new(as_postfix_target(e)),
                name: name(f)
            })),
            inner
                .clone()
                .prop_map(|e| ex(ExprKind::Try(Box::new(as_postfix_target(e))))),
            inner.clone().prop_map(paren),
            prop::collection::vec(inner.clone(), 0..4).prop_map(|v| ex(ExprKind::List(v))),
            (
                inner.clone(),
                block.clone(),
                prop::option::of(block.clone())
            )
                .prop_map(|(c, then, els)| ex(ExprKind::If {
                    cond: Box::new(as_condition(c)),
                    then,
                    els: els.map(Else::Block)
                })),
            (inner.clone(), block.clone(), inner.clone(), block.clone()).prop_map(
                |(c1, b1, c2, b2)| {
                    let nested = ex(ExprKind::If {
                        cond: Box::new(as_condition(c2)),
                        then: b2,
                        els: None,
                    });
                    ex(ExprKind::If {
                        cond: Box::new(as_condition(c1)),
                        then: b1,
                        els: Some(Else::If(Box::new(nested))),
                    })
                }
            ),
            (
                inner.clone(),
                prop::collection::vec((pattern(), inner.clone()), 0..4)
            )
                .prop_map(|(s, arms)| ex(ExprKind::Match {
                    scrutinee: Box::new(as_condition(s)),
                    arms: arms
                        .into_iter()
                        .map(|(pattern, body)| Arm {
                            pattern,
                            body,
                            span: sp()
                        })
                        .collect()
                })),
            block.prop_map(|b| ex(ExprKind::Block(b))),
        ]
    })
    .boxed()
}

fn perm() -> impl Strategy<Value = Perm> {
    (
        value_ident(),
        prop::option::of(value_ident()),
        prop::option::of(string_lit()),
    )
        .prop_map(|(k, m, a)| Perm {
            kind: name(k),
            member: m.map(name),
            arg: a.map(|value| StrLit { value, span: sp() }),
            span: sp(),
        })
}

fn item() -> impl Strategy<Value = Item> {
    let e = expr();
    let body = (
        prop::collection::vec(stmt(e.clone(), Just(fix_block(vec![], None)).boxed()), 0..5),
        prop::option::of(e.clone()),
    )
        .prop_map(|(s, t)| fix_block(s, t));
    prop_oneof![
        3 => (
            value_ident(),
            prop::collection::vec((value_ident(), type_expr()), 0..4),
            type_expr(),
            prop::collection::vec(perm(), 0..4),
            body,
        )
            .prop_map(|(n, params, ret, needs, body)| Item::Fn(FnDecl {
                name: name(n),
                params: params
                    .into_iter()
                    .map(|(p, ty)| Param { name: name(p), ty, span: sp() })
                    .collect(),
                ret,
                needs,
                body,
                span: sp(),
            })),
        1 => (type_ident(), prop::collection::vec((value_ident(), type_expr()), 1..4)).prop_map(
            |(n, fields)| Item::Struct(StructDecl {
                name: name(n),
                fields: fields
                    .into_iter()
                    .map(|(f, ty)| Field { name: name(f), ty, span: sp() })
                    .collect(),
                span: sp(),
            })
        ),
        1 => (
            type_ident(),
            prop::collection::vec((type_ident(), prop::collection::vec(type_expr(), 0..3)), 1..4)
        )
            .prop_map(|(n, vs)| Item::Enum(EnumDecl {
                name: name(n),
                variants: vs
                    .into_iter()
                    .map(|(v, fields)| Variant { name: name(v), fields, span: sp() })
                    .collect(),
                span: sp(),
            })),
        1 => (
            type_ident(),
            prop::collection::vec(type_expr(), 0..3),
            type_expr(),
            prop::collection::vec(perm(), 0..3)
        )
            .prop_map(|(n, params, ret, needs)| Item::TypeAlias(TypeAliasDecl {
                name: name(n),
                params,
                ret,
                needs,
                span: sp(),
            })),
        1 => (
            value_ident(),
            type_expr(),
            prop_oneof![
                (0i64..=i64::MAX).prop_map(ExprKind::Int),
                string_lit().prop_map(ExprKind::Str),
                any::<bool>().prop_map(ExprKind::Bool),
                Just(ExprKind::Unit),
            ]
        )
            .prop_map(|(n, ty, k)| Item::Const(ConstDecl {
                name: name(n),
                ty,
                value: ex(k),
                span: sp(),
            })),
    ]
}

fn strip_spans(debug: &str) -> String {
    let mut out = String::with_capacity(debug.len());
    let mut rest = debug;
    while let Some(i) = rest.find("Span {") {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let end = after.find('}').map(|e| e + 1).unwrap_or(after.len());
        out.push_str("Span");
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, .. ProptestConfig::default() })]

    #[test]
    fn print_parse_round_trip(items in prop::collection::vec(item(), 1..4)) {
        let program = Program { items };
        let printed = format_ast(&program);
        let parsed = parse(&printed);
        prop_assert!(
            parsed.diagnostics.is_empty(),
            "printed program does not parse:\n{}\n{:?}",
            printed,
            parsed.diagnostics
        );
        prop_assert_eq!(
            strip_spans(&format!("{:#?}", parsed.program)),
            strip_spans(&format!("{:#?}", program)),
            "AST changed after printing:\n{}",
            printed
        );
        let again = format_source(&printed).ok().unwrap();
        prop_assert_eq!(&again, &printed);
    }
}
