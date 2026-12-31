// SPDX-License-Identifier: MPL-2.0
//
// Host variables and claims (ADR-0022 D2, D5, D6): what the checker lets a
// program do with a host value, and what a claim accepts at run time.

use jtv_core::number::Value;
use jtv_core::{format_code, parse_program, Interpreter, JtvError, Program, TypeChecker};
use std::sync::{Arc, Mutex};

const HOST: &str =
    "extern coproc helper { intrinsic ask(): Int; intrinsic ask_about(n: Int): Int; }\n";

fn parse(source: &str) -> Program {
    parse_program(&format!("{HOST}{source}")).unwrap_or_else(|e| panic!("{source}\n{e}"))
}

fn check(source: &str) -> Result<(), JtvError> {
    TypeChecker::new().check_program(&parse(source))
}

fn refusal(source: &str) -> String {
    match check(source) {
        Err(e) => e.to_string(),
        Ok(()) => panic!("accepted:\n{source}"),
    }
}

/// Run with a host that gives `answers` in turn, whatever it is asked.
fn run(program: &Program, answers: &[Value]) -> Result<Interpreter, JtvError> {
    let mut interp = Interpreter::new();
    let calls = Arc::new(Mutex::new(0));
    for name in ["ask", "ask_about"] {
        let (calls, answers) = (Arc::clone(&calls), answers.to_vec());
        interp.register_coproc_impl(name, move |_| {
            let mut n = calls.lock().unwrap();
            *n += 1;
            Ok(answers[(*n - 1) % answers.len()].clone())
        });
    }
    interp.run(program)?;
    Ok(interp)
}

/// The claim as a program, checked. Each run asks it about one offer.
fn claiming(claim: &str) -> Program {
    let source = format!("host h = ask()\nx = claim h as {claim}");
    check(&source).unwrap_or_else(|e| panic!("{source}\n{e}"));
    parse(&source)
}

fn offer(program: &Program, offer: i64) -> Result<Value, JtvError> {
    run(program, &[Value::Int(offer)])?.get_variable("x")
}

fn claim(claim: &str, value: i64) -> Result<Value, JtvError> {
    offer(&claiming(claim), value)
}

fn refused(result: Result<Value, JtvError>) -> String {
    match result {
        Err(JtvError::ClaimRefused(why)) => why,
        other => panic!("expected a refused claim, got {other:?}"),
    }
}

#[test]
fn a_claim_accepts_the_right_answer_and_no_other() {
    for n in -20..=130 {
        let program = claiming(&format!("root of {n}"));
        let roots: Vec<i64> = (-15..=15).filter(|r| offer(&program, *r).is_ok()).collect();
        let right: Vec<i64> = (0..=15)
            .filter(|r| r * r <= n && n < (r + 1) * (r + 1))
            .collect();
        assert_eq!(roots, right, "root of {n}");
        assert_eq!(right.len(), usize::from(n >= 0));
    }
    for v in -30i64..=30 {
        for d in 1..=9 {
            let program = claiming(&format!("part of {v} by {d}"));
            let parts: Vec<i64> = (-31..=31).filter(|q| offer(&program, *q).is_ok()).collect();
            // Rust's `/` drops what is left over, on either side of zero.
            assert_eq!(parts, [v / d], "part of {v} by {d}");
        }
    }
}

#[test]
fn a_claim_is_exact_at_the_limits_of_int() {
    let max_root = 3_037_000_499;
    let root = format!("root of {}", i64::MAX);
    assert!(claim(&root, max_root).is_ok());
    for wrong in [max_root - 1, max_root + 1, i64::MAX, i64::MIN, -1] {
        refused(claim(&root, wrong));
    }
    for v in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX] {
        for d in [1, 2, 3, 1 << 62, i64::MAX] {
            // `i64::MIN` cannot be written as a literal, so it is computed.
            let part = format!("part of {} + -1 by {d}", v as i128 + 1);
            let part = if v == i64::MAX {
                format!("part of {v} by {d}")
            } else {
                part
            };
            assert!(claim(&part, v / d).is_ok(), "{part}");
            for wrong in [v / d - i64::from(v / d > i64::MIN), i64::MAX, i64::MIN] {
                if wrong != v / d {
                    refused(claim(&part, wrong));
                }
            }
        }
    }
    for d in [0, -4, i64::MAX - i64::MAX] {
        refused(claim(&format!("part of 8 by {d}"), 2));
    }
}

#[test]
fn a_refused_claim_says_why() {
    let why = |c: &str, offer| refused(claim(c, offer));
    assert_eq!(
        why("root of 50", 8),
        "8 was offered as the root of 50, but it is too big: 8 times 8 is 64."
    );
    assert_eq!(
        why("root of 50", 6),
        "6 was offered as the root of 50, but it is too small: 7 times 7 is 49, which still \
         fits in 50."
    );
    assert!(why("root of -4", 2).contains("-4 is below zero"));
    assert!(why("root of 49", -7).contains("never below zero"));
    assert_eq!(
        why("part of 11 by 4", 3),
        "3 was offered as 11 cut into 4 parts, but 4 times 3 is 12, which leaves -1 over. What \
         is left over must be 0 or more and less than 4."
    );
    assert!(why("part of 8 by 0", 3).contains("must be 1 or more"));
    // The host may answer with something other than it declares.
    let program = parse("host h = ask()\nx = claim h as root of 9");
    let result = run(&program, &[Value::Float(3.0)]).and_then(|i| i.get_variable("x"));
    assert!(refused(result).contains("must be a whole number"));
}

#[test]
fn jtv_may_not_use_a_host_variable_as_it_stands() {
    for step in [
        "x = h",
        "x = 1 + -h",
        "x = double(h)",
        "x = [h]",
        "if h < 3 { x = 1 }",
        "if x < 3 && !(h == 1) { x = 1 }",
        "while h < 3 { x = 2 }",
        "for i in 0..h { x = i }",
        "for i in h..3 { x = i }",
        "for i in 0..3..h { x = i }",
        "return h",
        "reverse { x += h }",
        "reversible { x += h } -> t",
        "reversible { if h < 3 { x = 1 } } -> t",
        "x = claim 3 as root of h",
        "x = claim 3 as part of h by 4",
        "x = claim 3 as part of 12 by h",
    ] {
        let why = refusal(&format!(
            "@total fn double(n: Int): Int {{ return n + n }}\nx = 1\nhost h = ask()\n{step}"
        ));
        assert!(why.contains("`h` is the host's"), "{step}: {why}");
    }
}

#[test]
fn a_name_is_jtvs_or_the_hosts_for_good() {
    for source in [
        "h = 1\nhost h = ask()",
        "host h = ask()\nh = 1",
        "x = 1\nif x == 1 { host h = ask() } else { h = 1 }",
        "x = 1\nwhile x < 3 { h = 1\n x = x + 1\n host h = ask() }",
        "host h = ask()\nfor h in 0..3 { print(1) }",
        "host h = ask()\nreverse { h += 1 }",
        "x = 1\nhost h = ask()\nreversible { x += 1 } -> h",
        "x = 1\nhost h = ask()\nh = claim h as root of 9",
        "fn f(h: Int) { host h = ask() }",
        "fn f() { h = 1\n host h = ask() }",
    ] {
        let why = refusal(source);
        assert!(why.contains("is the host's, because"), "{source}: {why}");
    }
    // Each function has its own names, and marks the names it uses.
    check("host h = ask()\n@total fn f(h: Int): Int { return h }\nx = f(1)").unwrap();
    check("fn f() { host h = ask() }\nh = 1\nx = h").unwrap();
    // A checker that is given one program after another remembers.
    let mut checker = TypeChecker::new();
    checker
        .check_program(&parse("host h = ask()\ny = 1"))
        .unwrap();
    assert!(checker.check_program(&parse("x = h")).is_err());
    assert!(checker.check_program(&parse("host y = ask()")).is_err());
}

// Inside a function the interpreter reverses on a copy of the top-level
// variables and writes them all into the function (ADR-0017 D3).
#[test]
fn reversing_in_a_function_does_not_bring_in_a_host_value() {
    for body in [
        "reverse { }",
        "reversible { }",
        "y = 1\n reverse { y += h }",
        "if h == 0 { reverse { } }",
        "n = 0\n while n < 2 { n = n + 1\n reverse { } }",
    ] {
        let f = format!(
            "@total fn f(h: Int): Int {{\n {body}\n if h == 1 {{ return 1 }}\n return 2 }}"
        );
        let why = refusal(&format!("host h = ask()\n{f}\nx = f(0)"));
        assert!(why.contains("rename one of them"), "{body}: {why}");
        // The same when the host variable comes in a later program.
        let mut checker = TypeChecker::new();
        if checker.check_program(&parse(&f)).is_ok() {
            assert!(
                checker.check_program(&parse("host h = ask()")).is_err(),
                "{body}"
            );
        }
        // Another name is no trouble.
        let renamed = check(&format!("host g = ask()\n{f}")).map_err(|e| e.to_string());
        assert_eq!(renamed, check(&f).map_err(|e| e.to_string()), "{body}");
    }
}

// A function of a module must not be checked as JtV's and run as the host's.
#[test]
fn a_module_function_does_not_stand_in_for_the_host() {
    let module = "module M { @total fn ask(): Int { return 5 } }";
    for call in ["ask()", "M.ask()"] {
        let source = format!("{module}\nx = {call}");
        if check(&source).is_ok() {
            let end = run(&parse(&source), &[Value::Int(9)]).unwrap();
            assert_eq!(end.get_variable("x").unwrap(), Value::Int(5), "{source}");
        }
    }
}

#[test]
fn only_a_host_line_asks_the_host() {
    for step in [
        "x = ask()",
        "x = 1 + ask()",
        "print(ask())",
        "if ask() == 1 { x = 1 }",
        "x = claim ask() as root of 9",
    ] {
        let why = refusal(step);
        assert!(why.contains("`ask` asks the host"), "{step}: {why}");
    }
    assert!(check("host h = ask(1)").is_err());
    assert!(check("host h = ask_about(\"n\")").is_err());
    assert!(check("host h = nobody()").is_err());
    let purity = jtv_core::PurityChecker::new()
        .check_program(&parse("@pure fn f(): Int { host h = ask()\n return 1 }"));
    assert!(purity.is_err(), "asking the host is not pure");
}

#[test]
fn a_host_variable_may_be_kept_passed_on_and_printed() {
    let source = "n = 50\nhost h = ask_about(n)\nhost k = h + 1\nhost k = ask_about(k)\n\
                  print(h, k)\nr = claim h as root of n\nx = r + r";
    check(source).unwrap();
    let end = run(&parse(source), &[Value::Int(7), Value::Int(9)]).unwrap();
    assert_eq!(end.get_variable("x").unwrap(), Value::Int(14));
}

#[test]
fn claims_are_about_whole_numbers() {
    for source in [
        "host h = 1.5\nx = claim h as root of 9",
        "host h = ask()\nx = claim h as root of 9.0",
        "host h = ask()\nx = claim h as part of 9 by \"3\"",
    ] {
        assert!(refusal(source).contains("whole numbers"), "{source}");
    }
}

#[test]
fn root_part_of_and_by_are_still_names() {
    let source = "root = 9\npart = 3\nof = 12\nby = 4\n\
                  x = claim part as root of root\ny = claim part as part of of by by";
    check(source).unwrap();
    let end = run(&parse(source), &[Value::Int(0)]).unwrap();
    assert_eq!(end.get_variable("x").unwrap(), Value::Int(3));
    assert_eq!(end.get_variable("y").unwrap(), Value::Int(3));
}

#[test]
fn formatting_keeps_the_program() {
    let source = "n = 50\nhost h = n\nr = claim h as root of n + 1\n\
         q = claim h + 1 as part of -n by 4\n";
    let program = parse_program(source).unwrap();
    let formatted = format_code(source).unwrap();
    assert_eq!(parse_program(&formatted).unwrap(), program, "{formatted}");
}

// The trial of ADR-0022 section 7, on the language itself: every program of
// three of these steps is run with hosts that give different answers. If the
// checker admits it, every run that finishes must end with the same `total`
// and `x`. There is no `cross` yet, so no program needs a receipt.

const STEPS: [&str; 19] = [
    "total = total + h",
    "total = total + x",
    "x = h",
    "x = claim h as part of total by 4",
    "x = claim h as root of 625",
    "host h = ask()",
    "host h = total",
    "h = total",
    "x = 5",
    "x = ask()",
    "if h < 3 { x = 1 }",
    "if x < 3 { total = total + 1 }",
    "reversible keeping x { total += x } -> t\nreverse t",
    "reversible keeping h { total += h } -> t\nreverse t",
    "n = 0\nwhile n < 2 { total = total + x\n n = n + 1 }",
    "if h < 3 { host h = 1 }",
    "for i in 0..30..h { total = total + 1 }",
    "x = kept(x)",
    "x = lost(x)",
];

const FUNCTIONS: &str = "@total fn kept(v: Int): Int { return v + 1 }\n";

/// Reverses inside a function whose parameter has the host variable's name.
const LOST: &str =
    "@total fn lost(h: Int): Int { reverse { }\n if h < 3 { return 1 }\n return 2 }\n";

/// 25 is the right answer to both claims, until `total` changes.
const HOSTS: [[i64; 2]; 5] = [[25, 25], [25, 2], [2, 25], [7, 7], [26, 1]];

#[test]
fn an_admitted_program_cannot_be_swayed_by_the_host() {
    let (mut admitted, mut swayed, mut compared) = (0, 0, 0);
    let n = STEPS.len();
    for i in 0..n * n * n {
        let steps = [STEPS[i / (n * n)], STEPS[i / n % n], STEPS[i % n]].join("\n");
        let lost = if steps.contains("lost(") { LOST } else { "" };
        let source =
            format!("purse 64 bits\n{FUNCTIONS}{lost}total = 100\nx = 1\nhost h = ask()\n{steps}");
        let program = parse(&source);
        let mut ends = Vec::new();
        for host in HOSTS {
            match run(&program, &host.map(Value::Int)) {
                Ok(end) => ends.push(["total", "x"].map(|v| end.get_variable(v).unwrap())),
                Err(JtvError::ClaimRefused(_)) => {}
                Err(other) => panic!("{source}\n{other}"),
            }
        }
        let differs = ends.windows(2).any(|w| w[0] != w[1]);
        swayed += usize::from(differs);
        if TypeChecker::new().check_program(&program).is_ok() {
            assert!(
                !differs,
                "admitted, but the host changes the result:\n{source}"
            );
            admitted += 1;
            compared += usize::from(ends.len() > 1);
        }
    }
    assert_eq!(
        (n * n * n, swayed, admitted, compared),
        (6859, 2933, 1000, 936)
    );
}
