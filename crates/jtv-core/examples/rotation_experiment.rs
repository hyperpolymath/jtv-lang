// SPDX-License-Identifier: MPL-2.0
//! Experiment for ADR-0022: length, sine and cosine by rotation, in JtV.
//!
//! Each turn is three reversible additions of the form `v += f(other)`. The
//! amount added is a power-of-two part of the other value. It comes either
//! from a JtV loop that only adds, or from a native function standing in for
//! the host, trusted or checked. Undo starts from the final values and the turn directions alone:
//! the tokens are abandoned and every amount is worked out again.
//!
//! Run: `cargo run --release -p jtv-core --example rotation_experiment`

use jtv_core::{parse_program, Interpreter, JtvError, Result, TypeChecker, Value};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// `v / d`, rounded toward zero, by repeated doubling: addition only.
const LOOP_PART: &str = "@pure fn part(v: Int, d: Int): Int {
  r = v
  if v < 0 { r = -v }
  q = 0
  while d <= r {
    t = d
    p = 1
    while t + t <= r {
      t = t + t
      p = p + p
    }
    r = r + -t
    q = q + p
  }
  if v < 0 { q = -q }
  return q
}
";
/// Declares `part` for the type checker only; the native function replaces it.
const HOST_STUB: &str = "@pure fn part(v: Int, d: Int): Int { return 0 }\n";

/// The host route with its answer checked: double the claim back up and accept
/// it only if what is left over is smaller than `d` and has the sign of `v`.
/// JtV has no `assert`, so a refusal overflows on purpose to stop the program.
const CHECKED_PART: &str = "@pure fn part(v: Int, d: Int): Int {
  q = host_part(v, d)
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
";
/// Declares `host_part` for the type checker only, as `HOST_STUB` does for `part`.
const HOST_PART_STUB: &str = "@pure fn host_part(v: Int, d: Int): Int { return 0 }
";

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Loop,
    Host,
    Checked,
}

const LENGTH_SCALE: i64 = 1 << 16;
const TRIG_SCALE: i64 = 1 << 24;

/// Set `m` to the amount of one shear, signed by the turn direction `d{k}`.
fn amount(from: &str, k: u32, sine: bool) -> String {
    let mut sum = if sine {
        // 2t / (1 + t^2) with t = 2^-k, as alternating power-of-two parts.
        let mut sum = format!("part({from}, {})", 1i64 << (k - 1));
        let mut shift = 3 * k - 1;
        let mut negative = true;
        while shift < 42 {
            let sign = if negative { "-" } else { "" };
            write!(sum, " + {sign}part({from}, {})", 1i64 << shift).unwrap();
            negative = !negative;
            shift += 2 * k;
        }
        sum
    } else {
        format!("part({from}, {})", 1i64 << k)
    };
    sum = format!("m = {sum}\nif d{k} < 0 {{ m = -m }}\n");
    sum
}

/// One turn, forward (keeping tokens) or undone from recomputed amounts.
fn turn(k: u32, undo: bool) -> String {
    let steps = [
        ("a", "x", "+=", "y"),
        ("b", "y", "-=", "x"),
        ("c", "x", "+=", "y"),
    ];
    let shear = |(tag, to, op, from): (&str, &str, &str, &str)| {
        let set = amount(from, k, to == "y");
        if undo {
            format!("abandon t{tag}{k}\n{set}reverse {{ {to} {op} m }}\n")
        } else {
            format!("{set}reversible {{ {to} {op} m }} -> t{tag}{k}\n")
        }
    };
    if undo {
        steps.into_iter().rev().map(shear).collect()
    } else {
        steps.into_iter().map(shear).collect()
    }
}

enum Task {
    /// Turn `(x, y)` flat; `x` ends as the length.
    Length,
    /// Turn `(1, 0)` by this scaled angle; ends as cosine and sine.
    Trig(i64),
}

fn program(x: i64, y: i64, task: &Task, turns: u32) -> String {
    let mut src = format!("x = {x}\ny = {y}\n");
    if let Task::Trig(angle) = task {
        writeln!(src, "z = {angle}").unwrap();
    }
    for k in 1..=turns {
        match task {
            Task::Length => write!(src, "d{k} = 1\nif y < 0 {{ d{k} = -1 }}\n").unwrap(),
            Task::Trig(_) => {
                let step = 2.0 * 2f64.powi(-(k as i32)).atan() * TRIG_SCALE as f64;
                let step = step.round() as i64;
                write!(
                    src,
                    "d{k} = -1\nw = {step}\nif z < 0 {{ d{k} = 1\nw = -w }}\nz = z + -w\n"
                )
                .unwrap();
            }
        }
        src += &turn(k, false);
    }
    src += "fx = x\nfy = y\n";
    for k in (1..=turns).rev() {
        src += &turn(k, true);
    }
    src
}

struct Outcome {
    result: (i64, i64),
    restored: (i64, i64),
    host_calls: u64,
}

/// `wrong_call`: the native call, counted from 0, that answers one too many.
fn run(body: &str, route: Route, wrong_call: Option<u64>) -> Result<Outcome> {
    let (stub, code) = match route {
        Route::Loop => ("", LOOP_PART),
        Route::Host => (HOST_STUB, ""),
        Route::Checked => (HOST_PART_STUB, CHECKED_PART),
    };
    let to_run = parse_program(&format!("{code}{body}"))?;
    let checked = parse_program(&format!("{stub}{code}{body}"))?;
    TypeChecker::new().check_program(&checked)?;

    let calls = Arc::new(AtomicU64::new(0));
    let mut interp = Interpreter::new();
    if route != Route::Loop {
        let counter = Arc::clone(&calls);
        interp.register_coproc_impl(
            if route == Route::Host {
                "part"
            } else {
                "host_part"
            },
            move |args| match args {
                [Value::Int(v), Value::Int(d)] => {
                    let call = counter.fetch_add(1, Ordering::Relaxed);
                    Ok(Value::Int(v / d + i64::from(wrong_call == Some(call))))
                }
                _ => Err(JtvError::TypeError("part takes two Int values".into())),
            },
        );
    }
    interp.run(&to_run)?;
    let int = |name: &str| match interp.get_variable(name)? {
        Value::Int(v) => Ok(v),
        other => Err(JtvError::TypeError(format!("{name} is {other}, not Int"))),
    };
    Ok(Outcome {
        result: (int("fx")?, int("fy")?),
        restored: (int("x")?, int("y")?),
        host_calls: calls.load(Ordering::Relaxed),
    })
}

fn main() -> Result<()> {
    for (name, route) in [
        ("loop", Route::Loop),
        ("host", Route::Host),
        ("checked", Route::Checked),
    ] {
        for turns in [4, 8, 16] {
            // The same pseudo-random pairs for every row.
            let mut state = 88_172_645_463_325_252u64;
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let (mut worst, mut failures, mut count) = (0f64, 0, 0u32);
            let start = Instant::now();
            for _ in 0..200 {
                let x = (next() % 2000) as i64 + 1;
                let y = (next() % 4001) as i64 - 2000;
                let scaled = (x * LENGTH_SCALE, y * LENGTH_SCALE);
                let out = run(
                    &program(scaled.0, scaled.1, &Task::Length, turns),
                    route,
                    None,
                )?;
                let truth = ((x * x + y * y) as f64).sqrt();
                let length = out.result.0 as f64 / LENGTH_SCALE as f64;
                worst = worst.max((length - truth).abs() / truth);
                failures += u32::from(out.restored != scaled);
                count += 1;
            }
            let ms = start.elapsed().as_secs_f64() * 1e3 / f64::from(count);

            let (mut trig_worst, mut trig_failures) = (0f64, 0);
            for degrees in -90..=90 {
                let angle = f64::from(degrees).to_radians();
                let scaled = (angle * TRIG_SCALE as f64) as i64;
                let out = run(
                    &program(TRIG_SCALE, 0, &Task::Trig(scaled), turns),
                    route,
                    None,
                )?;
                let (cos, sin) = (out.result.0 as f64, out.result.1 as f64);
                trig_worst = trig_worst
                    .max((cos / TRIG_SCALE as f64 - angle.cos()).abs())
                    .max((sin / TRIG_SCALE as f64 - angle.sin()).abs());
                trig_failures += u32::from(out.restored != (TRIG_SCALE, 0));
            }
            println!(
                "{:>7} {turns:>2} turns | length: worst {:.5}%, undo failures {failures}/{count}, \
                 {ms:.1} ms | sin/cos: worst {trig_worst:.6}, undo failures {trig_failures}/181",
                name,
                worst * 100.0
            );
        }
    }

    let start = (3 * LENGTH_SCALE, 4 * LENGTH_SCALE);
    let body = program(start.0, start.1, &Task::Length, 8);
    let out = run(&body, Route::Host, Some(40))?;
    println!(
        "host wrong by 1 on one call: started from {start:?}, undo gave {:?}",
        out.restored
    );
    // Answer every call in the program, forward and undo, wrongly in turn.
    let calls = run(&body, Route::Checked, None)?.host_calls;
    let refused = (0..calls)
        .filter(|&call| match run(&body, Route::Checked, Some(call)) {
            Ok(_) => false,
            Err(error) => error.to_string().contains("Integer overflow"),
        })
        .count();
    println!("checked host wrong by 1, each call in turn: refused {refused} of {calls}");
    Ok(())
}
