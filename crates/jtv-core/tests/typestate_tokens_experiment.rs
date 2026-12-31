// SPDX-License-Identifier: MPL-2.0
//
// Experiment for ADR-0020 (typestate reversal tokens): a small prototype of the
// rules and of the alternatives that were measured and not chosen. The rules
// that were chosen are now the shipped checker's (`typechecker.rs`), and this
// file requires the two to agree on every program here. The prototype was
// written first and shares no code with the checker, so it serves as a second
// opinion on it.
//
// A token has a type: `Tok[x: A => B]` says the block took `x` from type A to
// type B. `reverse tok` needs `x` to have type B, gives it type A and uses the
// token up. Where two paths meet, a token is live only if both paths leave it
// live.
//
// The first test runs the 33,696 programs of `reverse_gate_soundness.rs` in
// five variants:
//
//   * affine: a token may be dropped (never reversed, or live on one path only);
//   * linear: a token must be used exactly once on every path;
//   * choice: affine, and a token live on both paths with different records
//     keeps both, as `Tok[r1 | r2]` (the owner's choice for ADR-0020 D4,
//     2026-12-25);
//   * settled: choice, and a token is reversed or abandoned before its name is
//     used again and on both sides of a branch or neither (the owner's choice
//     for ADR-0023 D5, 2026-12-30, and what the shipped checker does);
//   * paths: affine, and nothing is merged where paths meet. Measured for
//     comparison only.
//
// No program any variant admits breaks the tokenless gate's promise or fails
// at run time. The ADR also compares the variants with the checker as it was
// before these rules, which cannot be repeated here.
//
// The second test measures two rules for loops (ADR-0020 D5) over 504 families
// of loop programs, each run for 0, 1 and 2 turns of the loop:
//
//   * equal: the tokens live at the end of the body are those live at its
//     head (D5, the owner's choice of 2026-12-25, and what the shipped checker
//     does);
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

#[path = "support/budget.rs"]
mod budget;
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
    /// Choice, and a token has to be settled before its name is used again:
    /// paths that disagree about which tokens are live are refused.
    Settled,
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
        if self.mode == Mode::Settled && !a.tokens.keys().eq(b.tokens.keys()) {
            return Err("a token is live on one path only");
        }
        let mut tokens = BTreeMap::new();
        for (name, left) in a.tokens {
            let Some(right) = b.tokens.get(&name) else {
                continue;
            };
            if left == *right {
                tokens.insert(name, left);
            } else if matches!(self.mode, Mode::Choice | Mode::Settled) {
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
    /// records with `+=` or `-=`. An assignment there may not change the type of a recorded target.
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
                        return Err("a branch assignment changes a recorded target's type");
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
                        && matches!(self.mode, Mode::Linear | Mode::Settled)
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
/// The shipped checker's verdict, with the receipt budget the program needs
/// (ADR-0023). The variants say nothing about sizes.
fn shipped(program: &Program) -> Result<(), jtv_core::JtvError> {
    TypeChecker::new().check_program(&budget::fill(program.clone()))
}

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

type PathsOnly = BTreeMap<&'static str, usize>;

/// Checks and runs some of the programs. Gives how many each variant admitted,
/// the most states carried, and why the choice variant refused what the paths
/// variant admitted.
fn compare_variants(programs: &[(String, String)]) -> ([usize; 5], usize, PathsOnly) {
    const MODES: [Mode; 5] = [
        Mode::Affine,
        Mode::Linear,
        Mode::Choice,
        Mode::Paths,
        Mode::Settled,
    ];
    let mut admitted = [0; 5];
    let mut widest = 1;
    let mut paths_only = PathsOnly::new();

    for (prefix, full) in programs {
        let program = parse_program(full).expect("parses");
        let verdicts = MODES.map(|mode| typestate(&program, mode));
        let shipped = shipped(&program);
        assert_eq!(
            shipped.is_ok(),
            verdicts[4].is_ok(),
            "the checker says {shipped:?}, the prototype {:?}:\n{full}",
            verdicts[4]
        );
        for (verdict, admitted) in verdicts.iter().zip(&mut admitted) {
            if let Ok(states) = verdict {
                widest = widest.max(*states);
                *admitted += 1;
            }
        }
        // Nothing any variant admits is unsound or fails.
        if verdicts.iter().any(Result::is_ok) {
            assert!(run(prefix, full) == Run::Sound, "{full}");
        }
        // Each variant after the affine one admits everything the one before
        // it admits (affine, choice, paths), leaving the linear one aside.
        assert!(verdicts[0].is_err() || verdicts[2].is_ok(), "{full}");
        assert!(verdicts[2].is_err() || verdicts[3].is_ok(), "{full}");
        // The settled variant only refuses more than the choice variant, and
        // still admits all the linear one does.
        assert!(verdicts[4].is_err() || verdicts[2].is_ok(), "{full}");
        assert!(verdicts[1].is_err() || verdicts[4].is_ok(), "{full}");
        if let (Err(reason), Ok(_)) = (verdicts[2], verdicts[3]) {
            *paths_only.entry(reason).or_default() += 1;
        }
    }
    (admitted, widest, paths_only)
}

#[test]
fn the_shipped_checker_is_the_settled_variant() {
    let programs = reverse_programs::programs();
    let parts = std::thread::scope(|scope| {
        let parts = programs.chunks(programs.len().div_ceil(4));
        let runs: Vec<_> = parts
            .map(|part| scope.spawn(|| compare_variants(part)))
            .collect();
        let done = runs
            .into_iter()
            .map(|run| run.join().expect("no disagreement"));
        done.collect::<Vec<_>>()
    });
    let admitted = [0, 1, 2, 3, 4].map(|i| parts.iter().map(|p| p.0[i]).sum::<usize>());
    let widest = parts.iter().map(|p| p.1).max().expect("four parts");
    let mut paths_only = PathsOnly::new();
    for (reason, n) in parts.into_iter().flat_map(|p| p.2) {
        *paths_only.entry(reason).or_default() += n;
    }

    assert_eq!(programs.len(), 33_696);
    // Affine, linear, choice, paths, settled.
    assert_eq!(admitted, [2_692, 980, 2_956, 3_076, 1_804]);
    // The 120 programs only the paths variant admits: the records of a choice may
    // disagree about the type before the block or after it. The choice variant then no
    // longer knows the type of the target, or refuses the reversal. It never carried
    // more than two states here.
    assert_eq!(
        paths_only,
        BTreeMap::from([
            ("a target changed type since its block", 24),
            ("the tokenless step is not over a known exact carrier", 96),
        ])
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

/// Per kind of loop body: families, families that are good, and families each
/// loop rule admits.
#[derive(Default, Debug, PartialEq, Clone, Copy)]
struct LoopTally {
    families: usize,
    good: usize,
    equal: usize,
    meet: usize,
}

#[test]
fn the_shipped_checker_has_the_equality_rule_for_loops() {
    let mut by_kind: BTreeMap<&'static str, LoopTally> = BTreeMap::new();
    let mut refused_good: [BTreeMap<&'static str, usize>; 2] = Default::default();
    let families = loop_programs();
    let total = families.len();
    let mut settled_families = 0;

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
        let shipped = verdict(&|p| shipped(p).map_err(|_| "refused by the shipped checker"));
        let settled = verdict(&|p| typestate_with(p, Mode::Settled, Loops::Equal).map(|_| ()));
        let equal = verdict(&|p| typestate_with(p, Mode::Choice, Loops::Equal).map(|_| ()));
        let meet = verdict(&|p| typestate_with(p, Mode::Choice, Loops::Meet).map(|_| ()));
        // The meet rule admits everything the equality rule admits.
        assert!(equal.is_err() || meet.is_ok(), "{}", family[2].1);

        assert_eq!(shipped.is_ok(), settled.is_ok(), "{}", family[2].1);
        // Settling tokens only refuses more.
        assert!(settled.is_err() || equal.is_ok(), "{}", family[2].1);
        settled_families += usize::from(settled.is_ok());
        // Both rules are sound here: a family either admits is good, that is,
        // it runs for 0, 1 and 2 turns and keeps the gate's promise.
        assert!(good || (equal.is_err() && meet.is_err()), "{}", family[2].1);
        let tally = by_kind.entry(kind).or_default();
        tally.families += 1;
        tally.good += usize::from(good);
        tally.equal += usize::from(equal.is_ok());
        tally.meet += usize::from(meet.is_ok());
        for (verdict, reasons) in [equal, meet].into_iter().zip(&mut refused_good) {
            if let (Err(reason), true) = (verdict, good) {
                *reasons.entry(reason).or_default() += 1;
            }
        }
    }

    let row = |families, good, equal, meet| LoopTally {
        families,
        good,
        equal,
        meet,
    };
    assert_eq!(total, 504);
    // Equality admits 125 of the 193 good families, the meet 173.
    assert_eq!(
        by_kind,
        BTreeMap::from([
            ("nothing", row(36, 23, 23, 23)),
            ("reverse", row(36, 0, 0, 0)),
            ("abandon", row(36, 0, 0, 0)),
            ("reverse in a branch", row(36, 0, 0, 0)),
            ("bind and leave", row(72, 46, 27, 40)),
            ("bind and reverse", row(72, 20, 6, 20)),
            ("bind and abandon", row(72, 20, 5, 18)),
            ("reverse and bind", row(72, 38, 32, 32)),
            ("bind in a branch", row(72, 46, 32, 40)),
        ])
    );
    let sum = |f: &dyn Fn(&LoopTally) -> usize| by_kind.values().map(f).sum::<usize>();
    assert_eq!(
        [sum(&|t| t.good), sum(&|t| t.equal), sum(&|t| t.meet)],
        [193, 125, 173]
    );
    // Of the 125, those that also settle their tokens (ADR-0023 D5).
    assert_eq!(settled_families, 66);
    // What each rule refuses although it is good. Equality refuses 66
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
