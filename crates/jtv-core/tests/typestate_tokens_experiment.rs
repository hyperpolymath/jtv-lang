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
    let mut checker = Typestate { mode, widest: 1 };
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
