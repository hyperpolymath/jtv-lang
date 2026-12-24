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
// paths meet, a token is live only if both paths leave it live with the same
// type.
//
// This file runs the prototype over the 18,144 programs of
// `reverse_gate_soundness.rs` in two variants and compares it with the shipped
// checker and with what the interpreter does:
//
//   * affine: a token may be dropped (never reversed, or live on one path only);
//   * linear: a token must be used exactly once on every path.
//
// The questions, and what the numbers pinned below answer:
//
//   1. Is the rule sound on these programs? Yes: no program either variant
//      admits breaks the tokenless gate's promise.
//   2. Does it rule out run-time token failures? Yes: every program either
//      variant admits runs. The shipped checker admits programs that then
//      fail with "token already consumed".
//   3. What does it cost? The affine variant refuses programs the shipped
//      checker admits and that run correctly; the counts are below.

use jtv_core::ast::{
    ControlExpr, ControlStmt, DataExpr, Expr, Number, Program, ReversibleStmt, TopLevel,
};
use jtv_core::{number::Value, parser::parse_program, Interpreter, TypeChecker};
use std::collections::BTreeMap;
use std::mem::discriminant;

#[path = "support/reverse_programs.rs"]
mod reverse_programs;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

/// `Tok[x: before => after, ...]`.
type TokenType = BTreeMap<String, (Ty, Ty)>;

#[derive(Clone, PartialEq, Debug, Default)]
struct State {
    vars: BTreeMap<String, Ty>,
    tokens: BTreeMap<String, TokenType>,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Affine,
    Linear,
}

type Verdict = Result<(), &'static str>;

struct Typestate {
    mode: Mode,
    state: State,
}

impl Typestate {
    fn expr(&self, e: &DataExpr) -> Result<Ty, &'static str> {
        match e {
            DataExpr::Number(Number::Int(_)) => Ok(Ty::Int),
            DataExpr::Number(Number::Float(_)) => Ok(Ty::Float),
            DataExpr::Number(Number::Rational(_, _)) => Ok(Ty::Rational),
            DataExpr::Identifier(name) => {
                self.state.vars.get(name).copied().ok_or("unbound variable")
            }
            DataExpr::Add(a, b) => sum(self.expr(a)?, self.expr(b)?).ok_or("no such sum"),
            _ => Err("expression outside the experiment"),
        }
    }

    fn condition(&self, c: &ControlExpr) -> Verdict {
        match c {
            ControlExpr::Comparison(a, _, b) => {
                self.expr(a)?;
                self.expr(b)?;
                Ok(())
            }
            _ => Err("condition outside the experiment"),
        }
    }

    /// Where two paths meet. A variable keeps a type both paths agree on. A
    /// token stays live only if both paths leave it live with the same type;
    /// the linear variant refuses the program otherwise.
    fn join(&mut self, a: State, b: State) -> Verdict {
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
        let tokens = a
            .tokens
            .into_iter()
            .filter(|(name, ty)| b.tokens.get(name) == Some(ty))
            .collect();
        self.state = State { vars, tokens };
        Ok(())
    }

    fn branch(
        &mut self,
        then: &[ControlStmt],
        other: Option<&[ControlStmt]>,
        recorded: Option<&[String]>,
    ) -> Verdict {
        let before = self.state.clone();
        self.stmts(then, recorded)?;
        let after_then = std::mem::replace(&mut self.state, before);
        self.stmts(other.unwrap_or(&[]), recorded)?;
        let after_else = self.state.clone();
        self.join(after_then, after_else)
    }

    fn stmts(&mut self, stmts: &[ControlStmt], recorded: Option<&[String]>) -> Verdict {
        stmts.iter().try_for_each(|s| self.stmt(s, recorded))
    }

    /// `recorded` is set inside a token-bound block: the targets the block
    /// records. An assignment there is run but not recorded, so `reverse tok`
    /// does not undo it, and it may not change the type of a recorded target.
    fn stmt(&mut self, stmt: &ControlStmt, recorded: Option<&[String]>) -> Verdict {
        match stmt {
            ControlStmt::Assignment(a) => {
                let ty = match &a.value {
                    Expr::Data(e) => self.expr(e)?,
                    Expr::Control(_) => return Err("assignment outside the experiment"),
                };
                if let Some(targets) = recorded {
                    if targets.contains(&a.target) && self.state.vars.get(&a.target) != Some(&ty) {
                        return Err("an unrecorded assignment changes a recorded target's type");
                    }
                }
                self.state.vars.insert(a.target.clone(), ty);
                Ok(())
            }
            ControlStmt::If(i) => {
                self.condition(&i.condition)?;
                self.branch(&i.then_branch, i.else_branch.as_deref(), recorded)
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
                let before = self.state.vars.clone();
                for s in &block.body {
                    match s {
                        ReversibleStmt::AddAssign(x, e) | ReversibleStmt::SubAssign(x, e) => {
                            let tx = *self.state.vars.get(x).ok_or("unbound target")?;
                            let te = self.expr(e)?;
                            if tx == Ty::Unknown || te == Ty::Unknown {
                                return Err("a recorded step over an unknown type");
                            }
                            let result = sum(tx, te).ok_or("no such sum")?;
                            self.state.vars.insert(x.clone(), result);
                        }
                        ReversibleStmt::If(i) => {
                            self.condition(&i.condition)?;
                            self.branch(&i.then_branch, i.else_branch.as_deref(), Some(&targets))?;
                        }
                    }
                }
                let Some(name) = &block.token_binding else {
                    return Ok(());
                };
                let token: TokenType = targets
                    .iter()
                    .map(|x| (x.clone(), (before[x], self.state.vars[x])))
                    .collect();
                if self.state.tokens.insert(name.clone(), token).is_some()
                    && self.mode == Mode::Linear
                {
                    return Err("a live token is bound again");
                }
                Ok(())
            }
            ControlStmt::ReverseToken(name) => {
                let token = self
                    .state
                    .tokens
                    .remove(name)
                    .ok_or("the token is not live")?;
                for (x, (before, after)) in token {
                    if self.state.vars.get(&x) != Some(&after) {
                        return Err("a target changed type since its block");
                    }
                    self.state.vars.insert(x, before);
                }
                Ok(())
            }
            ControlStmt::AbandonToken(name) => self
                .state
                .tokens
                .remove(name)
                .map(|_| ())
                .ok_or("the token is not live"),
            // The tokenless gate: an exact carrier, known, and no promotion.
            ControlStmt::ReverseBlock(block) => block.body.iter().try_for_each(|s| match s {
                ReversibleStmt::AddAssign(x, e) | ReversibleStmt::SubAssign(x, e) => {
                    let tx = *self.state.vars.get(x).ok_or("unbound target")?;
                    if !matches!(tx, Ty::Int | Ty::Rational) {
                        return Err("the tokenless step is not over a known exact carrier");
                    }
                    if sum(tx, self.expr(e)?) != Some(tx) {
                        return Err("the tokenless step changes carrier");
                    }
                    Ok(())
                }
                ReversibleStmt::If(_) => Err("statement outside the experiment"),
            }),
            _ => Err("statement outside the experiment"),
        }
    }
}

fn typestate(program: &Program, mode: Mode) -> Verdict {
    let mut checker = Typestate {
        mode,
        state: State::default(),
    };
    for top in &program.statements {
        match top {
            TopLevel::Control(stmt) => checker.stmt(stmt, None)?,
            _ => return Err("declaration outside the experiment"),
        }
    }
    if mode == Mode::Linear && !checker.state.tokens.is_empty() {
        return Err("a token is never used");
    }
    Ok(())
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
    let mut shipped = Tally::default();
    let mut affine = Tally::default();
    let mut linear = Tally::default();
    let mut reasons: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut lost_with_failing_twin = 0;
    let mut lost_rebinding = 0;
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
        for (mode, tally) in [(Mode::Affine, &mut affine), (Mode::Linear, &mut linear)] {
            match typestate(&program, mode) {
                Ok(()) => {
                    tally.admitted += 1;
                    tally.admitted_and_fails += usize::from(outcome == Run::Fails);
                    tally.admitted_and_unsound += usize::from(outcome == Run::Unsound);
                    tally.gained += usize::from(!by_shipped);
                }
                Err(reason) => {
                    if by_shipped {
                        if outcome == Run::Sound {
                            tally.lost_sound += 1;
                            if mode == Mode::Affine {
                                *reasons.entry(reason).or_default() += 1;
                                // The same program with the branch taken the
                                // other way.
                                let swap = |src: &str| {
                                    src.replace("c == 0", "c == @")
                                        .replace("c == 1", "c == 0")
                                        .replace("c == @", "c == 1")
                                };
                                let twin = run(&swap(prefix), &swap(full));
                                if twin == Run::Fails {
                                    lost_with_failing_twin += 1;
                                } else {
                                    assert!(twin == Run::Sound, "{full}");
                                    // A second block binds the token name
                                    // again in one branch.
                                    lost_rebinding +=
                                        usize::from(full.contains("{\n  reversible {\n    x += x"));
                                }
                            }
                        } else {
                            tally.lost_failing += 1;
                        }
                    }
                }
            }
        }
    }

    assert_eq!(total, 18_144);
    // Questions 1 and 2: nothing either variant admits is unsound or fails.
    assert_eq!(
        (affine.admitted_and_unsound, affine.admitted_and_fails),
        (0, 0)
    );
    assert_eq!(
        (linear.admitted_and_unsound, linear.admitted_and_fails),
        (0, 0)
    );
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
    assert_eq!(reasons, BTreeMap::from([("the token is not live", 432)]));
    assert_eq!((lost_with_failing_twin, lost_rebinding), (336, 96));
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
}
