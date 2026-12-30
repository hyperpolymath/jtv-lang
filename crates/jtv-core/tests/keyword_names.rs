// SPDX-License-Identifier: MPL-2.0
//
// A keyword is a whole word. Names that merely begin with one are ordinary
// names, and a keyword runs into nothing that follows it.

use jtv_core::number::Value;
use jtv_core::{parse_program, Interpreter};

/// The words of the `keyword` rule, read from the grammar so none is missed.
fn keywords() -> Vec<&'static str> {
    let grammar = include_str!("../src/grammar.pest");
    let rule = grammar.split("\nkeyword = @{").nth(1).unwrap();
    let words = rule.split("~ !(").next().unwrap();
    words.split('"').skip(1).step_by(2).collect()
}

fn run(source: &str, name: &str) -> Value {
    let program = parse_program(source).unwrap_or_else(|e| panic!("{source}\n{e}"));
    let mut interp = Interpreter::new();
    interp
        .run(&program)
        .unwrap_or_else(|e| panic!("{source}\n{e}"));
    interp.get_variable(name).unwrap()
}

#[test]
fn a_name_may_begin_with_a_keyword() {
    assert_eq!(keywords().len(), 34);
    for word in keywords() {
        for name in [format!("{word}x"), format!("{word}_1"), format!("{word}2")] {
            // As a variable, parameter, loop variable, function, block target
            // and token, and at the start of a line after every kind of line
            // that could swallow it.
            let source = format!(
                "fn {name}({name}: Int): Int {{ return {name} + 1 }}
                 {name} = 1
                 if {name} == 1 {{ {name} = {name}({name}) }}
                 {name} = {name} + 1
                 while {name} < 5 {{ {name} = {name} + 1 }}
                 reversible {{ {name} += 2 }} -> {name}_t
                 reverse {name}_t
                 for i{name} in 0..2 {{ {name} = {name} + 1 }}
                 {name} = {name} + 1"
            );
            assert_eq!(run(&source, &name), Value::Int(8), "{source}");
        }
    }
}

#[test]
fn a_keyword_is_still_not_a_name() {
    for word in keywords() {
        assert!(parse_program(&format!("{word} = 1")).is_err(), "{word}");
        assert!(parse_program(&format!("x = {word}")).is_err(), "{word}");
    }
}

#[test]
fn a_keyword_does_not_run_into_the_next_word() {
    for source in [
        "x = 1\nif x == 1 { x = 2 } elsex { x = 3 }",
        "ifx == 1 { x = 2 }",
        "whilex < 1 { x = 2 }",
        "fori in 0..3 { x = i }",
        "for i in0..3 { x = i }",
        "fnf() { return 1 }",
        "fn f(): Int { return1 }",
        "reversible { x += 1 } -> t\nreverset",
        "reversible { x += 1 } -> t\nabandont",
        "modulem { x = 1 }",
        "importm",
    ] {
        assert!(parse_program(source).is_err(), "{source}");
    }
}

#[test]
fn an_import_does_not_take_the_next_line_for_an_alias() {
    let program = parse_program("import foo\nassert = 1").unwrap();
    assert_eq!(program.statements.len(), 2);
}

#[test]
fn a_keyword_may_touch_punctuation() {
    let source = "x = 1\nif(x == 1){x = 2}else{x = 3}\nreversible{x += 1}->t\nreverse t\nprint(x)";
    assert_eq!(run(source, "x"), Value::Int(2));
}
