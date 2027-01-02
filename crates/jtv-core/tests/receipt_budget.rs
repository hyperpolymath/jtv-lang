// SPDX-License-Identifier: MPL-2.0
//
// Receipt budgets (ADR-0023): a reversible block names what it stores, a
// function says how much it may hold, and the program's purse covers the most
// that all live receipts can hold at once.
//
// The sums are proved for a model in `theory/agda/src/Jtv/ReceiptBudget.agda`.
// No proof relates the checker to that model. So besides pinning each rule,
// these tests compare the checker's figure with the bits the interpreter really
// holds: over generated programs, no run holds more than the figure (`within`),
// and for most of them some run holds exactly that much (`reached`).

use jtv_core::ast::{Program, TopLevel};
use jtv_core::formatter::format_code;
use jtv_core::pretty::pretty_print;
use jtv_core::{number::Value, parser::parse_program, Interpreter, JtvError, TypeChecker};

#[path = "support/budget.rs"]
mod budget;

fn parse(src: &str) -> Program {
    parse_program(src).unwrap_or_else(|e| panic!("does not parse: {e}\n{src}"))
}

fn check(src: &str) -> Result<(), JtvError> {
    TypeChecker::new().check_program(&parse(src))
}

fn accepted(src: &str) {
    check(src).unwrap_or_else(|e| panic!("refused: {e}\n{src}"));
}

/// Refused, with a message that says each of these things.
fn refused(src: &str, says: &[&str]) {
    match check(src) {
        Err(JtvError::Budget(text) | JtvError::TypeError(text)) => {
            for part in says {
                assert!(text.contains(part), "no `{part}` in: {text}\n{src}");
            }
        }
        other => panic!("expected a refusal, got {other:?}\n{src}"),
    }
}

/// The most bits that running the program holds at once.
fn held(program: &Program) -> u64 {
    let mut interp = Interpreter::new();
    interp
        .run(program)
        .unwrap_or_else(|e| panic!("does not run: {e}\n{}", pretty_print(program)));
    interp.most_held_bits()
}

/// Accepted with a purse of exactly `bits`, refused with one bit less, and a
/// run holds `bits`.
fn needs(bits: u64, src: &str) {
    let with = |purse: u64| format!("purse {purse} bits\n{src}");
    accepted(&with(bits));
    assert_eq!(held(&parse(src)), bits, "{src}");
    if bits == 0 {
        accepted(src);
        return;
    }
    let write = match bits {
        1 => "`purse 1 bit`".to_string(),
        _ => format!("`purse {bits} bits`"),
    };
    refused(&with(bits - 1), &[&write, "its purse is"]);
    refused(src, &[&write, "it has no purse"]);
}

// The example in ADR-0023.
#[test]
fn the_example_in_the_adr() {
    let src = "a = 1\nb = 2\nx = 3\ny = 4\n\
               reversible keeping x > 0, a + b {\n  if x > 0 { }\n  y += a + b\n} -> t\n\
               reverse t\n";
    needs(65, src);
}

// D2: each item is the exact value stored, and its size.
#[test]
fn a_block_names_exactly_what_it_stores() {
    let start = "a = 1\nr = 1/2\nf = 0.5\nx = 5\n";
    for (step, keeping, bits) in [
        // The amount, when taking it away brings the old value back.
        ("x += a", "a", 64),
        ("x -= a + a", "a + a", 64),
        ("r += a", "a", 64),
        ("r += r", "r", 128),
        // The old value, when it does not.
        ("x += x", "x", 64),
        ("x += f", "x", 64),
        ("x += r", "x", 64),
        ("x += 0.5", "x", 64),
        ("f += 1", "f", 64),
        // Which side ran, and only that side's old values.
        ("if x > 0 { }", "x > 0", 1),
        ("if a == 1 { x = 1 }", "a == 1, x", 65),
        (
            "if a == 1 { x = 1 } else { r = 1/3 x = 2 }",
            "a == 1, x, r",
            193,
        ),
        // Each copy counts, and is named once.
        ("x += a\n x += a", "a", 128),
        // An amount and an old value may be the same variable.
        ("r += x\n x += x", "x", 128),
    ] {
        let block = |k: &str| format!("{start}reversible {k}{{\n {step}\n}} -> t\nreverse t\n");
        // The second branch above does not run, so it is not `needs`.
        let src = block(&format!("keeping {keeping} "));
        if step.contains("else") {
            accepted(&format!("purse {bits} bits\n{src}"));
            let less = bits - 1;
            refused(&format!("purse {less} bits\n{src}"), &["its purse is"]);
        } else {
            needs(bits, &src);
        }
        // D3: with no names it keeps nothing, and the message says what to add.
        refused(
            &block(""),
            &[
                "`t` has to name",
                &format!("reversible keeping {keeping} {{"),
            ],
        );
        refused(
            &block(&format!("keeping {keeping}, a + 7 ")),
            &["names `a + 7`", keeping],
        );
        refused(&block("keeping a + 7 "), &["names `a + 7`"]);
    }
    // The order does not matter, and a sum the other way round is another name.
    let src = "a = 1\nb = 1\nx = 1\nreversible keeping KEEP {\n x += a\n x += a + b\n} -> t\n";
    needs(128, &src.replace("KEEP", "a + b, a"));
    refused(&src.replace("KEEP", "b + a, a"), &["names `b + a`"]);
}

#[test]
fn the_message_gives_the_size_of_each_item() {
    refused(
        "r = 1/2\nx = 5\nreversible {\n if x > 0 { r = 1/3 }\n x += 7\n x += x\n} -> t\n",
        &[
            "`x > 0` takes 1 bit",
            "`r` takes 128 bits",
            "`x` takes 64 bits",
        ],
    );
}

// D1: an amount written out in the program is the same whenever it is worked
// out, so it is not stored.
#[test]
fn an_amount_written_out_in_the_program_is_free() {
    for step in [
        "x += 5",
        "x -= -5 + 2",
        "x += 1\n x += 2",
        "r += 1/3",
        "h += 0x1F",
    ] {
        let src = format!(
            "x = 9223372036854775000\nr = 1/2\nh = 0x01\nreversible {{\n {step}\n}} -> t\nreverse t\n"
        );
        needs(0, &src);
        let mut interp = Interpreter::new();
        interp.run(&parse(&src)).unwrap();
        for (name, was) in [
            ("x", Value::Int(9_223_372_036_854_775_000)),
            ("h", Value::Hex(1)),
        ] {
            assert_eq!(interp.get_variable(name).unwrap(), was, "{src}");
        }
        let half = Value::from_number(&jtv_core::ast::Number::Rational(1, 2)).unwrap();
        assert_eq!(interp.get_variable("r").unwrap(), half);
    }
}

#[test]
fn a_block_without_a_token_keeps_nothing() {
    needs(0, "x = 1\ny = 2\nreversible {\n x += y\n}\n");
    refused(
        "x = 1\ny = 2\nreversible keeping y {\n x += y\n}\n",
        &["without a token keeps nothing"],
    );
}

// Text and symbolic values have no fixed size (ADR-0024 is about those).
#[test]
fn a_value_without_a_fixed_size_is_refused() {
    for (value, step, ty) in [
        ("\"a\"", "x += y", "String"),
        ("\"a\"", "x += \"b\"", "String"),
        ("\"a\"", "x += x", "String"),
        ("#a", "x += #b", "Symbolic"),
        ("\"a\"", "if n == 1 { x = \"b\" }", "String"),
    ] {
        let src = format!("n = 1\nx = {value}\ny = {value}\nreversible {{\n {step}\n}} -> t\n");
        refused(
            &src,
            &[&format!("has type {ty}"), "cannot be checked ahead"],
        );
    }
    // Tokenless reverse over String variables cannot invert via `-` either.
    assert!(matches!(
        check("x = \"a\"\ny = \"b\"\nreverse {\n x += y\n}\n"),
        Err(JtvError::EchoViolation(_))
    ));
    // Reading one is fine: which side ran still takes one bit.
    needs(
        1,
        "x = \"a\"\nn = 1\nreversible keeping x == \"a\" {\n if x == \"a\" { }\n} -> t\n",
    );
}

// D4: what is live adds up, and settling pays it back.
#[test]
fn the_purse_covers_every_live_receipt() {
    let bind = |t: &str| format!("reversible keeping y {{\n x += y\n}} -> {t}\n");
    let start = "x = 1\ny = 2\nc = 0\n";
    let (a, b) = (bind("a"), bind("b"));
    needs(64, &format!("{start}{a}"));
    needs(128, &format!("{start}{a}{b}"));
    needs(64, &format!("{start}{a}reverse a\n{b}"));
    needs(64, &format!("{start}{a}abandon a\n{b}abandon b\n"));
    needs(64, &format!("{start}{a}abandon a\n{a}"));
    // Moving a token moves its receipt.
    needs(128, &format!("{start}{a}m = a\n{b}abandon m\n{a}"));
    // A branch costs its larger side, whichever runs.
    let sides = format!("if c == 0 {{\n{a}abandon a\n}} else {{\n{a}{b}abandon a\nabandon b\n}}\n");
    accepted(&format!("purse 128 bits\n{start}{sides}"));
    refused(
        &format!("purse 127 bits\n{start}{sides}"),
        &["may hold 128 bits"],
    );
    // Bound on both sides with different items: the larger is charged.
    let either =
        format!("{start}if c == 0 {{\n{a}}} else {{\n reversible {{\n x += 1\n }} -> a\n}}\n{b}");
    needs(128, &either);
    // A loop costs one turn, however often it runs.
    for turns in ["0..1", "0..300"] {
        let body = format!("{a}{b}abandon b\nreverse a\n");
        needs(128, &format!("{start}for i in {turns} {{\n{body}}}\n"));
    }
    // A receipt that grows in the loop is charged at its largest.
    let grows = format!(
        "{start}reversible {{\n x += 1\n}} -> a\nwhile c < 3 {{\nabandon a\n{a}c = c + 1\n}}\n{b}"
    );
    needs(128, &grows);
}

#[test]
fn a_program_has_one_purse_and_may_have_more_than_it_needs() {
    accepted("purse 1000 bits\nx = 1\n");
    accepted("x = 1\npurse 0 bits\n");
    refused(
        "purse 1 bit\nx = 1\npurse 1 bit\n",
        &["more than one `purse` line"],
    );
}

// D5: a token is settled before its name is used again.
#[test]
fn a_token_is_settled_before_its_name_is_used_again() {
    let block = "x = 1\nreversible {\n x += 1\n} -> t\n";
    let says = &[
        "`t` is a live reversal token",
        "reverse or abandon `t` first",
    ][..];
    for reuse in [
        "t = t\n",
        "t = 1\n",
        "reversible {\n x += 1\n} -> t\n",
        "for t in 0..2 { }\n",
        "u = t\nt = 1\nreversible {\n x += 1\n} -> t\nt = u\n",
        "h = 25\nt = claim h as root of 625\n",
    ] {
        refused(&format!("{block}{reuse}"), says);
    }
    let again = &block[6..];
    accepted(&format!("{block}abandon t\n{again}reverse t\nt = 1\n"));
    accepted(&format!("{block}u = t\nt = 1\nreverse u\n"));
    // The program that ADR-0023 shows piling up receipts.
    let piles = "x = 0\ni = 0\nreversible { x += 0 } -> t\nwhile i < 20 {\n  \
                 reversible keeping i { x += i } -> t\n  i = i + 1\n}\nreverse t\nprint(x)\n";
    assert_eq!(held(&parse(piles)), 20 * 64);
    refused(piles, says);
    needs(64, &piles.replace("20 {\n", "20 {\n  abandon t\n"));
}

#[test]
fn both_sides_of_a_branch_settle_the_same_tokens() {
    let block = "c = 0\nx = 1\nreversible {\n x += 1\n} -> t\n";
    refused(
        &format!("{block}if c == 0 {{\n abandon t\n}}\n"),
        &["`t` is live on some paths only"],
    );
    accepted(&format!(
        "{block}if c == 0 {{\n abandon t\n}} else {{\n reverse t\n}}\n"
    ));
    // A top-level `return` goes on with the next statement.
    refused(
        &format!("{block}if c == 0 {{\n abandon t\n return 0\n}}\n"),
        &["`t` is live on some paths only"],
    );
}

const KEEPER: &str = "@keeps(64) @pure fn keep(x: Int, y: Int): Int {\n  \
     reversible keeping y {\n    x += y\n  } -> t\n  abandon t\n  return 1\n}\n";

// D6: a function says what it may hold, and a call counts it.
#[test]
fn a_function_says_what_it_may_hold() {
    let start = "x = 1\ny = 2\n";
    let call = "r = keep(1, 2)\n";
    needs(64, &format!("{KEEPER}{start}{call}"));
    // Declared before the call or after it.
    let after = format!("{start}{call}{KEEPER}");
    accepted(&format!("purse 64 bits\n{after}"));
    refused(&after, &["may hold 64 bits"]);
    // On top of what is live at the call.
    let live = "reversible keeping y {\n x += y\n} -> a\n";
    needs(128, &format!("{KEEPER}{start}{live}{call}abandon a\n"));
    // Not called, not charged.
    needs(0, &format!("{KEEPER}{start}"));

    let too_little = KEEPER.replace("64", "63");
    refused(
        &too_little,
        &[
            "function `keep` may hold 64 bits",
            "says 63 bits",
            "`@keeps(64)`",
        ],
    );
    refused(
        &KEEPER.replace("@keeps(64) ", ""),
        &["does not say so", "`@keeps(64)`"],
    );
    // It may say more than it needs, and callers are charged what it says.
    let more = format!("{}{start}{call}", KEEPER.replace("64", "100"));
    accepted(&format!("purse 100 bits\n{more}"));
    refused(&format!("purse 99 bits\n{more}"), &["may hold 100 bits"]);

    // A function that calls one says so too.
    let outer = "@pure fn outer(): Int {\n  return keep(1, 2)\n}\n";
    refused(
        &format!("{KEEPER}{outer}"),
        &["function `outer` may hold 64 bits"],
    );
    needs(
        64,
        &format!("{KEEPER}@keeps(64) {outer}{start}r = outer()\n"),
    );
}

// Wherever an expression can stand, a call in it is counted.
#[test]
fn a_call_counts_wherever_it_stands() {
    for (stmt, bits) in [
        ("print(keep(1, 2))", 64),
        ("l = [1, keep(1, 2)]", 64),
        ("r = keep(keep(1, 2), 2)", 64),
        ("if keep(1, 2) == 1 { }", 64),
        ("if x == 0 && keep(1, 2) == 1 { }", 64),
        ("for i in 0..keep(1, 2) { }", 64),
        ("for i in 0..4..keep(1, 2) { }", 64),
        ("while keep(1, 2) == 2 { }", 64),
        ("host h = keep(1, 2)", 64),
        ("h = 1\nr = claim h as root of keep(1, 2)", 64),
        ("return keep(1, 2)", 64),
        // The condition runs again when the body has left a larger receipt.
        (
            "i = 0\nreversible {\n x += 1\n} -> a\nwhile i + keep(1, 2) < 2 {\n abandon a\n \
             reversible keeping y {\n x += y\n} -> a\n i = i + 1\n}",
            128,
        ),
    ] {
        needs_call(bits, stmt);
    }
}

fn needs_call(bits: u64, stmt: &str) {
    let src = format!("{KEEPER}x = 1\ny = 2\n{stmt}\n");
    accepted(&format!("purse {bits} bits\n{src}"));
    refused(&format!("purse {} bits\n{src}", bits - 1), &["may hold"]);
    let most = held(&parse(&src));
    // `&&` may stop before the call.
    assert!(most == bits || stmt.contains("&&"), "held {most}:\n{src}");
}

#[test]
fn a_function_settles_its_tokens_before_it_ends() {
    let f = |rest: &str| {
        format!("@pure fn f(x: Int, c: Int): Int {{\n reversible {{\n x += 1\n }} -> t\n{rest}}}\n")
    };
    let says = &["function `f` can end while its reversal token `t` is live"][..];
    refused(&f("return 1\n"), says);
    refused(&f("while c == 1 { return 1 }\nabandon t\nreturn 1\n"), &[]);
    refused(
        &f("c = 1\nif c == 1 { return 1 }\nabandon t\nreturn 1\n"),
        &[],
    );
    accepted(&f("abandon t\nreturn 1\n"));
    accepted(&f(
        "c = 1\nif c == 1 {\n abandon t\n return 1\n}\nabandon t\nreturn 2\n",
    ));
    accepted(&f(
        "c = 1\nif c == 1 {\n c = 2\n} else {\n abandon t\n return 1\n}\nabandon t\nreturn 2\n",
    ));
    let unit = "@pure fn f(x: Int) {\n reversible {\n x += 1\n } -> t\n}\n";
    refused(unit, says);
}

// A block in a function runs on the top-level variables, so one of another type
// would make the receipt another size than the function says.
#[test]
fn a_function_is_not_charged_for_the_wrong_variable() {
    let call = "z = keep(1, 2)\n";
    let start = "x = 1/2\ny = 1/3\n";
    let src = format!("{KEEPER}{start}{call}");
    assert_eq!(held(&parse(&src)), 128, "twice what the function says");
    for src in [
        src.clone(),
        format!("{start}{call}{KEEPER}"),
        format!("x = 1\ny = 2\n{KEEPER}if x == 1 {{\n y = 1/2\n}}\n{call}"),
        format!("x = 1\ny = 2\n{KEEPER}{call}y = \"text\"\n"),
    ] {
        refused(
            &format!("purse 999 bits\n{src}"),
            &["in function `keep` works on", "rename"],
        );
    }

    // A branch assignment's RHS also reads top-level globals when run inside a
    // function, so an incompatible global on the RHS could change the target's
    // runtime type and enlarge subsequent snapshots past `@keeps` / `purse`.
    let branch_rhs = "@keeps(129) @pure fn branch_rhs(x: Int, y: Int): Int {\n  \
                      reversible keeping x > 0, x {\n    if x > 0 {\n      x = y\n      x = y\n    }\n  } -> t\n  \
                      abandon t\n  return 0\n}\n\
                      x = 1\ny = 1/2\nr = branch_rhs(1, 2)\n";
    assert_eq!(held(&parse(branch_rhs)), 193, "exceeds 129-bit budget");
    refused(
        &format!("purse 129 bits\n{branch_rhs}"),
        &["in function `branch_rhs` works on `y`", "rename"],
    );
}

#[test]
fn a_function_with_unknown_types_is_refused() {
    refused(
        &KEEPER.replace("y: Int", "y"),
        &["may store `y`", "give the parameter a type"],
    );
    refused(&KEEPER.replace("x: Int", "x"), &["may store `x`"]);
}

// The condition of a loop is checked again with the types the body leaves. It was
// not, so the second call here got a Rational and held twice what `keep` says.
#[test]
fn a_loop_condition_is_checked_with_the_types_the_body_leaves() {
    let src = format!(
        "purse 64 bits\n{KEEPER}x = 1\ny = 2\nq = 1\ni = 0\n\
         while i + keep(q, q) < 3 {{\n q = 1/2\n i = i + 1\n}}\n"
    );
    refused(&src, &["Expected Int, got Any"]);
    accepted(&src.replace("1/2", "2"));
}

// Until modules resolve (ADR-0017 D4), a call by one name may reach a function
// of the same name elsewhere, so the larger figure counts for both.
#[test]
fn functions_that_share_a_name_share_the_larger_figure() {
    let module = format!("module M {{\n{}}}\n", KEEPER);
    let plain = "@pure fn keep(x: Int, y: Int): Int {\n  return 1\n}\n";
    refused(
        &format!("{module}{plain}r = keep(1, 2)\n"),
        &["may hold 64 bits"],
    );
}

// The new words are words only where they are used.
#[test]
fn purse_bits_and_keeping_are_still_names() {
    needs(
        64,
        "keeping = 1\npurse = 2\nbits = 3\nbit = purse + bits\n\
         reversible keeping keeping { bits += keeping } -> kept\nreverse kept\n",
    );
    accepted("purse 5 bits\npurse = 5\nbits = purse\n");
    for bad in [
        "purse bits\n",
        "purse 5\n",
        "purse 5bits\n",
        "purse 1.5 bits\n",
        "purse -1 bits\n",
        "purse 99999999999999999999 bits\n",
        "x = 1\nreversible keeping { x += 1 } -> t\n",
        "@keeps() fn f() { }\n",
        "fn f() { purse 5 bits }\n",
    ] {
        assert!(parse_program(bad).is_err(), "parses:\n{bad}");
    }
}

#[test]
fn printing_keeps_the_budget() {
    let src = format!(
        "purse 65 bits\n{KEEPER}x = 1\ny = 2\n\
         reversible keeping y + 1, !(x > 0) && y == 2 {{\n x += y + 1\n}} -> t\n"
    );
    let program = parse(&src);
    let formatted = format_code(&src).unwrap();
    assert_eq!(parse(&formatted), program, "{formatted}");
    let printed = pretty_print(&program);
    assert_eq!(parse(&printed), program, "{printed}");
}

/// A small deterministic generator (Lehmer), so a failure can be repeated.
struct Gen {
    seed: u64,
    loops: usize,
    /// The tokens live here, so that most programs settle what they bind.
    live: Vec<&'static str>,
}

impl Gen {
    fn below(&mut self, n: u64) -> u64 {
        self.seed = self.seed * 48_271 % 2_147_483_647;
        self.seed % n
    }

    fn pick(&mut self, from: &[&'static str]) -> &'static str {
        from[self.below(from.len() as u64) as usize]
    }

    fn value(&mut self) -> &'static str {
        self.pick(&["1", "1/2", "x", "y", "z", "x + y", "-z", "y + 1"])
    }

    fn step(&mut self) -> String {
        let var = self.pick(&["x", "y", "z"]);
        let value = self.value();
        match self.below(4) {
            0 => {
                let (cond, other) = (self.pick(&["c == 0", "x == y"]), self.pick(&["x", "y"]));
                let same = |v: &str| if v == "z" { "z + z" } else { "x + 1" };
                format!(
                    "if {cond} {{\n{var} = {}\n{var} = {}\n}} else {{\n{other} = {}\n}}\n",
                    same(var),
                    same(var),
                    same(other)
                )
            }
            n => format!("{var} {} {value}\n", if n == 1 { "-=" } else { "+=" }),
        }
    }

    fn stmt(&mut self, depth: u64) -> String {
        let tok = self.pick(&["t", "u", "v"]);
        let live = self.live.iter().position(|t| *t == tok);
        match (self.below(if depth == 0 { 8 } else { 12 }), live) {
            (0, _) => "r = keep(1, 2)\n".into(),
            (1..=7, Some(at)) => {
                self.live.remove(at);
                format!("{} {tok}\n", self.pick(&["abandon", "abandon", "reverse"]))
            }
            (1..=7, None) => {
                self.live.push(tok);
                let steps: String = (0..=self.below(3)).map(|_| self.step()).collect();
                format!("reversible {{\n{steps}}} -> {tok}\n")
            }
            (8..=10, _) => {
                let cond = self.pick(&["c == 0", "d == 0"]);
                let before = self.live.clone();
                let then = self.stmts(depth - 1);
                let wanted = std::mem::replace(&mut self.live, before);
                let mut other = self.stmts(depth - 1);
                // Leave the same tokens live as the first side did.
                for tok in std::mem::replace(&mut self.live, wanted.clone()) {
                    if !wanted.contains(&tok) {
                        other += &format!("abandon {tok}\n");
                    }
                }
                format!("if {cond} {{\n{then}}} else {{\n{other}}}\n")
            }
            _ => {
                self.loops += 1;
                let i = self.loops;
                let before = self.live.clone();
                let mut body = self.stmts(depth - 1);
                for tok in std::mem::replace(&mut self.live, before.clone()) {
                    if !before.contains(&tok) {
                        body += &format!("abandon {tok}\n");
                    }
                }
                let turns = self.pick(&["c + c", "d + 1"]);
                format!("for i{i} in 0..{turns} {{\n{body}}}\n")
            }
        }
    }

    fn stmts(&mut self, depth: u64) -> String {
        (0..=self.below(3)).map(|_| self.stmt(depth)).collect()
    }
}

/// Programs from one seed: how many were accepted, how many of those hold
/// something, and how many of those have a run that holds all of it.
fn compare(seed: u64) -> [usize; 3] {
    let mut gen = Gen {
        seed,
        loops: 0,
        live: Vec::new(),
    };
    let settings = [(0, 0), (0, 1), (1, 0), (1, 1)]
        .map(|(c, d)| parse(&format!("c = {c}\nd = {d}\n")).statements);
    let [mut accepted, mut holding, mut reached] = [0; 3];
    for _ in 0..3_000 {
        gen.live.clear();
        let body: String = (0..4).map(|_| gen.stmt(2)).collect();
        let src = format!("{KEEPER}c = 0\nd = 0\nx = 1\ny = 2\nz = 1/2\n{body}");
        let mut program = parse(&src);
        let after_keeper = program.statements.len() - 1;
        program = budget::fill(program);
        if TypeChecker::new().check_program(&program).is_err() {
            continue;
        }
        accepted += 1;
        // `stated` puts the purse first, at exactly the checker's figure.
        let purse = match program.statements.first() {
            Some(TopLevel::Purse(bits)) => *bits,
            _ => 0,
        };
        let at = program.statements.len() - after_keeper;
        let mut most = 0;
        for set in &settings {
            program.statements[at..at + 2].clone_from_slice(set);
            most = most.max(held(&program));
        }
        assert!(
            most <= purse,
            "held {most}, checked {purse}:\n{}",
            pretty_print(&program)
        );
        holding += usize::from(purse > 0);
        reached += usize::from(purse > 0 && most == purse);
    }
    [accepted, holding, reached]
}

#[test]
fn no_run_holds_more_than_the_checker_says() {
    let counts = std::thread::scope(|scope| {
        let runs = [1, 2, 3, 4].map(|seed| scope.spawn(move || compare(seed)));
        runs.map(|run| run.join().expect("within the purse"))
    });
    let total = [0, 1, 2].map(|i| counts.iter().map(|c| c[i]).sum::<usize>());
    // Not vacuous. The counts are pinned so that a checker that accepts more, or
    // fewer, of these programs is looked at. The purse is not reached where the
    // costly sides of two branches never both run.
    assert_eq!(total, [1_151, 1_150, 620], "accepted, holding, reached");
}
