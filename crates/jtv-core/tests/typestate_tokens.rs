// SPDX-License-Identifier: MPL-2.0
//
// Typestate reversal tokens (ADR-0020) in the shipped checker.
//
// The rules are proved for a model in `theory/agda/src/Jtv/Typestate.agda`. No
// proof relates the checker to that model, so these tests do two things. The
// first ones pin each rule, with a program the checker used to accept wrongly
// where there is one. The last one generates programs and compares every
// program the checker accepts with what the interpreter does, for the two
// theorems: a token that is used is there, and a variable has the type the
// checker gives it.
//
// Scope of the generated programs: top-level code, two variables, two token
// names, Int with either Rational or Float. Functions are outside it (D6, H15).

use jtv_core::typechecker::Type;
use jtv_core::{number::Value, parser::parse_program, Interpreter, JtvError, TypeChecker};

#[path = "support/budget.rs"]
mod budget;

/// Checks `src` with the receipt budget it needs (ADR-0023), which is not what
/// these tests are about.
fn check(src: &str) -> Result<(), JtvError> {
    TypeChecker::new().check_program(&budget::stated(src))
}

/// Runs `src` without checking it, and gives the value of `name`.
fn run(src: &str, name: &str) -> Result<Option<Value>, JtvError> {
    let program = parse_program(src).unwrap_or_else(|e| panic!("does not parse: {e}\n{src}"));
    let mut interp = Interpreter::new();
    interp.run(&program)?;
    Ok(interp
        .get_variables()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, value)| value))
}

fn accepted(src: &str) {
    check(src).unwrap_or_else(|e| panic!("refused: {e}\n{src}"));
    run(src, "x").unwrap_or_else(|e| panic!("accepted, but does not run: {e}\n{src}"));
}

fn refused(src: &str, because: &str) {
    match check(src) {
        Err(JtvError::TypeError(text)) => assert!(text.contains(because), "{text}\n{src}"),
        other => panic!("expected a type error, got {other:?}\n{src}"),
    }
}

/// Refused, and running it anyway fails.
fn refused_and_fails(src: &str, because: &str) {
    refused(src, because);
    assert!(run(src, "x").is_err(), "it runs:\n{src}");
}

const IN_USE: &str = "its name cannot be used again yet";
const BLOCK: &str = "x = 1\nreversible {\n  x += 1/2\n} -> tok\n";

// D3: `reverse` and `abandon` need a live token and use it up.
#[test]
fn a_token_is_used_at_most_once() {
    accepted(&format!("{BLOCK}reverse tok\n"));
    accepted(&format!("{BLOCK}abandon tok\n"));
    accepted(BLOCK);
    for first in ["reverse", "abandon"] {
        for second in ["reverse", "abandon"] {
            refused_and_fails(
                &format!("{BLOCK}{first} tok\n{second} tok\n"),
                "never bound, has been used",
            );
        }
    }
    refused_and_fails("x = 1\nreverse tok\n", "never bound");
}

// D1: a token is a variable, so an assignment to its name ends it.
#[test]
fn a_token_shares_its_name_with_a_variable() {
    // While the token is live its name is taken (ADR-0023 D5).
    refused_and_fails(&format!("{BLOCK}tok = 5\nreverse tok\n"), IN_USE);
    refused_and_fails(
        &format!("{BLOCK}for tok in 0..2 {{\n  y = 1\n}}\nreverse tok\n"),
        IN_USE,
    );
    for action in ["reverse", "abandon"] {
        accepted(&format!("{BLOCK}{action} tok\ntok = 5\n"));
    }
    // The block's own target may not be its token.
    refused_and_fails("x = 1\nreversible {\n  x += 1\n} -> x\nreverse x\n", "`x`");
}

// D3: assigning a token to another name moves it.
#[test]
fn a_token_is_moved_not_copied() {
    accepted(&format!("{BLOCK}t = tok\nreverse t\n"));
    refused_and_fails(
        &format!("{BLOCK}t = tok\nreverse t\nreverse tok\n"),
        "never bound, has been used",
    );
    refused(&format!("{BLOCK}t = [tok]\n"), "put in a list");
    refused(&format!("{BLOCK}t = (tok, 1)\n"), "put in a tuple");
    refused(&format!("{BLOCK}t = tok + 1\n"), "Cannot add");
    // A block may not move one either: undoing it would bring back a token
    // that has been used since.
    refused(
        "x = 1\nreversible {\n  x += 1\n} -> a\nreversible {\n  x += 1\n} -> b\n\
         reversible {\n  if x == 3 {\n    b = a\n  }\n} -> t\n",
        "may not move or overwrite",
    );
}

// D4, tightened by ADR-0023 D5: both sides of an `if` leave the same tokens live.
#[test]
fn both_sides_of_a_branch_leave_the_same_tokens() {
    let some = "live on some paths only";
    for c in ["0", "1"] {
        for (action, because) in [
            ("reverse tok", some),
            ("abandon tok", some),
            ("tok = 1", IN_USE),
        ] {
            let src = format!("c = {c}\n{BLOCK}if c == 0 {{\n  {action}\n}}\nreverse tok\n");
            refused(&src, because);
            assert_eq!(run(&src, "x").is_err(), c == "0", "{src}");
            // Refused where the paths meet, also when the token is not used again.
            refused(
                &format!("c = {c}\n{BLOCK}if c == 0 {{\n  {action}\n}}\n"),
                because,
            );
        }
        accepted(&format!(
            "c = {c}\n{BLOCK}if c == 0 {{\n  reverse tok\n}} else {{\n  abandon tok\n}}\n"
        ));
        // Bound on one path only.
        refused(
            &format!(
                "c = {c}\nx = 1\nif c == 0 {{\n  reversible {{\n    x += 1\n  }} -> tok\n}}\nreverse tok\n"
            ),
            some,
        );
    }
}

// D4 with choice: a token bound on both paths may be either.
#[test]
fn a_token_bound_on_both_paths_has_a_choice_of_records() {
    let choice = "x = 1/2\nreversible {\n  x += 1/2\n} -> tok\n\
                  if c == 0 {\n  abandon tok\n  reversible {\n    x += 1\n  } -> tok\n}\nreverse tok\n";
    for c in ["0", "1"] {
        // Both records say Rational => Rational.
        accepted(&format!("c = {c}\n{choice}reverse {{\n  x += 1/2\n}}\n"));
        // They disagree about the type before (Int, Rational), so `x` has no
        // known type afterwards and the tokenless step is refused.
        let src = format!("c = {c}\n{}", choice.replacen("x = 1/2", "x = 1", 1));
        accepted(&src);
        assert!(matches!(
            check(&format!("{src}reverse {{\n  x += 1\n}}\n")),
            Err(JtvError::EchoViolation(_))
        ));
        // A target that fits one record and not the other.
        refused(
            &format!(
                "c = {c}\nx = 1\nif c == 0 {{\n  reversible {{\n    x += 1\n  }} -> tok\n}} else {{\n  \
                 reversible {{\n    x += 1/2\n  }} -> tok\n}}\nreverse tok\n"
            ),
            "may have another type now",
        );
    }
}

// D5: a loop body leaves the live tokens as it found them.
#[test]
fn a_loop_body_leaves_tokens_as_it_found_them() {
    let because = "a loop body must leave reversal tokens as it found them";
    for head in ["while i < 2", "for j in 0..2"] {
        let around = |body: &str| format!("i = 0\n{BLOCK}{head} {{\n{body}  i = i + 1\n}}\n");
        refused_and_fails(&around("  reverse tok\n"), because);
        refused(&around("  t = tok\n"), because);
        refused(&around("  reversible {\n    i += 1\n  } -> t\n"), because);
        accepted(&around(
            "  reversible {\n    x += 1\n  } -> t\n  reverse t\n",
        ));
        accepted(&around(
            "  reversible {\n    x += 1\n  } -> t\n  abandon t\n",
        ));
        // The outer token is still live after the loop.
        accepted(&format!("{}reverse tok\n", around("  x = 1/2\n")));
    }
}

// D2: under a token the types have to be known and a branch keeps them.
#[test]
fn a_token_bound_block_works_on_known_types() {
    let unknown = "c = 0\nx = 1\nif c == 0 {\n  x = 1/2\n}\n";
    refused(
        &format!("{unknown}reversible {{\n  x += 1\n}} -> tok\n"),
        "not known at this point",
    );
    refused(
        &format!("y = 1\n{unknown}reversible {{\n  y += x\n}} -> tok\n"),
        "not known at this point",
    );
    refused(
        &format!("{unknown}reversible {{\n  if c == 0 {{\n    x = 1\n  }}\n}} -> tok\n"),
        "not known at this point",
    );
    // Each assignment keeps the type, even if a later one would put it back.
    refused(
        "x = 1\nreversible {\n  if x == 1 {\n    x = 1/2\n    x = 1\n  }\n} -> tok\n",
        "could not restore it",
    );
    // Both branches agree with each other, but not with the type before.
    refused(
        "x = 1\nreversible {\n  if x == 1 {\n    x = 1/2\n  } else {\n    x = 1/3\n  }\n} -> tok\n",
        "could not restore it",
    );
    // The run time allows only assignments in a branch.
    refused_and_fails(
        "x = 1\nreversible {\n  if x == 1 {\n    print(x)\n  }\n} -> tok\n",
        "only assignments",
    );
}

// The interpreter goes on after a top-level `return`, so that path counts.
#[test]
fn a_top_level_return_is_a_path() {
    refused_and_fails(
        "c = 0\nx = 1\nif c == 0 {\n  return 0\n  reversible {\n    x += 1\n  } -> tok\n} else {\n  \
         reversible {\n    x += 1\n  } -> tok\n}\nreverse tok\n",
        "live on some paths only",
    );
}

// D6: tokens do not cross a function boundary.
#[test]
fn a_token_does_not_cross_a_function_boundary() {
    refused(
        &format!("@pure fn f(t) {{\n  y = 1\n}}\n{BLOCK}r = f(tok)\n"),
        "passed to a function",
    );
    refused(
        &format!("{BLOCK}@pure fn f() {{\n  reverse tok\n}}\nr = f()\n"),
        "never bound",
    );
    refused(
        // Nor may one be left behind when the function ends.
        "@pure fn f(x: Int) {\n  reversible {\n    x += 1\n  } -> tok\n}\n",
        "can end while its reversal token `tok` is live",
    );
    refused(
        "@pure fn f(x: Int) {\n  reversible {\n    x += 1\n  } -> tok\n  return tok\n}\n",
        "declares return type",
    );
    // A second block in a body copies every global into the frame, which may
    // replace the first token, so the first has to be settled before it.
    let two = "@pure fn f(a: Int) {\n  reversible {\n    a += 1\n  } -> t\n  FIRST\n  a = 1\n  \
               reversible {\n    a += 1\n  } -> u\n  abandon u\n}\n";
    check(&two.replace("FIRST", "abandon t")).expect("one at a time");
    refused(&two.replace("  FIRST\n", ""), "`t` is still live");
}

// The undo works on the top-level variables (ADR-0017 D3 is not implemented), so
// it gives the function a wrong value: 5 here, where 1 came in.
#[test]
fn nothing_is_undone_inside_a_function() {
    let src = "a = 10\n@pure fn f(a: Int): Int {\n  reversible {\n    a += 5\n  } -> t\n  \
               reverse t\n  if a == 1 {\n    return 1\n  }\n  return a\n}\nx = f(1)\n";
    refused(src, "cannot undo anything inside a function yet");
    assert_eq!(run(src, "x").unwrap(), Some(Value::Int(5)));
}

// A function that uses up its own `tok` left the caller without its `tok`.
#[test]
fn a_function_does_not_take_the_token_of_its_caller() {
    for action in ["reverse", "abandon"] {
        let src = format!(
            "a = 1\n{BLOCK}@pure fn f(a: Int) {{\n  reversible {{\n    a += 1\n  }} -> tok\n  \
             {action} tok\n}}\nr = f(1)\nreverse tok\n"
        );
        // The checker refuses `reverse` in a function, for another reason.
        match action {
            "reverse" => refused(&src, "cannot undo anything inside a function yet"),
            _ => accepted(&src),
        }
        assert_eq!(run(&src, "x").unwrap(), Some(Value::Int(1)));
    }
}

/// A small deterministic generator (Lehmer), so a failure can be repeated.
struct Gen {
    seed: u64,
    /// The literal that is not an Int: `1/2` or `0.5`. Mixing them would add
    /// Rational to Float, which the run time refuses (hole H27).
    other: &'static str,
    loops: usize,
}

impl Gen {
    fn below(&mut self, n: u64) -> u64 {
        self.seed = self.seed * 48_271 % 2_147_483_647;
        self.seed % n
    }

    fn pick(&mut self, from: [&'static str; 2]) -> &'static str {
        from[self.below(2) as usize]
    }

    fn value(&mut self) -> String {
        let (var, other) = (self.pick(["x", "y"]), self.other);
        match self.below(5) {
            0 | 1 => "1".into(),
            2 => other.into(),
            3 => var.into(),
            _ => format!("{var} + 1"),
        }
    }

    fn block(&mut self) -> String {
        let mut body = String::new();
        for _ in 0..=self.below(2) {
            let (var, op, value) = (self.pick(["x", "y"]), self.pick(["+=", "-="]), self.value());
            body += &match self.below(4) {
                0 => format!("if c == 0 {{\n{var} = {value}\n}}\n"),
                _ => format!("{var} {op} {value}\n"),
            };
        }
        body
    }

    fn stmt(&mut self, depth: u64) -> String {
        let (var, tok, value) = (self.pick(["x", "y"]), self.pick(["t", "u"]), self.value());
        match self.below(if depth == 0 { 9 } else { 14 }) {
            0 => format!("{var} = {value}\n"),
            1 | 2 => format!("reversible {{\n{}}} -> {tok}\n", self.block()),
            // A token has to be settled before its name is used again, so
            // most programs that never settle one are refused.
            3 => {
                let (block, settle) = (self.block(), self.pick(["reverse", "abandon"]));
                format!("reversible {{\n{block}}} -> {tok}\n{settle} {tok}\n")
            }
            4 | 5 => format!("reverse {tok}\n"),
            6 => format!("abandon {tok}\n"),
            7 => match self.below(4) {
                0 => format!("{tok} = 1\n"),
                1 => "return 0\n".into(),
                _ => "t = u\n".into(),
            },
            8 => format!("reverse {{\n{var} += {value}\n}}\n"),
            9..=11 => {
                let cond = self.pick(["c", "d"]);
                let (then, other) = (self.stmts(depth - 1), self.stmts(depth - 1));
                format!("if {cond} == 0 {{\n{then}}} else {{\n{other}}}\n")
            }
            _ => {
                self.loops += 1;
                let (i, turns) = (self.loops, self.pick(["c + c", "d"]));
                let body = self.stmts(depth - 1);
                format!("for i{i} in 0..{turns} {{\n{body}}}\n")
            }
        }
    }

    fn stmts(&mut self, depth: u64) -> String {
        (0..=self.below(3)).map(|_| self.stmt(depth)).collect()
    }
}

/// Checks 4,000 programs from one seed. Gives how many were accepted, how many
/// of those reverse a token, and how many types were compared.
fn compare(seed: u64, other: &'static str) -> [usize; 3] {
    let (name, ty) = match other {
        "1/2" => ("Rational", Type::Rational),
        _ => ("Float", Type::Float),
    };
    let types = [("Int", Type::Int), (name, ty)];
    let settings = [(0, 0), (0, 1), (1, 0), (1, 1)];
    let mut gen = Gen {
        seed,
        other,
        loops: 0,
    };
    let [mut accepted, mut reversing, mut typed] = [0; 3];
    for _ in 0..4_000 {
        let init = gen.pick(["1", other]);
        let body = format!("x = {init}\ny = 1\n{}{}", gen.stmts(2), gen.stmts(2));
        let with = |c, d, tail: &str| format!("c = {c}\nd = {d}\n{body}{tail}");
        if check(&with(0, 0, "")).is_err() {
            continue;
        }
        accepted += 1;
        reversing += usize::from(body.contains("reverse t\n") || body.contains("reverse u\n"));
        // No missing token: an accepted program runs, whatever its conditions
        // and however often its loops turn.
        for (c, d) in settings {
            let src = with(c, d, "");
            run(&src, "x").unwrap_or_else(|e| panic!("accepted, but fails: {e}\n{src}"));
        }
        // Types: an argument has exactly its parameter's type (H29), so a call
        // that is accepted shows the type the checker gives the variable.
        for var in ["x", "y"] {
            for (name, ty) in &types {
                let tail =
                    format!("@pure fn f(a: {name}): {name} {{\nreturn a\n}}\nr = f({var})\n");
                if check(&with(0, 0, &tail)).is_err() {
                    continue;
                }
                typed += 1;
                for (c, d) in settings {
                    let src = with(c, d, &tail);
                    let actual = match run(&src, "r").expect("runs") {
                        Some(Value::Int(_)) => Type::Int,
                        Some(Value::Rational(_)) => Type::Rational,
                        Some(Value::Float(_)) => Type::Float,
                        other => panic!("{other:?}\n{src}"),
                    };
                    assert_eq!(actual, *ty, "{var} has another type:\n{src}");
                }
            }
        }
    }
    [accepted, reversing, typed]
}

#[test]
fn accepted_programs_find_their_tokens_and_keep_their_types() {
    let counts = std::thread::scope(|scope| {
        let runs = [(1, "1/2"), (2, "0.5"), (3, "1/2"), (4, "0.5")]
            .map(|(seed, other)| scope.spawn(move || compare(seed, other)));
        runs.map(|run| run.join().expect("no disagreement"))
    });
    let total = [0, 1, 2].map(|i| counts.iter().map(|c| c[i]).sum::<usize>());
    // Not vacuous. The counts are pinned so that a checker that accepts more,
    // or fewer, of these programs is looked at.
    assert_eq!(
        total,
        [503, 185, 1_002],
        "accepted, reversing, types compared"
    );
}

// Each level of nesting used to double the rounds: 14 levels took 147 ms and 30
// would have taken hours. At top level and in a function body.
#[test]
fn nested_loops_do_not_multiply_the_rounds() {
    const DEPTH: usize = 30;
    let nest = |c: &str| {
        format!(
            "{}x = 0.5\n{}",
            format!("while {c} < 0 {{\nx = 1\n").repeat(DEPTH),
            "}\n".repeat(DEPTH)
        )
    };
    let (send, receive) = std::sync::mpsc::channel();
    let sources = [
        format!("c = 0\nx = 1\n{}", nest("c")),
        format!("@pure fn f(c: Int, x: Int) {{\n{}}}\n", nest("c")),
    ];
    // On its own thread, so that a hang is a failure and not a stuck test run.
    std::thread::spawn(move || {
        for src in sources {
            send.send(check(&src)).expect("the test is waiting");
        }
    });
    for _ in 0..2 {
        receive
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("settles quickly")
            .expect("accepted");
    }
}
