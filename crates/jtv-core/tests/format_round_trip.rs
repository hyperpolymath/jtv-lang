// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 JtV Contributors
//
// Formatting must not change a program: the output of the formatter and of the
// pretty-printer parses back to the AST that was printed.
//
// `ControlExpr::Not` is left out of the generated programs, because the parser
// drops `!` and never builds it. Its printing is tested on its own below.

use jtv_core::ast::*;
use jtv_core::formatter::{format_code, formatting_loss, FormatConfig, Formatter};
use jtv_core::parser::parse_program;
use jtv_core::pretty::{pretty_print, PrettyPrinter};
use proptest::prelude::*;
use std::path::Path;

/// Every way of printing a program.
fn printings(program: &Program) -> [String; 3] {
    let tight = FormatConfig {
        spaces_around_operators: false,
        ..Default::default()
    };
    [
        Formatter::new().format_program(program),
        Formatter::with_config(tight).format_program(program),
        pretty_print(program),
    ]
}

fn check(program: &Program) -> Result<(), String> {
    for text in printings(program) {
        let again = parse_program(&text).map_err(|e| format!("{e}\nPrinted:\n{text}"))?;
        if again != *program {
            return Err(format!("AST changed. Printed:\n{text}\nRead: {again:?}"));
        }
    }
    Ok(())
}

// ===== Generated programs =====

fn name() -> impl Strategy<Value = String> {
    "[a-z]{1,3}_"
}

fn number() -> impl Strategy<Value = Number> {
    let float = || {
        prop_oneof![
            -1e6f64..1e6,
            Just(0.0),
            Just(3.0),
            Just(1e300),
            Just(1e-300),
            Just(f64::INFINITY),
            Just(f64::NEG_INFINITY),
        ]
    };
    prop_oneof![
        any::<i64>().prop_map(Number::Int),
        (-9i64..10).prop_map(Number::Int),
        float().prop_map(Number::Float),
        (any::<i64>(), 1..i64::MAX).prop_map(|(n, d)| Number::Rational(n, d)),
        (float(), float()).prop_map(|(re, im)| Number::Complex(re, im)),
        "0x[0-9a-fA-F]{1,4}".prop_map(Number::Hex),
        "0b[01]{1,4}".prop_map(Number::Binary),
        name().prop_map(Number::Symbolic),
    ]
}

fn data() -> impl Strategy<Value = DataExpr> {
    let leaf = prop_oneof![
        number().prop_map(DataExpr::Number),
        name().prop_map(DataExpr::Identifier),
        r#"([a-z /*{}]|\\n|\\"|\\\\){0,5}"#.prop_map(DataExpr::StringLit),
    ];
    leaf.prop_recursive(4, 24, 3, |inner| {
        prop_oneof![
            3 => (inner.clone(), inner.clone()).prop_map(|(a, b)| DataExpr::add(a, b)),
            2 => inner.clone().prop_map(DataExpr::negate),
            1 => prop::collection::vec(inner.clone(), 0..3).prop_map(DataExpr::List),
            1 => prop::collection::vec(inner.clone(), 2..4).prop_map(DataExpr::Tuple),
            1 => (
                prop::option::of(prop::collection::vec(name(), 1..3)),
                name(),
                prop::collection::vec(inner, 0..3),
            )
                .prop_map(|(module, name, args)| {
                    DataExpr::FunctionCall(FunctionCall { module, name, args })
                }),
        ]
    })
}

fn comparison() -> impl Strategy<Value = ControlExpr> {
    let op = prop_oneof![
        Just(Comparator::Eq),
        Just(Comparator::Ne),
        Just(Comparator::Lt),
        Just(Comparator::Le),
        Just(Comparator::Gt),
        Just(Comparator::Ge),
    ];
    (data(), op, data()).prop_map(|(a, op, b)| ControlExpr::Comparison(a.into(), op, b.into()))
}

fn condition() -> impl Strategy<Value = ControlExpr> {
    let leaf = prop_oneof![data().prop_map(ControlExpr::Data), comparison()];
    leaf.prop_recursive(3, 8, 2, |inner| {
        let op = prop_oneof![Just(LogicalOp::And), Just(LogicalOp::Or)];
        (inner.clone(), op, inner)
            .prop_map(|(a, op, b)| ControlExpr::Logical(a.into(), op, b.into()))
    })
}

fn value() -> impl Strategy<Value = Expr> {
    prop_oneof![
        data().prop_map(Expr::Data),
        // Plain data in a value always parses as `Expr::Data`.
        condition()
            .prop_filter("data", |c| !matches!(c, ControlExpr::Data(_)))
            .prop_map(Expr::Control),
    ]
}

fn statement() -> impl Strategy<Value = ControlStmt> {
    let reversible = prop_oneof![
        (name(), data()).prop_map(|(t, e)| ReversibleStmt::AddAssign(t, e)),
        (name(), data()).prop_map(|(t, e)| ReversibleStmt::SubAssign(t, e)),
    ];
    let claim = prop_oneof![
        data().prop_map(|of| Claim::Root { of }),
        (data(), data()).prop_map(|(of, by)| Claim::Part { of, by }),
    ];
    let leaf = prop_oneof![
        4 => (name(), value())
            .prop_map(|(target, value)| ControlStmt::Assignment(Assignment { target, value })),
        1 => data().prop_map(|e| ControlStmt::Return(Some(e))),
        1 => prop::collection::vec(data(), 1..3).prop_map(ControlStmt::Print),
        1 => prop::collection::vec(reversible, 0..3)
            .prop_map(|body| ControlStmt::ReverseBlock(ReverseBlock { body })),
        1 => (name(), data())
            .prop_map(|(target, value)| ControlStmt::Host(HostStmt { target, value })),
        1 => (name(), data(), claim).prop_map(|(target, offer, claim)| {
            ControlStmt::Claim(ClaimStmt { target, offer, claim })
        }),
    ];
    leaf.prop_recursive(2, 6, 2, |inner| {
        let body = || prop::collection::vec(inner.clone(), 0..3);
        prop_oneof![
            (condition(), body(), prop::option::of(body())).prop_map(
                |(condition, then_branch, else_branch)| {
                    ControlStmt::If(IfStmt {
                        condition,
                        then_branch,
                        else_branch,
                    })
                }
            ),
            (condition(), body())
                .prop_map(|(condition, body)| ControlStmt::While(WhileStmt { condition, body })),
            (name(), data(), data(), prop::option::of(data()), body()).prop_map(
                |(variable, start, end, step, body)| {
                    ControlStmt::For(ForStmt {
                        variable,
                        range: RangeExpr {
                            start: start.into(),
                            end: end.into(),
                            step: step.map(Into::into),
                        },
                        body,
                    })
                }
            ),
            body().prop_map(ControlStmt::Block),
        ]
    })
}

fn program() -> impl Strategy<Value = Program> {
    let import = (
        prop::collection::vec(name(), 1..4),
        prop::option::of(name()),
    )
        .prop_map(|(path, alias)| TopLevel::Import(ImportStmt { path, alias }));
    let item = prop_oneof![1 => import, 3 => statement().prop_map(TopLevel::Control)];
    prop::collection::vec(item, 0..4).prop_map(|statements| Program { statements })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn printing_keeps_the_ast(program in program()) {
        if let Err(why) = check(&program) {
            prop_assert!(false, "{why}");
        }
    }
}

// ===== Written programs =====

#[test]
fn formatter_output_is_exact() {
    for (source, expected) in [
        ("x = Math.Sub.add(1, 2)", "x = Math.Sub.add(1, 2)\n"),
        ("import a.b.c as d", "import a.b.c as d\n"),
        ("x = -(a + b)", "x = -(a + b)\n"),
        ("x = a + (b + c)", "x = a + (b + c)\n"),
        ("x = (a + b) + c", "x = a + b + c\n"),
        ("x = (a == b)", "x = (a == b)\n"),
        ("x = 3+-4i", "x = 3+-4i\n"),
        (
            "if (a == 1 || b == 1) && c == 1 {}",
            "if (a == 1 || b == 1) && c == 1 {\n}\n",
        ),
        (
            "if (a == 1 && b == 1) || c == 1 {}",
            "if a == 1 && b == 1 || c == 1 {\n}\n",
        ),
    ] {
        assert_eq!(format_code(source).unwrap(), expected);
    }
}

#[test]
fn not_groups_its_operand() {
    let source = "if a == 1 || b == 1 {}";
    let program = parse_program(source).unwrap();
    let TopLevel::Control(ControlStmt::If(if_stmt)) = &program.statements[0] else {
        panic!("expected an if");
    };
    let not = ControlExpr::Not(if_stmt.condition.clone().into());
    assert_eq!(
        PrettyPrinter::new().print_control_expr(&not),
        "!(a == 1 || b == 1)"
    );
}

/// Every program in the repository that parses keeps its AST.
#[test]
fn repository_programs_keep_their_ast() {
    fn visit(dir: &Path, checked: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, checked);
            } else if path.extension().is_some_and(|e| e == "jtv") {
                // Some of the corpus is invalid on purpose.
                let source = std::fs::read_to_string(&path).unwrap();
                if let Ok(program) = parse_program(&source) {
                    check(&program).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
                    *checked += 1;
                }
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut checked = 0;
    for dir in ["conformance/valid", "examples", "crates/jtv-core/stdlib"] {
        visit(&root.join(dir), &mut checked);
    }
    assert!(checked > 30, "only {checked} programs were checked");
}

#[test]
fn loss_is_reported() {
    for lossy in [
        "// c\nx = 1",
        "x = /* c */ 1",
        r#"x = "a\"" // c"#,
        "if !a { x = 1 }",
        "if a == 1 && !(b == 1) { x = 1 }",
        "x = !(a == b)",
    ] {
        assert!(formatting_loss(lossy).is_some(), "{lossy}");
    }
    for safe in [
        "x = 1/2",
        r#"x = "// /* c */""#,
        r#"x = "a\\" y = "// b""#,
        "if a != b { x = 1 }",
    ] {
        assert_eq!(formatting_loss(safe), None, "{safe}");
    }
}
