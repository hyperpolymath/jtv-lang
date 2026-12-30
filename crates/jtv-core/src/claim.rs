// SPDX-License-Identifier: MPL-2.0
//
//! JtV's checks on a value it is offered (ADR-0022 D5, D6).
//!
//! Only one answer passes each check, so a wrong value, from the host or from
//! anywhere else, can stop a program but not change its result. That is proved
//! of the checks as stated in `theory/agda/src/Jtv/HostClaim.agda`
//! (`root-claim-unique`, `part-claim-unique`); that this code is those checks is
//! tested, not proved.
//!
//! Multiplication is repeated doubling, as JtV would do it. A product of two
//! `i64` values fits an `i128`, and so does every step on the way.

use crate::error::{JtvError, Result};
use crate::number::Value;

/// `a` added up `times` times.
fn repeat(a: i64, times: i64) -> i128 {
    let mut left = times.unsigned_abs();
    let mut step = if times < 0 { -(a as i128) } else { a as i128 };
    let mut sum = 0;
    while left > 0 {
        if left & 1 == 1 {
            sum += step;
        }
        step += step;
        left >>= 1;
    }
    sum
}

fn whole(value: &Value, what: &str) -> Result<i64> {
    match value {
        Value::Int(n) => Ok(*n),
        other => Err(JtvError::ClaimRefused(format!(
            "{what} must be a whole number, but it is {other}."
        ))),
    }
}

fn refuse(message: String) -> Result<Value> {
    Err(JtvError::ClaimRefused(message))
}

/// Accept `offer` if it is the largest whole number whose square is at most `of`.
pub fn root(offer: &Value, of: &Value) -> Result<Value> {
    let r = whole(offer, "the value claimed as a root")?;
    let n = whole(of, "the number after `root of`")?;
    if n < 0 {
        return refuse(format!(
            "{r} was offered as the root of {n}, but {n} is below zero, and no number times \
             itself is below zero."
        ));
    }
    if r < 0 {
        return refuse(format!(
            "{r} was offered as the root of {n}. A root here is a size, so it is never below \
             zero."
        ));
    }
    let square = repeat(r, r);
    let left_over = n as i128 - square;
    let twice = r as i128 + r as i128;
    if left_over < 0 {
        return refuse(format!(
            "{r} was offered as the root of {n}, but it is too big: {r} times {r} is {square}."
        ));
    }
    if left_over > twice {
        let next = r + 1;
        return refuse(format!(
            "{r} was offered as the root of {n}, but it is too small: {next} times {next} is \
             {}, which still fits in {n}.",
            repeat(next, next)
        ));
    }
    Ok(Value::Int(r))
}

/// Accept `offer` if `by` of it leave less than `by` over, on `of`'s side of zero.
pub fn part(offer: &Value, of: &Value, by: &Value) -> Result<Value> {
    let q = whole(offer, "the value claimed as a part")?;
    let v = whole(of, "the number after `part of`")?;
    let d = whole(by, "the number after `by`")?;
    if d < 1 {
        return refuse(format!(
            "{v} cannot be cut into {d} parts: the number after `by` must be 1 or more."
        ));
    }
    let used = repeat(q, d);
    let left_over = v as i128 - used;
    let fits = if v < 0 {
        -(d as i128) < left_over && left_over <= 0
    } else {
        0 <= left_over && left_over < d as i128
    };
    if !fits {
        return refuse(format!(
            "{q} was offered as {v} cut into {d} parts, but {d} times {q} is {used}, which \
             leaves {left_over} over. What is left over must be {}.",
            if v < 0 {
                format!("above -{d} and at most 0")
            } else {
                format!("0 or more and less than {d}")
            }
        ));
    }
    Ok(Value::Int(q))
}
