// SPDX-License-Identifier: MPL-2.0
//
// Experiment for ADR-0020 (typestate reversal tokens). Not a feature test: the
// rule below is a prototype that lives only in this file. The shipped checker
// is unchanged.
//
// The shipped checker tracks reversal tokens in a side table and reasons about
// which tokens *may* be live. ADR-0020 proposes to give a token a type instead:
// `Tok[x: A => B]` says the block took `x` from type A to type B. `reverse tok`
// needs `x` to have type B, gives it type A and uses the token up. Where two
// paths meet, a token is live only if both paths leave it live.
//
// This file runs the prototype over the 18,144 programs of
// `reverse_gate_soundness.rs` in four variants and compares it with the shipped
// checker and with what the interpreter does:
//
//   * affine: a token may be dropped (never reversed, or live on one path only);
//   * linear: a token must be used exactly once on every path;
//   * choice: affine, and a token live on both paths with different records
//     keeps both, as `Tok[r1 | r2]` (the owner's choice for ADR-0020 D4,
//     2026-12-25);
//   * paths: affine, and nothing is merged where paths meet. Measured for
//     comparison only.
//
// The questions, and what the numbers pinned below answer:
//
//   1. Is the rule sound on these programs? Yes: no program any variant
//      admits breaks the tokenless gate's promise.
//   2. Does it rule out run-time token failures? Yes: every program any
//      variant admits runs. The shipped checker admits programs that then
//      fail with "token already consumed".
//   3. What does it cost? The affine variant refuses programs the shipped
//      checker admits and that run correctly; the counts are below.
//   4. Does a choice of records win back the programs the affine variant
//      loses for no run-time reason? Yes, all 96 of them.
//   5. Does a checker that follows every path do better still? It admits 36
//      more programs, all of which the shipped checker refuses too.
//
// A second test measures two rules for loops (ADR-0020 D5) over 504 families
// of loop programs, each run for 0, 1 and 2 turns of the loop:
//
//   * equal: the tokens live at the end of the body are those live at its
//     head (D5, the owner's choice of 2026-12-25);
//   * meet: the head of a loop is treated like any place where paths meet.
//
// Both are sound on these programs. The meet rule admits 173 of the 193
// families that run correctly, the equality rule 125, and the meet rule
// refuses none for a reason to do with tokens.

use jtv_core::ast::{
    ControlExpr, ControlStmt, DataExpr, Expr, Number, Program, ReversibleStmt, TopLevel,
};
use jtv_core::{number::Value, parser::parse_program, Interpreter, TypeChecker};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::discriminant;

#[path = "support/reverse_programs.rs"]
mod reverse_programs;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Ty {
    Int,
    Rational,
    Float,
    Unknown,
}

/// The carrier of a sum, `None` where the run time refuses it.
fn sum(a: Ty, b: Ty) -> Option<Ty> {
    use Ty::*;
    Some(match (a, b) {
        (Unknown, _) | (_, Unknown) => Unknown,
        (Int, Int) => Int,
        (Rational, Rational) | (Int, Rational) | (Rational, Int) => Rational,
        (Float, Float) | (Int, Float) | (Float, Int) => Float,
        (Rational, Float) | (Float, Rational) => return None,
    })
}

/// One record: `x: before => after, ...`.
type Record = BTreeMap<String, (Ty, Ty)>;

/// `Tok[r1 | r2 | ...]`: the records the token may hold, sorted, no repeats.
/// Only the choice variant ever has more than one.
type TokenType = Vec<Record>;

#[derive(Clone, PartialEq, Debug, Default)]
struct State {
    vars: BTreeMap<String, Ty>,
    tokens: BTreeMap<String, TokenType>,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// A token the paths disagree about is dropped.
    Affine,
    /// A token the paths disagree about, or that is never used, is refused.
    Linear,
    /// Affine, and a token live on both paths with different records keeps
    /// both: its type is a choice of records.
    Choice,
    /// Affine, and nothing is merged where paths meet: the checker carries one
    /// state per path, and a statement must check in every one of them.
    Paths,
}

/// The rule for a loop, measured by the second test in this file.
#[derive(Clone, Copy, PartialEq)]
enum Loops {
    /// ADR-0020 D5, the owner's choice of 2026-12-25: the tokens live at the
    /// end of the body must be those live at its head, with the same types.
    Equal,
    /// The head of a loop is a place where two paths meet: the path into the
    /// loop and the path round it. The tokens live at the head are those live
    /// on both, found by checking the body again until nothing changes.
    /// Measured for comparison; not chosen.
    Meet,
}

type Checked<T> = Result<T, &'static str>;

fn expr(state: &State, e: &DataExpr) -> Checked<Ty> {
    match e {
        DataExpr::Number(Number::Int(_)) => Ok(Ty::Int),
        DataExpr::Number(Number::Float(_)) => Ok(Ty::Float),
        DataExpr::Number(Number::Rational(_, _)) => Ok(Ty::Rational),
        DataExpr::Identifier(name) => state.vars.get(name).copied().ok_or("unbound variable"),
        DataExpr::Add(a, b) => sum(expr(state, a)?, expr(state, b)?).ok_or("no such sum"),
        _ => Err("expression outside the experiment"),
    }
}

fn condition(state: &State, c: &ControlExpr) -> Checked<()> {
    match c {
        ControlExpr::Comparison(a, _, b) => {
            expr(state, a)?;
            expr(state, b)?;
            Ok(())
        }
        _ => Err("condition outside the experiment"),
    }
}

struct Typestate {
    mode: Mode,
    loops: Loops,
    /// The most states carried at once. Always 1 except in the paths variant.
    widest: usize,
}

impl Typestate {
    /// Where two paths meet, in the variants that merge. A variable keeps a
    /// type both paths agree on. A token stays live only if both paths leave
    /// it live: with the same type, or in the choice variant with either
    /// path's records.
    fn merge(&self, a: State, b: State) -> Checked<State> {
        let mut vars = BTreeMap::new();
        for name in a.vars.keys().chain(b.vars.keys()) {
            let ty = match (a.vars.get(name), b.vars.get(name)) {
                (Some(x), Some(y)) if x == y => *x,
                _ => Ty::Unknown,
            };
            vars.insert(name.clone(), ty);
        }
        if self.mode == Mode::Linear && a.tokens != b.tokens {
            return Err("paths disagree about a token");
        }
        let mut tokens = BTreeMap::new();
        for (name, left) in a.tokens {
            let Some(right) = b.tokens.get(&name) else {
                continue;
            };
            if left == *right {
                tokens.insert(name, left);
            } else if self.mode == Mode::Choice {
                let records: BTreeSet<Record> = left.into_iter().chain(right.clone()).collect();
                tokens.insert(name, records.into_iter().collect());
            }
        }
        Ok(State { vars, tokens })
    }

    fn join(&self, a: Vec<State>, b: Vec<State>) -> Checked<Vec<State>> {
        if self.mode == Mode::Paths {
            let mut out = a;
            for state in b {
                if !out.contains(&state) {
                    out.push(state);
                }
            }
            return Ok(out);
        }
        let one = |states: Vec<State>| states.into_iter().next().expect("one state");
        Ok(vec![self.merge(one(a), one(b))?])
    }

    fn branch(
        &mut self,
        state: State,
        then: &[ControlStmt],
        other: Option<&[ControlStmt]>,
        recorded: Option<&[String]>,
    ) -> Checked<Vec<State>> {
        let after_then = self.stmts(vec![state.clone()], then, recorded)?;
        let after_else = self.stmts(vec![state], other.unwrap_or(&[]), recorded)?;
        self.join(after_then, after_else)
    }

    fn stmts(
        &mut self,
        mut states: Vec<State>,
        stmts: &[ControlStmt],
        recorded: Option<&[String]>,
    ) -> Checked<Vec<State>> {
        for stmt in stmts {
            states = self.step(states, stmt, recorded)?;
        }
        Ok(states)
    }

    /// One statement, from every state carried.
    fn step(
        &mut self,
        states: Vec<State>,
        stmt: &ControlStmt,
        recorded: Option<&[String]>,
    ) -> Checked<Vec<State>> {
        let mut next = Vec::new();
        for state in states {
            for out in self.stmt(state, stmt, recorded)? {
                if !next.contains(&out) {
                    next.push(out);
                }
            }
        }
        self.widest = self.widest.max(next.len());
        Ok(next)
    }

    /// `recorded` is set inside a token-bound block: the targets the block
    /// records. An assignment there is run but not recorded, so `reverse tok`
    /// does not undo it, and it may not change the type of a recorded target.
    fn stmt(
        &mut self,
        mut state: State,
        stmt: &ControlStmt,
        recorded: Option<&[String]>,
    ) -> Checked<Vec<State>> {
        match stmt {
            ControlStmt::Assignment(a) => {
                let ty = match &a.value {
                    Expr::Data(e) => expr(&state, e)?,
                    Expr::Control(_) => return Err("assignment outside the experiment"),
                };
                if let Some(targets) = recorded {
                    if targets.contains(&a.target) && state.vars.get(&a.target) != Some(&ty) {
                        return Err("an unrecorded assignment changes a recorded target's type");
                    }
                }
                state.vars.insert(a.target.clone(), ty);
                Ok(vec![state])
            }
            ControlStmt::If(i) => {
                condition(&state, &i.condition)?;
                self.branch(state, &i.then_branch, i.else_branch.as_deref(), recorded)
            }
            // The body is checked from the state at the head of the loop, and
            // that state is then merged with the state at the end of the body,
            // until it stops changing. Each round either makes a variable's
            // type unknown, drops a token or adds a record to one, so this
            // ends; the bound is a guard.
            ControlStmt::While(w) => {
                if self.mode == Mode::Paths {
                    return Err("a loop in the paths variant");
                }
                let mut head = state;
                for _ in 0..16 {
                    condition(&head, &w.condition)?;
                    let end = self
                        .stmts(vec![head.clone()], &w.body, recorded)?
                        .into_iter()
                        .next()
                        .expect("one state");
                    if self.loops == Loops::Equal && end.tokens != head.tokens {
                        return Err("the loop body changes which tokens are live");
                    }
                    let next = self.merge(head.clone(), end)?;
                    if next == head {
                        return Ok(vec![head]);
                    }
                    head = next;
                }
                Err("no loop invariant found")
            }
            ControlStmt::ReversibleBlock(block) => {
                let targets: Vec<String> = block
                    .body
                    .iter()
                    .filter_map(|s| match s {
                        ReversibleStmt::AddAssign(x, _) | ReversibleStmt::SubAssign(x, _) => {
                            Some(x.clone())
                        }
                        ReversibleStmt::If(_) => None,
                    })
                    .collect();
                let before = state.vars.clone();
                let mut states = vec![state];
                for s in &block.body {
                    let mut next = Vec::new();
                    for mut state in states {
                        match s {
                            ReversibleStmt::AddAssign(x, e) | ReversibleStmt::SubAssign(x, e) => {
                                let tx = *state.vars.get(x).ok_or("unbound target")?;
                                let te = expr(&state, e)?;
                                if tx == Ty::Unknown || te == Ty::Unknown {
                                    return Err("a recorded step over an unknown type");
                                }
                                let result = sum(tx, te).ok_or("no such sum")?;
                                state.vars.insert(x.clone(), result);
                                next.push(state);
                            }
                            ReversibleStmt::If(i) => {
                                condition(&state, &i.condition)?;
                                next.extend(self.branch(
                                    state,
                                    &i.then_branch,
                                    i.else_branch.as_deref(),
                                    Some(&targets),
                                )?);
                            }
                        }
                    }
                    states = next;
                }
                let Some(name) = &block.token_binding else {
                    return Ok(states);
                };
                for state in &mut states {
                    let record: Record = targets
                        .iter()
                        .map(|x| (x.clone(), (before[x], state.vars[x])))
                        .collect();
                    if state.tokens.insert(name.clone(), vec![record]).is_some()
                        && self.mode == Mode::Linear
                    {
                        return Err("a live token is bound again");
                    }
                }
                Ok(states)
            }
            // Every record the token may hold must fit: each target has the
            // record's after-type. A target gets the before-type the records
            // agree on, and an unknown type where they differ.
            ControlStmt::ReverseToken(name) => {
                let records = state.tokens.remove(name).ok_or("the token is not live")?;
                for record in &records {
                    for (x, (_, after)) in record {
                        if state.vars.get(x) != Some(after) {
                            return Err("a target changed type since its block");
                        }
                    }
                }
                let targets: BTreeSet<&String> = records.iter().flat_map(Record::keys).collect();
                for x in targets {
                    let current = state.vars[x];
                    let mut befores = records
                        .iter()
                        .map(|record| record.get(x).map_or(current, |(before, _)| *before));
                    let first = befores.next().expect("a token holds a record");
                    let ty = if befores.all(|before| before == first) {
                        first
                    } else {
                        Ty::Unknown
                    };
                    state.vars.insert(x.clone(), ty);
                }
                Ok(vec![state])
            }
            ControlStmt::AbandonToken(name) => {
                state.tokens.remove(name).ok_or("the token is not live")?;
                Ok(vec![state])
            }
            // The tokenless gate: an exact carrier, known, and no promotion.
            ControlStmt::ReverseBlock(block) => {
                for s in &block.body {
                    match s {
                        ReversibleStmt::AddAssign(x, e) | ReversibleStmt::SubAssign(x, e) => {
                            let tx = *state.vars.get(x).ok_or("unbound target")?;
                            if !matches!(tx, Ty::Int | Ty::Rational) {
                                return Err("the tokenless step is not over a known exact carrier");
                            }
                            if sum(tx, expr(&state, e)?) != Some(tx) {
                                return Err("the tokenless step changes carrier");
                            }
                        }
                        ReversibleStmt::If(_) => return Err("statement outside the experiment"),
                    }
                }
                Ok(vec![state])
            }
            _ => Err("statement outside the experiment"),
        }
    }
}

/// The verdict on a program and, where it is admitted, the most states the
/// checker carried at once.
fn typestate(program: &Program, mode: Mode) -> Checked<usize> {
    typestate_with(program, mode, Loops::Equal)
}

fn typestate_with(program: &Program, mode: Mode, loops: Loops) -> Checked<usize> {
    let mut checker = Typestate {
        mode,
        loops,
        widest: 1,
    };
    let mut states = vec![State::default()];
    for top in &program.statements {
        match top {
            TopLevel::Control(stmt) => states = checker.step(states, stmt, None)?,
            _ => return Err("declaration outside the experiment"),
        }
    }
    if mode == Mode::Linear && states.iter().any(|state| !state.tokens.is_empty()) {
        return Err("a token is never used");
    }
    Ok(checker.widest)
}

fn run_x(src: &str) -> Option<Value> {
    let program = parse_program(src).ok()?;
    let mut interp = Interpreter::new();
    interp.run(&program).ok()?;
    interp
        .get_variables()
        .into_iter()
        .find(|(name, _)| name == "x")
        .map(|(_, value)| value)
}

/// What the interpreter does with a program: it fails, or its last step keeps
/// the gate's promise (an exact carrier, unchanged), or it does not.
#[derive(PartialEq)]
enum Run {
    Fails,
    Sound,
    Unsound,
}

fn run(prefix: &str, full: &str) -> Run {
    let (Some(before), Some(after)) = (run_x(prefix), run_x(full)) else {
        return Run::Fails;
    };
    let promoted = discriminant(&before) != discriminant(&after);
    let approximate = matches!(before, Value::Float(_) | Value::Complex(_));
    if promoted || approximate {
        Run::Unsound
    } else {
        Run::Sound
    }
}

#[derive(Default, Debug, PartialEq)]
struct Tally {
    admitted: usize,
    admitted_and_fails: usize,
    admitted_and_unsound: usize,
    /// Admitted by the shipped checker, refused here, and runs correctly.
    lost_sound: usize,
    /// Admitted by the shipped checker, refused here, and fails at run time.
    lost_failing: usize,
    /// Refused by the shipped checker, admitted here.
    gained: usize,
}

#[test]
fn typestate_tokens_against_the_shipped_checker_and_the_interpreter() {
    const MODES: [Mode; 4] = [Mode::Affine, Mode::Linear, Mode::Choice, Mode::Paths];
    let mut shipped = Tally::default();
    let mut tallies: [Tally; 4] = Default::default();
    let mut reasons: [BTreeMap<&'static str, usize>; 4] = Default::default();
    let mut lost_with_failing_twin = 0;
    // The programs the affine variant loses for no run-time reason, and how
    // many of them the choice and the paths variants admit.
    let mut rebinding = (0, 0, 0);
    let mut rebinding_reasons: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut widest = 1;
    // Admitted by the paths variant and refused by the choice variant, with
    // the choice variant's reason.
    let mut paths_only: BTreeMap<&'static str, usize> = BTreeMap::new();
    let programs = reverse_programs::programs();
    let total = programs.len();

    for (prefix, full) in &programs {
        let program = parse_program(full).expect("parses");
        let by_shipped = TypeChecker::new().check_program(&program).is_ok();
        let outcome = run(prefix, full);
        if by_shipped {
            shipped.admitted += 1;
            shipped.admitted_and_fails += usize::from(outcome == Run::Fails);
            shipped.admitted_and_unsound += usize::from(outcome == Run::Unsound);
        }
        let verdicts = MODES.map(|mode| typestate(&program, mode));
        for ((verdict, tally), reasons) in verdicts.iter().zip(&mut tallies).zip(&mut reasons) {
            match verdict {
                Ok(states) => {
                    widest = widest.max(*states);
                    tally.admitted += 1;
                    tally.admitted_and_fails += usize::from(outcome == Run::Fails);
                    tally.admitted_and_unsound += usize::from(outcome == Run::Unsound);
                    tally.gained += usize::from(!by_shipped);
                }
                Err(reason) if by_shipped && outcome == Run::Sound => {
                    tally.lost_sound += 1;
                    *reasons.entry(reason).or_default() += 1;
                }
                Err(_) => tally.lost_failing += usize::from(by_shipped),
            }
        }
        // Each variant after the affine one admits everything the one before
        // it admits (affine, choice, paths), leaving the linear one aside.
        assert!(verdicts[0].is_err() || verdicts[2].is_ok(), "{full}");
        assert!(verdicts[2].is_err() || verdicts[3].is_ok(), "{full}");
        if let (Err(reason), Ok(_)) = (verdicts[2], verdicts[3]) {
            *paths_only.entry(reason).or_default() += 1;
            assert!(!by_shipped, "{full}");
        }
        if by_shipped && outcome == Run::Sound && verdicts[0].is_err() {
            // The same program with the branch taken the other way.
            let swap = |src: &str| {
                src.replace("c == 0", "c == @")
                    .replace("c == 1", "c == 0")
                    .replace("c == @", "c == 1")
            };
            if run(&swap(prefix), &swap(full)) == Run::Fails {
                lost_with_failing_twin += 1;
            } else {
                // A second block binds the token name again in one branch.
                assert!(full.contains("{\n  reversible {\n    x += x"), "{full}");
                rebinding.0 += 1;
                rebinding.1 += usize::from(verdicts[2].is_ok());
                rebinding.2 += usize::from(verdicts[3].is_ok());
                if let Err(reason) = verdicts[2] {
                    *rebinding_reasons.entry(reason).or_default() += 1;
                }
            }
        }
    }
    let [affine, linear, choice, paths] = tallies;
    let [affine_reasons, _, choice_reasons, paths_reasons] = reasons;

    assert_eq!(total, 18_144);
    // Questions 1 and 2: nothing any variant admits is unsound or fails.
    for tally in [&affine, &linear, &choice, &paths] {
        assert_eq!(
            (tally.admitted_and_unsound, tally.admitted_and_fails),
            (0, 0)
        );
    }
    assert_eq!(shipped.admitted_and_unsound, 0);
    // The shipped checker admits 336 programs that fail at run time with a
    // consumed or missing token.
    assert_eq!((shipped.admitted, shipped.admitted_and_fails), (2_092, 336));
    // Question 3. Affine: refuses those 336, and 432 that run correctly here;
    // admits 72 the shipped checker refuses.
    assert_eq!(
        (
            affine.admitted,
            affine.lost_failing,
            affine.lost_sound,
            affine.gained
        ),
        (1_396, 336, 432, 72)
    );
    // Every one of the 432 uses a token after a join the token did not
    // survive. For 336, the same program with the branch taken the other way
    // fails at run time: whether it runs depends on a value the checker cannot
    // see. The other 96 run correctly either way: one branch binds the token
    // name again, to a token of another type.
    assert_eq!(
        affine_reasons,
        BTreeMap::from([("the token is not live", 432)])
    );
    assert_eq!(lost_with_failing_twin, 336);
    // Linear: a token that is never used is refused, which is most programs.
    assert_eq!(
        (
            linear.admitted,
            linear.lost_failing,
            linear.lost_sound,
            linear.gained
        ),
        (204, 336, 1_552, 0)
    );
    // Question 4. Choice: admits all 96, and nothing else changes. What it
    // still refuses of the shipped checker's sound programs is exactly the
    // 336 that depend on a value the checker cannot see.
    assert_eq!(rebinding, (96, 96, 96));
    assert_eq!(
        (
            choice.admitted,
            choice.lost_failing,
            choice.lost_sound,
            choice.gained
        ),
        (1_492, 336, 336, 72)
    );
    assert_eq!(
        choice_reasons,
        BTreeMap::from([("the token is not live", 336)])
    );
    // Question 5. Paths: admits 36 more, none of which the shipped checker
    // admits. In each, the records of a choice disagree about the type before
    // the block, so the choice variant no longer knows the target's type after
    // `reverse tok`. It never carried more than two states here.
    assert_eq!(
        (
            paths.admitted,
            paths.lost_failing,
            paths.lost_sound,
            paths.gained
        ),
        (1_528, 336, 336, 108)
    );
    assert_eq!(paths_reasons, choice_reasons);
    assert_eq!(
        paths_only,
        BTreeMap::from([("the tokenless step is not over a known exact carrier", 36)])
    );
    assert_eq!(widest, 2);
}

/// Loop programs for ADR-0020 D5. Each entry is the kind of loop body and, for
/// 0, 1 and 2 turns of the loop, the program without its last step and the
/// whole program. A checker cannot see the number of turns, so its verdict is
/// the same for all three, and a program family is *good* only if all three run
/// and keep the tokenless gate's promise.
fn loop_programs() -> Vec<(&'static str, [(String, String); 3])> {
    let mut bodies: Vec<(&'static str, String)> = vec![
        ("nothing", String::new()),
        ("reverse", "  reverse tok\n".into()),
        ("abandon", "  abandon tok\n".into()),
        (
            "reverse in a branch",
            "  if c == 0 {\n    reverse tok\n  }\n".into(),
        ),
    ];
    for k in ["1", "1/2"] {
        let block = format!("  reversible {{\n    x += {k}\n  }} -> tok\n");
        bodies.push(("bind and leave", block.clone()));
        bodies.push(("bind and reverse", format!("{block}  reverse tok\n")));
        bodies.push(("bind and abandon", format!("{block}  abandon tok\n")));
        bodies.push(("reverse and bind", format!("  reverse tok\n{block}")));
        bodies.push((
            "bind in a branch",
            format!("  if c == 0 {{\n    reversible {{\n      x += {k}\n    }} -> tok\n  }}\n"),
        ));
    }
    let inits = ["x = 1", "x = 1/2"];
    // A block before the loop, so that a token is live at its head.
    let before = [
        "",
        "reversible {\n  x += 1\n} -> tok\n",
        "reversible {\n  x += 1/2\n} -> tok\n",
    ];
    let after = ["", "reverse tok\n", "abandon tok\n"];
    let finals = ["1", "1/2"];

    let mut out = Vec::new();
    for init in inits {
        for pre in before {
            for (kind, body) in &bodies {
                for post in after {
                    for k in finals {
                        let family = [0, 1, 2].map(|turns| {
                            let prefix = format!(
                                "c = 0\ni = 0\n{init}\n{pre}while i < {turns} {{\n{body}  \
                                 i = i + 1\n}}\n{post}"
                            );
                            let full = format!("{prefix}reverse {{\n  x += {k}\n}}\n");
                            (prefix, full)
                        });
                        out.push((*kind, family));
                    }
                }
            }
        }
    }
    out
}

/// Per kind of loop body: families, families that are good, and for the shipped
/// checker and each loop rule the families admitted and the admitted families
/// that are not good.
#[derive(Default, Debug, PartialEq, Clone, Copy)]
struct LoopTally {
    families: usize,
    good: usize,
    shipped: (usize, usize),
    equal: (usize, usize),
    meet: (usize, usize),
}

#[test]
fn loop_rules_against_the_shipped_checker_and_the_interpreter() {
    let mut by_kind: BTreeMap<&'static str, LoopTally> = BTreeMap::new();
    let mut refused_good: [BTreeMap<&'static str, usize>; 2] = Default::default();
    let families = loop_programs();
    let total = families.len();
    // Families the shipped checker admits that are not good, by whether some
    // number of turns breaks the gate's promise and whether some number fails.
    let mut shipped_bad: BTreeMap<(bool, bool), usize> = BTreeMap::new();

    for (kind, family) in &families {
        let outcomes: Vec<Run> = family.iter().map(|(p, f)| run(p, f)).collect();
        let good = outcomes.iter().all(|o| *o == Run::Sound);
        let programs: Vec<Program> = family
            .iter()
            .map(|(_, full)| parse_program(full).expect("parses"))
            .collect();
        // No checker here looks at the bound of the loop.
        let verdict = |check: &dyn Fn(&Program) -> Checked<()>| {
            let verdicts: Vec<Checked<()>> = programs.iter().map(check).collect();
            assert!(
                verdicts.iter().all(|v| *v == verdicts[0]),
                "{}",
                family[2].1
            );
            verdicts[0]
        };
        let shipped = verdict(&|p| {
            TypeChecker::new()
                .check_program(p)
                .map_err(|_| "refused by the shipped checker")
        });
        let equal = verdict(&|p| typestate_with(p, Mode::Choice, Loops::Equal).map(|_| ()));
        let meet = verdict(&|p| typestate_with(p, Mode::Choice, Loops::Meet).map(|_| ()));
        // The meet rule admits everything the equality rule admits.
        assert!(equal.is_err() || meet.is_ok(), "{}", family[2].1);

        if shipped.is_ok() && !good {
            let unsound = outcomes.contains(&Run::Unsound);
            let fails = outcomes.contains(&Run::Fails);
            *shipped_bad.entry((unsound, fails)).or_default() += 1;
        }
        let tally = by_kind.entry(kind).or_default();
        tally.families += 1;
        tally.good += usize::from(good);
        for (verdict, count) in [
            (shipped, &mut tally.shipped),
            (equal, &mut tally.equal),
            (meet, &mut tally.meet),
        ] {
            if verdict.is_ok() {
                count.0 += 1;
                count.1 += usize::from(!good);
            }
        }
        for (verdict, reasons) in [equal, meet].into_iter().zip(&mut refused_good) {
            if let (Err(reason), true) = (verdict, good) {
                *reasons.entry(reason).or_default() += 1;
            }
        }
    }

    let row = |families, good, shipped, equal, meet| LoopTally {
        families,
        good,
        shipped,
        equal,
        meet,
    };
    assert_eq!(total, 504);
    // 1. Both rules are sound here: no family either admits goes wrong for 0,
    //    1 or 2 turns (the second number of each pair is 0).
    // 2. The shipped checker admits 376 families and 204 of them go wrong.
    // 3. Equality admits 125 of the 193 good families, the meet 173.
    assert_eq!(
        by_kind,
        BTreeMap::from([
            ("nothing", row(36, 23, (29, 6), (23, 0), (23, 0))),
            ("reverse", row(36, 0, (24, 24), (0, 0), (0, 0))),
            ("abandon", row(36, 0, (29, 29), (0, 0), (0, 0))),
            ("reverse in a branch", row(36, 0, (24, 24), (0, 0), (0, 0))),
            ("bind and leave", row(72, 46, (59, 16), (27, 0), (40, 0))),
            ("bind and reverse", row(72, 20, (42, 28), (6, 0), (20, 0))),
            ("bind and abandon", row(72, 20, (59, 39), (5, 0), (18, 0))),
            ("reverse and bind", row(72, 38, (51, 22), (32, 0), (32, 0))),
            ("bind in a branch", row(72, 46, (59, 16), (32, 0), (40, 0))),
        ])
    );
    let sum = |f: &dyn Fn(&LoopTally) -> (usize, usize)| {
        by_kind
            .values()
            .map(f)
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    };
    assert_eq!(sum(&|t| (t.families, t.good)), (504, 193));
    assert_eq!(sum(&|t| t.shipped), (376, 204));
    assert_eq!(sum(&|t| t.equal), (125, 0));
    assert_eq!(sum(&|t| t.meet), (173, 0));
    // Of the 204, 192 fail at run time for some number of turns (a token that
    // is used up, or was never bound), 10 break the tokenless gate's promise
    // and 2 do both. The 12 are hole H28: the shipped checker takes a
    // variable's type from the loop body even when the loop may not run.
    assert_eq!(
        shipped_bad,
        BTreeMap::from([((false, true), 192), ((true, false), 10), ((true, true), 2)])
    );
    // 4. What each rule refuses although it is good. Equality refuses 66
    //    families because the body leaves a token behind or binds one of
    //    another type. The meet refuses none for a token reason: all 20 turn on
    //    a variable whose type depends on how often the loop runs.
    let [equal_refused, meet_refused] = refused_good;
    assert_eq!(
        equal_refused,
        BTreeMap::from([
            ("a recorded step over an unknown type", 2),
            ("the loop body changes which tokens are live", 66),
        ])
    );
    assert_eq!(
        meet_refused,
        BTreeMap::from([
            ("a recorded step over an unknown type", 10),
            ("a target changed type since its block", 6),
            ("the tokenless step is not over a known exact carrier", 4),
        ])
    );
}
