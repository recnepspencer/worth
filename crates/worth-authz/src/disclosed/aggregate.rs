//! Aggregates over disclosed rows.

use std::cmp::Ordering;

use worth_id::usize_to_u64;
use worth_value::Value;

use super::order::compare_values;
use crate::disclosure::{DisclosedField, DisclosedRow};
use crate::Error;

/// One aggregate over a set of disclosed rows. Field aggregates fold only the
/// rows that disclose the field as a value; a withheld or sealed field is
/// skipped, never read.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Aggregate {
    /// Every row.
    Count,
    /// Rows disclosing `field` as a value.
    CountDisclosed(usize),
    /// The sum of an integer field.
    Sum(usize),
    Min(usize),
    Max(usize),
}

/// An aggregate's result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AggregateValue {
    Count(u64),
    Sum(i128),
    /// The least or greatest disclosed value; `None` when no row disclosed one.
    Extreme(Option<Value>),
}

impl Aggregate {
    pub fn over(self, rows: &[DisclosedRow]) -> Result<AggregateValue, Error> {
        match self {
            Self::Count => Ok(AggregateValue::Count(usize_to_u64(rows.len()))),
            Self::CountDisclosed(field) => Ok(AggregateValue::Count(usize_to_u64(
                disclosed_values(rows, field).count(),
            ))),
            Self::Sum(field) => sum(rows, field),
            Self::Min(field) => Ok(extreme(rows, field, Ordering::Less)),
            Self::Max(field) => Ok(extreme(rows, field, Ordering::Greater)),
        }
    }
}

fn disclosed_values(rows: &[DisclosedRow], field: usize) -> impl Iterator<Item = &Value> {
    rows.iter().filter_map(move |row| match row.field(field) {
        Some(DisclosedField::Value(value)) => Some(value),
        _ => None,
    })
}

fn sum(rows: &[DisclosedRow], field: usize) -> Result<AggregateValue, Error> {
    let mut total: i128 = 0;
    for value in disclosed_values(rows, field) {
        let term = match value {
            Value::Int(value) => i128::from(*value),
            Value::UInt(value) => i128::from(*value),
            other @ (Value::Bool(_)
            | Value::Float(_)
            | Value::Decimal(_)
            | Value::BigInt(_)
            | Value::Text(_)
            | Value::Bytes(_)
            | Value::Date(_)
            | Value::Timestamp(_)
            | Value::Entity(_)
            | Value::Name(_)
            | Value::Blob(_)
            | Value::Secret(_)
            | Value::Stamp(_)) => {
                return Err(Error::NotSummable {
                    field,
                    kind: other.kind(),
                })
            }
        };
        total = total
            .checked_add(term)
            .ok_or(Error::AggregateOverflow { field })?;
    }
    Ok(AggregateValue::Sum(total))
}

/// The disclosed value that wins every comparison in direction `wins`. Values
/// that compare equal are identical, so the answer is the same in any row
/// order.
fn extreme(rows: &[DisclosedRow], field: usize, wins: Ordering) -> AggregateValue {
    let best = disclosed_values(rows, field).fold(None::<&Value>, |best, value| match best {
        Some(best) if compare_values(value, best) != wins => Some(best),
        _ => Some(value),
    });
    AggregateValue::Extreme(best.cloned())
}
