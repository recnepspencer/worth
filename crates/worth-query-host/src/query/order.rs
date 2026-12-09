//! Ordering and comparison over disclosed fields: the sort and keyset
//! order of query pages and the parameter comparisons of a query.

use std::cmp::Ordering;

use worth_authz::{DisclosedField, SortDirection};
use worth_id::EntityId;
use worth_query_decl::CompareOp;
use worth_value::Value;

/// Two values of one kind in their natural order; values of different
/// kinds by kind.
pub(crate) fn compare_values(left: &Value, right: &Value) -> Ordering {
    match (left, right) {
        (Value::Bool(l), Value::Bool(r)) => l.cmp(r),
        (Value::Int(l), Value::Int(r)) => l.cmp(r),
        (Value::UInt(l), Value::UInt(r)) => l.cmp(r),
        (Value::Float(l), Value::Float(r)) => l.cmp(r),
        (Value::Decimal(l), Value::Decimal(r)) => l.cmp(r),
        (Value::BigInt(l), Value::BigInt(r)) => l.cmp(r),
        (Value::Text(l), Value::Text(r)) => l.cmp(r),
        (Value::Bytes(l), Value::Bytes(r)) => l.cmp(r),
        (Value::Date(l), Value::Date(r)) => l.cmp(r),
        (Value::Timestamp(l), Value::Timestamp(r)) => l.cmp(r),
        (Value::Entity(l), Value::Entity(r)) => l.cmp(r),
        (Value::Name(l), Value::Name(r)) => l.cmp(r),
        (Value::Blob(l), Value::Blob(r)) => l.cmp(r),
        (Value::Stamp(l), Value::Stamp(r)) => l.cmp(r),
        _ => left.kind().cmp(&right.kind()),
    }
}

/// A sort-key slot: disclosed values first, then redacted, then withheld,
/// then absent. A field the reader may not see sorts by its disclosure
/// alone, never by the hidden value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum KeySlot {
    Value(Value),
    Redacted,
    Withheld,
    Absent,
}

impl KeySlot {
    pub(crate) fn of(slot: Option<&DisclosedField>) -> Self {
        match slot {
            Some(DisclosedField::Value(value)) => Self::Value(value.clone()),
            Some(DisclosedField::Redacted(_) | DisclosedField::Revealable(_)) => Self::Redacted,
            Some(DisclosedField::Withheld) => Self::Withheld,
            None => Self::Absent,
        }
    }

    pub(crate) fn rank(&self) -> u8 {
        match self {
            Self::Value(_) => 0,
            Self::Redacted => 1,
            Self::Withheld => 2,
            Self::Absent => 3,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Value(l), Self::Value(r)) => compare_values(l, r),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

/// One page position: the sort key, then the entity.
pub(crate) type Position = (Vec<KeySlot>, EntityId);

pub(crate) fn compare_positions(
    order: &[(usize, SortDirection)],
    left: &Position,
    right: &Position,
) -> Ordering {
    for ((l, r), (_, direction)) in left.0.iter().zip(&right.0).zip(order) {
        let ordering = match direction {
            SortDirection::Ascending => l.compare(r),
            SortDirection::Descending => l.compare(r).reverse(),
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.1.cmp(&right.1)
}

/// Whether a disclosed `field` satisfies `op value`. A field the reader
/// may not see never matches, so hidden values cannot be probed.
pub(crate) fn satisfies(field: Option<&DisclosedField>, op: CompareOp, value: &Value) -> bool {
    let Some(DisclosedField::Value(held)) = field else {
        return false;
    };
    if held.kind() != value.kind() {
        return false;
    }
    let ordering = compare_values(held, value);
    match op {
        CompareOp::Eq => ordering == Ordering::Equal,
        CompareOp::Ne => ordering != Ordering::Equal,
        CompareOp::Lt => ordering == Ordering::Less,
        CompareOp::Le => ordering != Ordering::Greater,
        CompareOp::Gt => ordering == Ordering::Greater,
        CompareOp::Ge => ordering != Ordering::Less,
    }
}
