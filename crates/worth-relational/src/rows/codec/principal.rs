//! The principal row: whether a principal is active.

use worth_value::Value;

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// A principal's status row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrincipalRow {
    pub(crate) local: bool,
    pub(crate) suspended_by_provider: bool,
}

impl PrincipalRow {
    pub fn active(self) -> bool {
        self.local && !self.suspended_by_provider
    }

    pub(crate) fn cell(self) -> StoredCell {
        // A provider hold is an optional veto, independent of local standing.
        let mut fields = vec![Value::Bool(self.local)];
        if self.suspended_by_provider {
            fields.push(Value::Bool(false));
        }
        cell(fields)
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        match *cell.fields()? {
            [Value::Bool(local)] => Ok(Self {
                local,
                suspended_by_provider: false,
            }),
            [Value::Bool(local), Value::Bool(false)] => Ok(Self {
                local,
                suspended_by_provider: true,
            }),
            _ => Err(Error::Corrupt("principal row")),
        }
    }
}
