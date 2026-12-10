//! Comparison operators, ordering builtins, and left-to-right list folds.
//!
//! Each charges every step before taking it, so no builtin hides an
//! unbounded step: one comparison per decision, and one work unit and one
//! visit per list element.

use std::cmp::Ordering;

use crate::error::{Detail, Error, ExpressionResult};
use crate::syntax::BinaryOp;
use crate::types::ExpressionType;

use super::compare::compare;
use super::cost::DECIMAL_WORK;
use super::invariant::Established;
use super::meter::EvaluationMeter;
use super::numbers;
use super::value::{ExpressionValue, Repr};

/// A comparison operator applied to two values of one type.
pub(super) fn relation(
    op: BinaryOp,
    a: ExpressionValue,
    b: ExpressionValue,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let ordering = compare(a, b, meter)?;
    Ok(ExpressionValue::bool(match op {
        BinaryOp::Less => ordering.is_lt(),
        BinaryOp::LessEqual => ordering.is_le(),
        BinaryOp::Greater => ordering.is_gt(),
        BinaryOp::GreaterEqual => ordering.is_ge(),
        BinaryOp::Equal => ordering.is_eq(),
        BinaryOp::NotEqual => ordering.is_ne(),
        BinaryOp::Multiply
        | BinaryOp::Divide
        | BinaryOp::Remainder
        | BinaryOp::Add
        | BinaryOp::Subtract
        | BinaryOp::And
        | BinaryOp::Or
        | BinaryOp::Coalesce => return Err(Error::invariant("relations compare")),
    }))
}

fn wanted(max: bool) -> Ordering {
    if max {
        Ordering::Greater
    } else {
        Ordering::Less
    }
}

/// Two-argument `min` or `max`; ties keep the first argument.
pub(super) fn pick(
    max: bool,
    [first, second]: [ExpressionValue; 2],
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    // The second argument against the first.
    let ordering = compare(second.clone(), first.clone(), meter)?;
    Ok(if ordering == wanted(max) {
        second
    } else {
        first
    })
}

/// `clamp(x, low, high)`: reversed bounds deny before `x` is compared.
pub(super) fn clamp(
    [x, low, high]: [ExpressionValue; 3],
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    if compare(low.clone(), high.clone(), meter)? == Ordering::Greater {
        return Err(Error::new(Detail::Bounds("clamp bounds are reversed")));
    }
    if compare(x.clone(), low.clone(), meter)? == Ordering::Less {
        return Ok(low);
    }
    if compare(x.clone(), high.clone(), meter)? == Ordering::Greater {
        return Ok(high);
    }
    Ok(x)
}

/// The elements of a list admission typed as one.
fn items(list: &ExpressionValue) -> ExpressionResult<&[ExpressionValue]> {
    let Repr::List(list) = &list.0 else {
        return Err(Error::invariant("admission folds only lists"));
    };
    Ok(&list.items)
}

/// Charges one visited element: `units` of work, then the visit.
fn visit(meter: &mut EvaluationMeter, units: u64) -> ExpressionResult<()> {
    meter.work(units)?;
    meter.visit(1)
}

/// `min(list)` or `max(list)`: ties keep the earliest element.
pub(super) fn extreme(
    max: bool,
    list: &ExpressionValue,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let items = items(list)?;
    let mut best = 0;
    for (index, item) in items.iter().enumerate() {
        visit(meter, 1)?;
        if index > 0 {
            let current = items.get(best).established("the best index was visited")?;
            if compare(item.clone(), current.clone(), meter)? == wanted(max) {
                best = index;
            }
        }
    }
    if items.is_empty() {
        return Ok(ExpressionValue::none());
    }
    meter.allocate(16)?;
    let best = items.get(best).established("the best index was visited")?;
    Ok(ExpressionValue::some(best.clone()))
}

/// `sum(list)` from the typed zero, left to right.
pub(super) fn sum(
    ty: &ExpressionType,
    list: &ExpressionValue,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let units = if *ty == ExpressionType::Decimal {
        DECIMAL_WORK
    } else {
        1
    };
    let mut total = numbers::zero(ty)?;
    for item in items(list)? {
        visit(meter, units)?;
        total = numbers::arithmetic(BinaryOp::Add, ty, &total, item)?;
    }
    Ok(total)
}

/// List `contains`: stops at the first equal element.
pub(super) fn member(
    list: &ExpressionValue,
    probe: &ExpressionValue,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    for item in items(list)? {
        visit(meter, 1)?;
        if compare(item.clone(), probe.clone(), meter)?.is_eq() {
            return Ok(ExpressionValue::bool(true));
        }
    }
    Ok(ExpressionValue::bool(false))
}
