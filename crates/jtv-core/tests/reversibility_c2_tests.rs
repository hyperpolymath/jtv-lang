// SPDX-License-Identifier: MPL-2.0
//
// C2 reversibility tests: reversible { } -> tok / reverse tok / abandon tok
//
// C2-1 — reverse tok restores state (CNO pattern)
// C2-2 — abandon tok commits forward state
// C2-3 — double-consume via reverse errors (linearity)
// C2-4 — reverse after abandon errors (linearity)
// C2-5 — multiple ops in reversible block: all undone by reverse tok

use jtv_core::{number::Value, parser::parse_program, Interpreter, TypeChecker};

#[path = "support/budget.rs"]
mod budget;

fn get_var(interp: &Interpreter, name: &str) -> Option<Value> {
    interp
        .get_variables()
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
}

// C2-1: reversible block binds a token; reverse tok restores state
#[test]
fn c2_1_reverse_token_restores_state() {
    let src = r#"
x = 10
reversible { x += 5 } -> tok
reverse tok
"#;
    let prog = parse_program(src).expect("should parse");
    let mut interp = Interpreter::new();
    interp.run(&prog).expect("should run");
    // forward: x=15; reverse tok: x=10 restored
    assert_eq!(get_var(&interp, "x"), Some(Value::Int(10)));
}

// C2-2: abandon tok commits the forward state; token is consumed
#[test]
fn c2_2_abandon_commits_forward_state() {
    let src = r#"
x = 10
reversible { x += 5 } -> tok
abandon tok
"#;
    let prog = parse_program(src).expect("should parse");
    let mut interp = Interpreter::new();
    interp.run(&prog).expect("should run");
    // abandon keeps x=15
    assert_eq!(get_var(&interp, "x"), Some(Value::Int(15)));
}

// C2-3: token is linear — double-consume via reverse errors
#[test]
fn c2_3_token_linearity_reverse_twice_errors() {
    let src = r#"
x = 0
reversible { x += 1 } -> tok
reverse tok
reverse tok
"#;
    let prog = parse_program(src).expect("should parse");
    let mut interp = Interpreter::new();
    let result = interp.run(&prog);
    assert!(
        result.is_err(),
        "Expected error on double-consume of reversal token"
    );
}

// C2-4: token is linear — reverse after abandon errors
#[test]
fn c2_4_token_linearity_abandon_then_reverse_errors() {
    let src = r#"
x = 0
reversible { x += 1 } -> tok
abandon tok
reverse tok
"#;
    let prog = parse_program(src).expect("should parse");
    let mut interp = Interpreter::new();
    let result = interp.run(&prog);
    assert!(
        result.is_err(),
        "Expected error consuming already-abandoned token"
    );
}

// C2-5: multiple ops in reversible block — all undone by reverse tok
#[test]
fn c2_5_multiple_ops_fully_undone() {
    let src = r#"
x = 100
y = 0
reversible { x += 10 y += 3 x += 2 } -> tok
reverse tok
"#;
    let prog = parse_program(src).expect("should parse");
    let mut interp = Interpreter::new();
    interp.run(&prog).expect("should run");
    // x should be back to 100, y back to 0
    assert_eq!(get_var(&interp, "x"), Some(Value::Int(100)));
    assert_eq!(get_var(&interp, "y"), Some(Value::Int(0)));
}

// Independent lossy updates must restore the saved value, not subtract the RHS.
#[test]
fn token_lossy_carriers_restore_exactly() {
    for (setup, expected) in [
        ("x = 0.1\ny = 0.2", Value::Float(0.1)),
        (
            "x = 0.1+0.1i\ny = 0.2+0.2i",
            Value::Complex(num_complex::Complex64::new(0.1, 0.1)),
        ),
        ("x = #a\ny = #b", Value::Symbolic("a".into())),
        // Promotion must also restore the target's original type and value.
        (
            "x = 9007199254740993\ny = 0.2",
            Value::Int(9007199254740993),
        ),
    ] {
        for op in ["+=", "-="] {
            let src = format!("{setup}\nreversible {{ x {op} y }} -> tok\nreverse tok");
            let prog = parse_program(&src).expect("should parse");
            let mut interp = Interpreter::new();
            interp.run(&prog).expect("should run");
            let restored = get_var(&interp, "x").unwrap();
            match (&restored, &expected) {
                (Value::Float(a), Value::Float(b)) => assert_eq!(a.to_bits(), b.to_bits()),
                (Value::Complex(a), Value::Complex(b)) => {
                    assert_eq!(a.re.to_bits(), b.re.to_bits());
                    assert_eq!(a.im.to_bits(), b.im.to_bits());
                }
                _ => assert_eq!(restored, expected),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// `if` inside reversible blocks (holes H20-H22, audit findings F1-F3)
// ---------------------------------------------------------------------------

fn check(src: &str) -> jtv_core::error::Result<()> {
    let prog = parse_program(src).expect("should parse");
    TypeChecker::new().check_program(&prog)
}

fn run(src: &str) -> (Interpreter, jtv_core::error::Result<()>) {
    let prog = parse_program(src).expect("should parse");
    let mut interp = Interpreter::new();
    let result = interp.run(&prog);
    (interp, result)
}

#[test]
fn reverse_token_undoes_branch_assignments() {
    // The budget (ADR-0023) is not what this is about.
    use budget::stated;
    for (what, src) in [
        (
            "self-reference in the then branch",
            "x = 5\ny = 8\nreversible {\n  if x == 5 {\n    x = x + 1\n  }\n} -> tok\nreverse tok\n",
        ),
        (
            "overwrite that makes the condition false",
            "x = 5\ny = 8\nreversible {\n  if x == 5 {\n    x = 7\n  }\n} -> tok\nreverse tok\n",
        ),
        (
            "else branch",
            "x = 5\ny = 8\nreversible {\n  if x == 0 {\n    x = 1\n  } else {\n    y = x\n  }\n} -> tok\nreverse tok\n",
        ),
        (
            "several assignments between direct steps",
            "x = 5\ny = 8\nreversible {\n  x += 3\n  if x > 0 {\n    y = x\n    x = y + y\n    y = 0\n  }\n  x -= 4\n} -> tok\nreverse tok\n",
        ),
    ] {
        TypeChecker::new().check_program(&stated(src)).unwrap_or_else(|e| panic!("{what}: does not check: {e}"));
        let (interp, result) = run(src);
        result.unwrap_or_else(|e| panic!("{what}: does not run: {e}"));
        assert_eq!(get_var(&interp, "x"), Some(Value::Int(5)), "{what}: x");
        assert_eq!(get_var(&interp, "y"), Some(Value::Int(8)), "{what}: y");
    }
}

#[test]
fn a_branch_may_not_introduce_a_variable_under_a_token() {
    // There is no old value to go back to, so the block is refused.
    let src = "x = 1\nreversible {\n  if x == 1 {\n    fresh = 2\n  }\n} -> tok\n";
    assert!(check(src).is_err());
    assert!(run(src).1.is_err());
}

#[test]
fn reverse_without_a_token_refuses_an_if() {
    for src in [
        "x = 1\nreverse {\n  if x == 1 {\n    x = x + 1\n  }\n}\n",
        "x = 1\nreverse {\n  x += 1\n  if x == 1 {\n    reverse {\n      x += 1\n    }\n  }\n}\n",
    ] {
        assert!(check(src).is_err(), "checked:\n{src}");
        // A host that runs without checking gets an error, not a silent skip.
        let (interp, result) = run(src);
        assert!(result.is_err(), "ran:\n{src}");
        assert_eq!(get_var(&interp, "x"), Some(Value::Int(1)));
    }
}

#[test]
fn a_branch_may_not_change_a_type_the_reversal_restores() {
    // `reverse tok` brings the old Float back, so grading the last step as
    // Int += Int would be wrong.
    assert!(check(
        "x = 1\ny = 0.5\nreversible {\n  if x == 1 {\n    y = 2\n  }\n} -> tok\nreverse tok\nreverse {\n  y += 1\n}\n"
    )
    .is_err());
    // The same through a later assignment outside the block.
    assert!(check(
        "x = 1\ny = 0.5\nreversible {\n  if x == 1 {\n    y = 1.5\n  }\n} -> tok\ny = 2\nreverse tok\nreverse {\n  y += 1\n}\n"
    )
    .is_err());
}
