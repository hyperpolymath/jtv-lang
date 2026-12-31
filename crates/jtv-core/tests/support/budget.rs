// SPDX-License-Identifier: MPL-2.0
//
// Receipt budgets (ADR-0023) for tests about something else.

use jtv_core::ast::{ControlExpr, ControlStmt, Program, ReversibleBlockStmt, TopLevel};
use jtv_core::{parser::parse_program, JtvError, TypeChecker};
use std::cell::RefCell;
use std::collections::HashMap;

/// Parses `src` and adds the `keeping`, `@keeps` and `purse` that the checker
/// asks for, and nothing else, by doing what its messages say. So a test that
/// uses this also shows that the messages say enough. A program that is refused
/// for another reason comes back as far as it got.
// Not every test that includes this file uses both functions.
#[allow(dead_code)]
pub fn stated(src: &str) -> Program {
    fill(parse_program(src).unwrap_or_else(|e| panic!("does not parse: {e}\n{src}")))
}

/// `stated`, for a program that is parsed already.
pub fn fill(mut program: Program) -> Program {
    while let Some(text) = budget_error(&program) {
        // What the message says to write, between the backticks after "Write".
        let write = text.split("Write `").nth(1);
        let Some(write) = write.and_then(|s| s.split('`').next()) else {
            break;
        };
        if let Some(bits) = write.strip_prefix("purse ") {
            let bits = bits.split(' ').next().and_then(|n| n.parse().ok());
            let has_one = matches!(program.statements.first(), Some(TopLevel::Purse(_)));
            assert!(!has_one, "asks for a second purse: {text}");
            let purse = TopLevel::Purse(bits.expect("a number of bits"));
            program.statements.insert(0, purse);
        } else if let Some(bits) = write.strip_prefix("@keeps(") {
            let bits = bits.strip_suffix(')').and_then(|n| n.parse().ok());
            let name = text.split('`').nth(1).expect("the function's name");
            for item in &mut program.statements {
                match item {
                    TopLevel::Function(f) if f.name == name => {
                        assert_eq!(f.keeps, None, "asks twice: {text}");
                        f.keeps = bits;
                    }
                    _ => {}
                }
            }
        } else {
            name_receipt(&mut program, write);
        }
    }
    program
}

fn budget_error(program: &Program) -> Option<String> {
    match TypeChecker::new().check_program(program) {
        Err(JtvError::Budget(text)) => Some(text),
        _ => None,
    }
}

/// Gives the block the message is about its names. That is the first block
/// which stores what is named: the checker is content with those before it.
fn name_receipt(program: &mut Program, write: &str) {
    let names = clause(write);
    for n in 0.. {
        let old = set_names(program, n, names.clone());
        let refused = budget_error(program).is_some_and(|e| e.contains("does not store it"));
        if old.is_empty() && !refused {
            return;
        }
        set_names(program, n, old);
    }
}

/// The names in `reversible keeping a, b {`. Remembered, because parsing is slow
/// and some tests check many programs.
fn clause(write: &str) -> Vec<ControlExpr> {
    thread_local! {
        static SEEN: RefCell<HashMap<String, Vec<ControlExpr>>> = RefCell::default();
    }
    if let Some(names) = SEEN.with_borrow(|seen| seen.get(write).cloned()) {
        return names;
    }
    let mut block = parse_program(&format!("{write} }}"))
        .expect("a clause")
        .statements;
    let names = match block.pop() {
        Some(TopLevel::Control(ControlStmt::ReversibleBlock(block))) => block.keeping,
        other => panic!("not a block: {other:?}"),
    };
    SEEN.with_borrow_mut(|seen| seen.insert(write.to_string(), names.clone()));
    names
}

/// Gives the `n`th reversible block these names, and returns those it had.
fn set_names(program: &mut Program, n: usize, names: Vec<ControlExpr>) -> Vec<ControlExpr> {
    let mut found = Vec::new();
    for item in &mut program.statements {
        match item {
            TopLevel::Function(f) => blocks(&mut f.body, &mut found),
            TopLevel::Control(stmt) => blocks(std::slice::from_mut(stmt), &mut found),
            _ => {}
        }
    }
    let block = found
        .into_iter()
        .nth(n)
        .expect("a block that stores what is named");
    std::mem::replace(&mut block.keeping, names)
}

/// The reversible blocks in `stmts`, in the order they are written.
fn blocks<'a>(stmts: &'a mut [ControlStmt], out: &mut Vec<&'a mut ReversibleBlockStmt>) {
    for stmt in stmts {
        match stmt {
            ControlStmt::ReversibleBlock(block) => out.push(block),
            ControlStmt::If(i) => {
                blocks(&mut i.then_branch, out);
                blocks(i.else_branch.as_deref_mut().unwrap_or(&mut []), out);
            }
            ControlStmt::While(w) => blocks(&mut w.body, out),
            ControlStmt::For(f) => blocks(&mut f.body, out),
            ControlStmt::Block(body) => blocks(body, out),
            _ => {}
        }
    }
}
