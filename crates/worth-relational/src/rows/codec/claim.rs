//! The unique-claim row: the scope and value an entity claims.

use worth_value::Value;

use super::super::cell::{cell, StoredCell};

/// One entity's claim of `value` under `scope`, borrowed from the row it
/// was read from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UniqueClaimRow<'a> {
    pub(crate) scope: u64,
    pub(crate) value: &'a Value,
}

impl<'a> UniqueClaimRow<'a> {
    pub(crate) fn cell(self) -> StoredCell {
        let Self { scope, value } = self;
        cell(vec![Value::UInt(scope), value.clone()])
    }

    /// The claim `fields` hold, or `None` when they are not a claim row.
    pub fn decode(cell: &'a StoredCell) -> Option<Self> {
        let fields = cell.fields().ok()?;
        match fields {
            [Value::UInt(scope), value] => Some(Self {
                scope: *scope,
                value,
            }),
            _ => None,
        }
    }
}
