//! How two stored values order: the one comparison sort keys, aggregate
//! extremes and path-rule predicates share.

use std::cmp::Ordering;

use worth_value::Value;

/// A total order over values: by kind, then within the kind. Floats use the
/// canonical total order; sealed secrets compare equal, since nothing about
/// their plaintext is observable.
pub(crate) fn compare_values(left: &Value, right: &Value) -> Ordering {
    match (left, right) {
        (Value::Bool(left), Value::Bool(right)) => left.cmp(right),
        (Value::Int(left), Value::Int(right)) => left.cmp(right),
        (Value::UInt(left), Value::UInt(right)) => left.cmp(right),
        (Value::Float(left), Value::Float(right)) => left.cmp(right),
        (Value::Decimal(left), Value::Decimal(right)) => left.cmp(right),
        (Value::BigInt(left), Value::BigInt(right)) => left.cmp(right),
        (Value::Text(left), Value::Text(right)) => left.cmp(right),
        (Value::Bytes(left), Value::Bytes(right)) => left.cmp(right),
        (Value::Date(left), Value::Date(right)) => left.cmp(right),
        (Value::Timestamp(left), Value::Timestamp(right)) => left.cmp(right),
        (Value::Entity(left), Value::Entity(right)) => left.cmp(right),
        (Value::Name(left), Value::Name(right)) => left.cmp(right),
        (Value::Blob(left), Value::Blob(right)) => left.cmp(right),
        (Value::Stamp(left), Value::Stamp(right)) => left.cmp(right),
        (Value::Secret(_), Value::Secret(_)) => Ordering::Equal,
        _ => left.kind().cmp(&right.kind()),
    }
}
