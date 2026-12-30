//! Authored columns of a disclosed row. Presence is observed in either case.
//! Required producer outputs have independent coordinates.
use std::collections::BTreeSet;
use worth_id::SchemaAspectId;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FieldSelection {
    Whole,
    Fields(BTreeSet<SchemaAspectId>),
}

impl FieldSelection {
    pub(crate) fn union(&mut self, other: Self) {
        match (self, other) {
            (Self::Whole, _) => {}
            (held, Self::Whole) => *held = Self::Whole,
            (Self::Fields(held), Self::Fields(fields)) => held.extend(fields),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Whole => 0,
            Self::Fields(fields) => 4 * fields.len(),
        }
    }
}
