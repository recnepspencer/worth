//! The principal row: whether a principal is active.

use worth_value::Value;

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// A principal's status row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct PrincipalRow {
    pub active: bool,
}

impl PrincipalRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self { active } = self;
        cell(vec![Value::Bool(active)])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        match *fields {
            [Value::Bool(active)] => Ok(Self { active }),
            _ => Err(Error::Corrupt("principal row")),
        }
    }
}
