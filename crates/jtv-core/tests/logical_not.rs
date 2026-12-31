// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 JtV Contributors
//
// `!` in a condition negates it. The parser once dropped it, so `if !a` ran as
// `if a`.

use jtv_core::{parse_program, Interpreter};

/// Run `source` and return `r`.
fn run(source: &str) -> String {
    let program = parse_program(source).expect("should parse");
    let mut interpreter = Interpreter::new();
    interpreter.run(&program).expect("should run");
    interpreter.get_variable("r").expect("r is set").to_string()
}

#[test]
fn not_negates_a_condition() {
    // With a = 1 and z = 0.
    for (condition, holds) in [
        ("a", true),
        ("!a", false),
        ("!z", true),
        ("! z", true),
        ("!!a", true),
        ("!(a == 1)", false),
        ("!(a == 2)", true),
        // `!` takes the whole comparison after it, as the spec has it.
        ("!a == 2", true),
        // `!` binds tighter than `&&` and `||`.
        ("!z && a", true),
        ("!a || a", true),
        ("a && !z", true),
        ("a && !a", false),
        ("!(z && a)", true),
        ("!(a || z)", false),
    ] {
        let source = format!("a = 1 z = 0 if {condition} {{ r = 1 }} else {{ r = 0 }}");
        assert_eq!(run(&source) == "1", holds, "{condition}");
    }
}

#[test]
fn not_negates_a_loop_condition() {
    assert_eq!(run("r = 0 while !(r == 3) { r = r + 1 }"), "3");
}

#[test]
fn not_negates_an_assigned_condition() {
    assert_eq!(run("a = 1 r = !(a == 1)"), "false");
    assert_eq!(run("a = 1 r = !(a == 2)"), "true");
}
