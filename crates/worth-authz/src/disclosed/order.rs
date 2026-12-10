//! A total order over disclosed rows.

use std::cmp::Ordering;

use worth_value::Value;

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

/// One sort-key field as an order reads it: a disclosed value, or only how
/// much of the field the audience sees. A sealed field's summary never
/// orders, so a key holds none of it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum KeyField {
    Value(Value),
    Sealed,
    Withheld,
}

impl KeyField {
    fn of(field: Option<&DisclosedField>) -> Self {
        match field {
            Some(DisclosedField::Value(value)) => Self::Value(value.clone()),
            Some(DisclosedField::Redacted(_) | DisclosedField::Revealable(_)) => Self::Sealed,
            Some(DisclosedField::Withheld) | None => Self::Withheld,
        }
    }

    pub(crate) fn rank(&self) -> u8 {
        match self {
            Self::Value(_) => 0,
            Self::Sealed => 1,
            Self::Withheld => 2,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Value(left), Self::Value(right)) => compare_values(left, right),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

/// A row's position under one order: what the audience observes of its
/// sort-key fields, then the row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SortKey {
    pub(crate) fields: Vec<KeyField>,
    pub(crate) row: RowRef,
}

impl SortKey {
    pub fn row(&self) -> RowRef {
        self.row
    }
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
        self.compare_keys(&self.key_of(left), &self.key_of(right))
    }

    /// Sorts `rows` by this order.
    pub fn sort(&self, rows: &mut [DisclosedRow]) {
        rows.sort_by(|left, right| self.compare(left, right));
    }

    /// The position of `row` under this order.
    pub fn key_of(&self, row: &DisclosedRow) -> SortKey {
        self.key(row.row(), |field| row.field(field))
    }

    /// The position of `row`, whose disclosed fields `field` reads (`None`
    /// for one past its width, which sorts as withheld).
    pub fn key<'f>(
        &self,
        row: RowRef,
        field: impl Fn(usize) -> Option<&'f DisclosedField>,
    ) -> SortKey {
        SortKey {
            fields: (self.keys.iter())
                .map(|&(index, _)| KeyField::of(field(index)))
                .collect(),
            row,
        }
    }

    /// How many sort-key fields precede the row.
    pub(crate) fn width(&self) -> usize {
        self.keys.len()
    }

    /// How two positions under this order compare.
    pub fn compare_keys(&self, left: &SortKey, right: &SortKey) -> Ordering {
        for ((left, right), &(_, direction)) in
            left.fields.iter().zip(&right.fields).zip(&self.keys)
        {
            let ordering = match direction {
                SortDirection::Ascending => left.compare(right),
                SortDirection::Descending => left.compare(right).reverse(),
            };
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
        left.row.cmp(&right.row)
    }
}
