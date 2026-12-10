//! Structural comparison over an explicit task stack.
//!
//! One comparison orders two values of the same type: numerically for
//! numbers, quantities, and dates, bytewise for String, Bytes, and IDs, and
//! lexicographically then by length for options and composites. Equality is
//! an `Equal` ordering; only ordered types use the direction. Scalars cost one
//! unit, buses one per limb and plane, byte strings one per started 8-byte
//! word, and each composite element one visit. Nesting lives on a heap
//! stack, so comparison depth never becomes native recursion.

use std::cmp::Ordering;
use std::sync::Arc;

use super::text::WORD;
use crate::error::{Error, ExpressionResult};
use crate::width::usize_to_u64;

use super::invariant::Established;
use super::meter::EvaluationMeter;
use super::value::{Composite, ExpressionValue, Repr};

#[derive(Debug, Clone)]
enum Task {
    Pair(ExpressionValue, ExpressionValue),
    Items {
        a: Arc<Composite>,
        b: Arc<Composite>,
        next: usize,
    },
    Bytes {
        a: ExpressionValue,
        b: ExpressionValue,
        offset: usize,
    },
}

/// The bytes of a String, Bytes, or ID value.
fn bytes(value: &ExpressionValue) -> ExpressionResult<&[u8]> {
    let text = value.as_str().map(str::as_bytes);
    text.or_else(|| value.as_bytes())
        .established("byte comparisons compare byte strings")
}

/// Work units a pair costs before it is split into further tasks: one per
/// limb and plane of a bus, one for anything else.
fn pair_cost(value: &ExpressionValue) -> u64 {
    if let Some((_, limbs)) = value.as_bits() {
        usize_to_u64(limbs.len())
    } else if let Some((_, plane, _)) = value.as_logic4() {
        usize_to_u64(plane.len()) * 2
    } else {
        1
    }
}

/// Orders `a` against `b`, charging each step before it runs.
pub(super) fn compare(
    a: ExpressionValue,
    b: ExpressionValue,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<Ordering> {
    meter.compare();
    let mut tasks = vec![Task::Pair(a, b)];
    while let Some(task) = tasks.last_mut() {
        let ordering = match task {
            Task::Pair(a, _) => {
                meter.work(pair_cost(a))?;
                let Some(Task::Pair(a, b)) = tasks.pop() else {
                    return Err(Error::invariant("the top task is a pair"));
                };
                split(&mut tasks, a, b)?
            }
            Task::Items { a, b, next } => match (a.items.get(*next), b.items.get(*next)) {
                (Some(x), Some(y)) => {
                    meter.visit(1)?;
                    let pair = Task::Pair(x.clone(), y.clone());
                    *next += 1;
                    tasks.push(pair);
                    Ordering::Equal
                }
                // The common prefix is equal; the shorter orders first.
                _ => {
                    let ordering = a.items.len().cmp(&b.items.len());
                    tasks.pop();
                    ordering
                }
            },
            Task::Bytes { a, b, offset } => {
                meter.work(1)?;
                let (a, b) = (bytes(a)?, bytes(b)?);
                let common = a.len().min(b.len());
                let end = (*offset + WORD).min(common);
                let (Some(x), Some(y)) = (a.get(*offset..end), b.get(*offset..end)) else {
                    return Err(Error::invariant("byte offsets stay in the common prefix"));
                };
                let ordering = x.cmp(y);
                let lengths = a.len().cmp(&b.len());
                *offset = end;
                if ordering.is_ne() || end == common {
                    tasks.pop();
                    ordering.then(lengths)
                } else {
                    Ordering::Equal
                }
            }
        };
        if ordering.is_ne() {
            return Ok(ordering);
        }
    }
    Ok(Ordering::Equal)
}

/// Orders a paid pair directly, or queues the work it needs.
fn split(
    tasks: &mut Vec<Task>,
    a: ExpressionValue,
    b: ExpressionValue,
) -> ExpressionResult<Ordering> {
    Ok(match (&a.0, &b.0) {
        (Repr::Bool(x), Repr::Bool(y)) => x.cmp(y),
        (Repr::Integer(x), Repr::Integer(y)) => x.cmp(y),
        (Repr::Enum(x), Repr::Enum(y)) => x.cmp(y),
        (Repr::Date(x), Repr::Date(y)) => x.cmp(y),
        (Repr::Float32(x), Repr::Float32(y)) => {
            float(f64::from(f32::from_bits(*x)), f64::from(f32::from_bits(*y)))?
        }
        (Repr::Float64(x), Repr::Float64(y)) | (Repr::Quantity(x), Repr::Quantity(y)) => {
            float(f64::from_bits(*x), f64::from_bits(*y))?
        }
        (Repr::Decimal(x), Repr::Decimal(y)) => x.cmp(y),
        (Repr::String(_), Repr::String(_))
        | (Repr::Bytes(_), Repr::Bytes(_))
        | (Repr::Id(_), Repr::Id(_)) => {
            tasks.push(Task::Bytes { a, b, offset: 0 });
            Ordering::Equal
        }
        (Repr::Bits { limbs: x, .. }, Repr::Bits { limbs: y, .. }) => x.cmp(y),
        (
            Repr::Logic4 {
                value: xv,
                unknown: xu,
                ..
            },
            Repr::Logic4 {
                value: yv,
                unknown: yu,
                ..
            },
        ) => xv.cmp(yv).then(xu.cmp(yu)),
        (Repr::None, Repr::None) => Ordering::Equal,
        (Repr::None, Repr::Some(_)) => Ordering::Less,
        (Repr::Some(_), Repr::None) => Ordering::Greater,
        (Repr::Some(x), Repr::Some(y)) => {
            tasks.push(Task::Pair((**x).clone(), (**y).clone()));
            Ordering::Equal
        }
        (Repr::List(x), Repr::List(y))
        | (Repr::Map(x), Repr::Map(y))
        | (Repr::Record(x), Repr::Record(y))
        | (Repr::Entry(x), Repr::Entry(y)) => {
            // Always structural: a shared allocation costs what an equal,
            // separately built value costs.
            tasks.push(Task::Items {
                a: x.clone(),
                b: y.clone(),
                next: 0,
            });
            Ordering::Equal
        }
        _ => {
            return Err(Error::invariant(
                "admission compares only values of one type",
            ));
        }
    })
}

/// Finite floats are totally ordered by value; both zeros are positive.
fn float(a: f64, b: f64) -> ExpressionResult<Ordering> {
    a.partial_cmp(&b)
        .established("expression floats are finite")
}
