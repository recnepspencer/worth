//! Range subscriptions: a subscription narrowed to rows whose disclosed
//! `Int` field lies in a range, matched against each commit's changes by
//! stabbing the inverse predicate tree of every watched field.

use std::collections::BTreeMap;

use worth_authz::DisclosedRow;
use worth_id::SchemaAspectId;
use worth_value::Value;

use super::Live;
use crate::rows::RowChange;

/// An `Int` field range a subscription narrows to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FieldRange {
    pub(super) aspect: SchemaAspectId,
    pub(super) field: usize,
    pub(super) low: i64,
    pub(super) high: i64,
}

impl FieldRange {
    /// Whether the audience observes the watched field of `row`, and its
    /// value lies in the range. A withheld field never matches, so a range
    /// decides nothing from values the audience may not see.
    pub(super) fn holds(&self, row: Option<&DisclosedRow>) -> bool {
        match row.and_then(|row| row.field(self.field)?.value()) {
            Some(Value::Int(value)) => (self.low..=self.high).contains(value),
            _ => false,
        }
    }
}

fn int_at(fields: Option<&[Value]>, field: usize) -> Option<i64> {
    let Value::Int(value) = fields?.get(field)? else {
        return None;
    };
    Some(*value)
}

impl Live {
    /// Per range watch, the changes whose watched field (before or after)
    /// falls in its range, found by stabbing the inverse predicate trees.
    pub(super) fn matched(&self, changes: &[RowChange]) -> BTreeMap<u64, Vec<usize>> {
        let mut matched: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (at, change) in changes.iter().enumerate() {
            for ((_, field), tree) in self
                .ranges
                .range((change.key.aspect(), 0)..=(change.key.aspect(), usize::MAX))
            {
                let values = [
                    int_at(
                        change.before.as_ref().map(|row| row.cell().as_ref()),
                        *field,
                    ),
                    int_at(change.after.as_deref(), *field),
                ];
                let mut hit: Vec<u64> = values
                    .into_iter()
                    .flatten()
                    .flat_map(|value| tree.stab(value))
                    .collect();
                hit.sort_unstable();
                hit.dedup();
                for watch in hit {
                    matched.entry(watch).or_default().push(at);
                }
            }
        }
        matched
    }
}
