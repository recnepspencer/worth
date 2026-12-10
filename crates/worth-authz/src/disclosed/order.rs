//! A total order over disclosed rows.

use std::cmp::Ordering;

use crate::disclosure::{DisclosedField, DisclosedRow};
use crate::facts::{compare_values, RowRef};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// Sort keys over disclosed fields, ending in the row reference so the order
/// is total and keyset pagination never skips or repeats a row.
///
/// Values sort before sealed secrets, which sort before withheld fields (and
/// a field past a row's width counts as withheld), so a row's position depends
/// only on what the audience observes of it.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct RowOrder {
    keys: Vec<(usize, SortDirection)>,
}

impl RowOrder {
    /// Row-reference order alone.
    pub fn new() -> Self {
        Self::default()
    }

    /// Then by `field`, in `direction`.
    #[must_use]
    pub fn then_by(mut self, field: usize, direction: SortDirection) -> Self {
        self.keys.push((field, direction));
        self
    }

    pub fn compare(&self, left: &DisclosedRow, right: &DisclosedRow) -> Ordering {
        self.compare_keys(
            &self.key_of(left),
            left.row(),
            &self.key_of(right),
            right.row(),
        )
    }

    /// Sorts `rows` by this order.
    pub fn sort(&self, rows: &mut [DisclosedRow]) {
        rows.sort_by(|left, right| self.compare(left, right));
    }

    /// The sort-key fields of `row`, in key order.
    pub(crate) fn key_of(&self, row: &DisclosedRow) -> Vec<DisclosedField> {
        self.keys
            .iter()
            .map(|&(field, _)| {
                row.field(field)
                    .cloned()
                    .unwrap_or(DisclosedField::Withheld)
            })
            .collect()
    }

    pub(crate) fn compare_keys(
        &self,
        left: &[DisclosedField],
        left_row: RowRef,
        right: &[DisclosedField],
        right_row: RowRef,
    ) -> Ordering {
        for ((left, right), &(_, direction)) in left.iter().zip(right).zip(&self.keys) {
            let ordering = compare_fields(left, right);
            let ordering = match direction {
                SortDirection::Ascending => ordering,
                SortDirection::Descending => ordering.reverse(),
            };
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
        left_row.cmp(&right_row)
    }
}

fn compare_fields(left: &DisclosedField, right: &DisclosedField) -> Ordering {
    match (left, right) {
        (DisclosedField::Value(left), DisclosedField::Value(right)) => compare_values(left, right),
        _ => field_rank(left).cmp(&field_rank(right)),
    }
}

fn field_rank(field: &DisclosedField) -> u8 {
    match field {
        DisclosedField::Value(_) => 0,
        DisclosedField::Redacted(_) | DisclosedField::Revealable(_) => 1,
        DisclosedField::Withheld => 2,
    }
}
