//! The values of one field that a call's comparisons leave possible.

use std::collections::BTreeMap;
use std::ops::Bound;

use worth_value::Value;

use super::access::{Narrowing, ValueRange};
use crate::decl::QueryParam;
use worth_authz::Comparison;

/// What bounds each field, by its declared index.
pub(super) type FieldRanges = BTreeMap<usize, Ranges>;

/// The ranges every admitted value of a field lies in one of, ascending and
/// disjoint.
#[derive(Clone, Debug)]
pub(super) struct Ranges {
    pub(super) narrowing: Narrowing,
    pub(super) ranges: Vec<ValueRange>,
}

impl Ranges {
    /// The one value every admitted row holds, if only one is left.
    pub(super) fn point(&self) -> Option<&Value> {
        match self.ranges.as_slice() {
            [(Bound::Included(low), Bound::Included(_))] if self.narrowing == Narrowing::Points => {
                Some(low)
            }
            _ => None,
        }
    }
}

/// The ranges `compared` leaves a field, `None` when it bounds nothing or
/// compares a value no index orders: an equality leaves its value, a
/// membership each of its members, and orders and prefixes one range closed
/// by the first bound on each side.
pub(super) fn on_field(compared: &[(Comparison, QueryParam)]) -> Option<Ranges> {
    let point = |value: &Value| {
        let value = value.kind().is_ordered().then(|| value.clone())?;
        Some((Bound::Included(value.clone()), Bound::Included(value)))
    };
    let equal = compared.iter().find_map(|(op, value)| match value {
        QueryParam::Scalar(Some(value)) if *op == Comparison::Eq => Some(value),
        QueryParam::Scalar(_) | QueryParam::In(_) => None,
    });
    let members = compared.iter().find_map(|(_, value)| match value {
        QueryParam::In(values) => Some(values),
        QueryParam::Scalar(_) => None,
    });
    let points = match (equal, members) {
        (Some(value), _) => Some(vec![value.clone()]),
        (None, Some(values)) => Some(ascending(values)),
        (None, None) => None,
    };
    if let Some(values) = points {
        return Some(Ranges {
            narrowing: Narrowing::Points,
            ranges: values.iter().map(point).collect::<Option<_>>()?,
        });
    }
    let mut range = (Bound::Unbounded, Bound::Unbounded);
    for (op, value) in compared {
        let QueryParam::Scalar(Some(value)) = value else {
            continue;
        };
        if !value.kind().is_ordered() {
            continue;
        }
        let (low, high) = match op {
            Comparison::Gt => (Bound::Excluded(value.clone()), Bound::Unbounded),
            Comparison::Ge => (Bound::Included(value.clone()), Bound::Unbounded),
            Comparison::Lt => (Bound::Unbounded, Bound::Excluded(value.clone())),
            Comparison::Le => (Bound::Unbounded, Bound::Included(value.clone())),
            Comparison::StartsWith => (Bound::Included(value.clone()), past_prefix(value)),
            Comparison::Eq | Comparison::Ne => continue,
        };
        if range.0 == Bound::Unbounded {
            range.0 = low;
        }
        if range.1 == Bound::Unbounded {
            range.1 = high;
        }
    }
    let narrowing = match &range {
        (Bound::Unbounded, Bound::Unbounded) => return None,
        (Bound::Unbounded, _) | (_, Bound::Unbounded) => Narrowing::Open,
        _ => Narrowing::Closed,
    };
    Some(Ranges {
        narrowing,
        ranges: vec![range],
    })
}

/// Each of `values` once, in the order an index lists them.
fn ascending(values: &[Value]) -> Vec<Value> {
    let mut keyed: Vec<_> = (values.iter())
        .map(|value| (value.ordered_key(), value))
        .collect();
    keyed.sort_by(|(left, _), (right, _)| left.cmp(right));
    keyed.dedup_by(|(left, _), (right, _)| left == right);
    keyed.into_iter().map(|(_, value)| value.clone()).collect()
}

/// The least text past every text that begins with `prefix`: the prefix
/// with its last character that has a successor moved to it, the rest
/// dropped; unbounded when no character has one (every one is
/// `char::MAX`), so every text from the prefix on begins with it.
fn past_prefix(prefix: &Value) -> Bound<Value> {
    let Value::Text(prefix) = prefix else {
        return Bound::Unbounded;
    };
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let next =
            (u32::from(last).saturating_add(1)..=u32::from(char::MAX)).find_map(char::from_u32);
        if let Some(next) = next {
            chars.push(next);
            return Bound::Excluded(Value::text(chars.into_iter().collect::<String>()));
        }
    }
    Bound::Unbounded
}
