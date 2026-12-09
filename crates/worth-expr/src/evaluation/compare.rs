//! Resumable structural comparison.
//!
//! One comparison orders two values of the same type: numerically for
//! numbers, quantities, and dates, bytewise for String, Bytes, and IDs, and
//! lexicographically then by length for options and composites. Equality is
//! an `Equal` ordering; only ordered types use the direction. Scalars cost one
//! unit, buses one per limb and plane, byte strings one per started 8-byte
//! word, and each composite element one visit, so a comparison suspends
//! between any two charged steps.

use std::cmp::Ordering;
use std::sync::Arc;
use std::task::Poll;

use super::decimal;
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

#[derive(Debug, Clone)]
pub(super) struct Comparison {
    tasks: Vec<Task>,
    started: bool,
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

impl Comparison {
    pub(super) fn new(a: ExpressionValue, b: ExpressionValue) -> Self {
        Self {
            tasks: vec![Task::Pair(a, b)],
            started: false,
        }
    }

    /// Advances until the ordering is known or the slice ends.
    pub(super) fn step(&mut self, meter: &mut EvaluationMeter) -> ExpressionResult<Poll<Ordering>> {
        if !self.started {
            self.started = true;
            meter.compare();
        }
        while let Some(task) = self.tasks.last_mut() {
            let ordering = match task {
                Task::Pair(a, _) => {
                    if meter.work(pair_cost(a))?.is_pending() {
                        return Ok(Poll::Pending);
                    }
                    let Some(Task::Pair(a, b)) = self.tasks.pop() else {
                        return Err(Error::invariant("the top task is a pair"));
                    };
                    self.split(a, b)?
                }
                Task::Items { a, b, next } => match (a.items.get(*next), b.items.get(*next)) {
                    (Some(x), Some(y)) => {
                        meter.visit(1)?;
                        let pair = Task::Pair(x.clone(), y.clone());
                        *next += 1;
                        self.tasks.push(pair);
                        Ordering::Equal
                    }
                    // The common prefix is equal; the shorter orders first.
                    _ => {
                        let ordering = a.items.len().cmp(&b.items.len());
                        self.tasks.pop();
                        ordering
                    }
                },
                Task::Bytes { a, b, offset } => {
                    if meter.work(1)?.is_pending() {
                        return Ok(Poll::Pending);
                    }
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
                        self.tasks.pop();
                        ordering.then(lengths)
                    } else {
                        Ordering::Equal
                    }
                }
            };
            if ordering.is_ne() {
                self.tasks.clear();
                return Ok(Poll::Ready(ordering));
            }
        }
        Ok(Poll::Ready(Ordering::Equal))
    }

    /// Orders a paid pair directly, or queues the work it needs.
    fn split(&mut self, a: ExpressionValue, b: ExpressionValue) -> ExpressionResult<Ordering> {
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
            (
                Repr::Decimal {
                    coefficient: ca,
                    scale: sa,
                },
                Repr::Decimal {
                    coefficient: cb,
                    scale: sb,
                },
            ) => decimal::compare((*ca, *sa), (*cb, *sb)),
            (Repr::String(_), Repr::String(_))
            | (Repr::Bytes(_), Repr::Bytes(_))
            | (Repr::Id(_), Repr::Id(_)) => {
                self.tasks.push(Task::Bytes { a, b, offset: 0 });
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
                self.tasks.push(Task::Pair((**x).clone(), (**y).clone()));
                Ordering::Equal
            }
            (Repr::List(x), Repr::List(y))
            | (Repr::Map(x), Repr::Map(y))
            | (Repr::Record(x), Repr::Record(y))
            | (Repr::Entry(x), Repr::Entry(y)) => {
                // Always structural: a shared allocation costs what an equal,
                // separately built value costs.
                self.tasks.push(Task::Items {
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
}

/// Finite floats are totally ordered by value; both zeros are positive.
fn float(a: f64, b: f64) -> ExpressionResult<Ordering> {
    a.partial_cmp(&b)
        .established("expression floats are finite")
}
