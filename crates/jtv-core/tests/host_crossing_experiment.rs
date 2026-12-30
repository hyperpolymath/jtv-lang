// SPDX-License-Identifier: MPL-2.0
//
// Experiment for ADR-0022 D2: host values enter only by a visible crossing.
// JtV has no crossing today. This file spells one with ordinary calls and puts
// a small prototype gate in front of the real interpreter:
//
//   * `host_in()` asks the host, which answers as it likes;
//   * `cross(h)` lets a host value in and writes it on the receipt;
//   * `check_part(v, 4, h)` lets it in only if it is `v / 4` (D6), with nothing
//     on the receipt.
//
// The rule is that of `theory/agda/src/Jtv/HostCrossing.agda`: nothing else that
// JtV computes, and no condition, may read a host value. Two gates apply it:
//
//   * fixed: a variable that is ever given a host value is the host's throughout
//     (as in the Agda model);
//   * flow: a variable is the host's only while it holds a host value.
//
// Every program is run with one host, then again with other hosts and the first
// run's receipt. `total` and `x` must come out the same whenever both runs
// finish. A wrong answer to `check_part` stops the run.

use jtv_core::ast::*;
use jtv_core::number::Value;
use jtv_core::{parse_program, Interpreter};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

const PRELUDE: &str = "fn check_part(v: Int, d: Int, q: Int): Int {
  w = q
  p = 1
  while p < d {
    w = w + w
    p = p + p
  }
  rest = v + -w
  ok = 0
  if 0 <= v { if 0 <= rest { if rest < d { ok = 1 } } }
  if v < 0 { if rest <= 0 { if -d < rest { ok = 1 } } }
  if ok == 0 { return 9223372036854775807 + 1 }
  return q
}
total = 100
x = 1
h = host_in()
";

const STEPS: [&str; 14] = [
    "total = total + h",
    "total = total + x",
    "x = h",
    "x = cross(h)",
    "x = check_part(total, 4, h)",
    "h = host_in()",
    "h = total",
    "x = 5",
    "if h < 3 {\n x = 1\n}",
    "if x < 3 {\n total = total + 1\n}",
    "reversible {\n total += x\n} -> t\nreverse t",
    "reversible {\n total += h\n} -> t\nreverse t",
    "n = 0\nwhile n < 2 {\n total = total + x\n n = n + 1\n}",
    "if h < 3 {\n h = 1\n}",
];

// ----- the gates -----

type Hosts = BTreeSet<String>;
struct Refused;

#[derive(Clone, Copy, PartialEq)]
enum Gate {
    Fixed,
    Flow,
}

/// Does the expression hold a host value? Refuses a crossing inside a sum's
/// arguments that would hide a host value from the rule.
fn is_host(hosts: &Hosts, e: &DataExpr) -> Result<bool, Refused> {
    Ok(match e {
        DataExpr::Identifier(name) => hosts.contains(name),
        DataExpr::Add(a, b) => is_host(hosts, a)? | is_host(hosts, b)?,
        DataExpr::Negate(a) => is_host(hosts, a)?,
        DataExpr::FunctionCall(call) => match (call.name.as_str(), call.args.as_slice()) {
            ("host_in", []) => true,
            ("cross", [_]) => false,
            ("check_part", [v, d, _]) => {
                if is_host(hosts, v)? || is_host(hosts, d)? {
                    return Err(Refused);
                }
                false
            }
            _ => return Err(Refused),
        },
        DataExpr::Number(_) => false,
        _ => return Err(Refused),
    })
}

fn own_condition(hosts: &Hosts, c: &ControlExpr) -> Result<(), Refused> {
    match c {
        ControlExpr::Comparison(a, _, b) if !is_host(hosts, a)? && !is_host(hosts, b)? => Ok(()),
        _ => Err(Refused),
    }
}

impl Gate {
    fn block(self, hosts: &mut Hosts, body: &[ControlStmt]) -> Result<(), Refused> {
        body.iter().try_for_each(|s| self.stmt(hosts, s))
    }

    fn stmt(self, hosts: &mut Hosts, s: &ControlStmt) -> Result<(), Refused> {
        match s {
            ControlStmt::Assignment(a) => {
                let Expr::Data(value) = &a.value else {
                    return Err(Refused);
                };
                let host = is_host(hosts, value)?;
                match self {
                    // `h` is declared the host's; no other name may hold one.
                    Gate::Fixed if host && !hosts.contains(&a.target) => return Err(Refused),
                    Gate::Fixed => {}
                    Gate::Flow if host => {
                        hosts.insert(a.target.clone());
                    }
                    Gate::Flow => {
                        hosts.remove(&a.target);
                    }
                }
                Ok(())
            }
            ControlStmt::If(i) => {
                own_condition(hosts, &i.condition)?;
                let mut other = hosts.clone();
                self.block(hosts, &i.then_branch)?;
                self.block(&mut other, i.else_branch.as_deref().unwrap_or(&[]))?;
                hosts.append(&mut other);
                Ok(())
            }
            ControlStmt::While(w) => loop {
                // Go round until the host's variables at the head settle.
                own_condition(hosts, &w.condition)?;
                let mut after = hosts.clone();
                self.block(&mut after, &w.body)?;
                let before = hosts.len();
                hosts.append(&mut after);
                if hosts.len() == before {
                    return Ok(());
                }
            },
            ControlStmt::ReversibleBlock(b) => {
                for step in &b.body {
                    match step {
                        ReversibleStmt::AddAssign(_, e) if !is_host(hosts, e)? => {}
                        _ => return Err(Refused),
                    }
                }
                Ok(())
            }
            ControlStmt::ReverseToken(_) => Ok(()),
            _ => Err(Refused),
        }
    }

    fn admits(self, program: &Program) -> bool {
        let mut hosts = Hosts::new();
        if self == Gate::Fixed {
            hosts.insert("h".into());
        }
        program.statements.iter().all(|top| match top {
            TopLevel::Control(s) => self.stmt(&mut hosts, s).is_ok(),
            TopLevel::Function(f) => f.name == "check_part",
            _ => false,
        }) && !(hosts.contains("total") || hosts.contains("x"))
    }
}

// ----- the runs -----

/// Runs the program with a host that gives `answers` in turn. With a receipt,
/// `cross` takes its values from there; without one it writes them down.
fn run(
    program: &Program,
    answers: [i64; 2],
    receipt: Option<&[Value]>,
) -> Option<([Value; 2], Vec<Value>)> {
    let mut interp = Interpreter::new();
    let calls = Arc::new(Mutex::new(0));
    interp.register_coproc_impl("host_in", move |_| {
        let mut n = calls.lock().unwrap();
        *n += 1;
        Ok(Value::Int(answers[(*n - 1) % 2]))
    });
    let written = Arc::new(Mutex::new(Vec::new()));
    let (log, replay) = (Arc::clone(&written), receipt.map(<[Value]>::to_vec));
    interp.register_coproc_impl("cross", move |args| {
        let mut log = log.lock().unwrap();
        let value = match &replay {
            Some(r) => r.get(log.len()).cloned().unwrap_or_else(|| args[0].clone()),
            None => args[0].clone(),
        };
        log.push(value.clone());
        Ok(value)
    });
    interp.run(program).ok()?;
    let end = [
        interp.get_variable("total").ok()?,
        interp.get_variable("x").ok()?,
    ];
    let log = written.lock().unwrap().clone();
    Some((end, log))
}

/// 25 is the right answer to `100 / 4`.
const HOSTS: [[i64; 2]; 5] = [[25, 25], [25, 2], [2, 25], [7, 7], [26, 1]];

/// Whether two hosts can make a difference that the receipt does not account
/// for, and how many pairs of finished runs were compared.
fn host_matters(program: &Program) -> (bool, usize) {
    let (mut differs, mut pairs) = (false, 0);
    for first in HOSTS {
        let Some((end, log)) = run(program, first, None) else {
            continue;
        };
        for other in HOSTS.into_iter().filter(|o| *o != first) {
            if let Some((end2, log2)) = run(program, other, Some(&log)) {
                pairs += 1;
                differs |= end != end2 || log != log2;
            }
        }
    }
    (differs, pairs)
}

#[test]
fn an_admitted_program_cannot_be_swayed_by_the_host() {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut add = |name, n| *count.entry(name).or_default() += n;
    for i in 0..STEPS.len().pow(3) {
        let n = STEPS.len();
        let steps = [STEPS[i / (n * n)], STEPS[i / n % n], STEPS[i % n]];
        let source = format!("{PRELUDE}{}\n", steps.join("\n"));
        let program = parse_program(&source).expect("the generated programs parse");
        let (differs, pairs) = host_matters(&program);
        add("programs", 1);
        add("swayed", usize::from(differs));
        for (gate, admitted, idle) in [
            (
                Gate::Fixed,
                "fixed admits",
                "fixed admits, nothing compared",
            ),
            (Gate::Flow, "flow admits", "flow admits, nothing compared"),
        ] {
            if gate.admits(&program) {
                assert!(
                    !differs,
                    "admitted, but the host changes the result:\n{source}"
                );
                add(admitted, 1);
                add(idle, usize::from(pairs == 0));
            }
        }
        if Gate::Fixed.admits(&program) {
            assert!(
                Gate::Flow.admits(&program),
                "fixed admits more than flow:\n{source}"
            );
        }
    }
    // The figures ADR-0022 quotes.
    let expected = [
        ("fixed admits", 729),
        ("fixed admits, nothing compared", 32),
        ("flow admits", 940),
        ("flow admits, nothing compared", 43),
        ("programs", 2744),
        ("swayed", 800),
    ];
    assert_eq!(count, BTreeMap::from(expected));
}
