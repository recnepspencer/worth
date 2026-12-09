//! The principal row: whether a principal is active.

use worth_value::Value;

use super::super::cell::{cell, Cell};
use crate::Error;

/// A principal's status row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PrincipalRow {
    pub(crate) active: bool,
}

impl PrincipalRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { active } = self;
        cell(vec![Value::Bool(active)])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::Bool(active)] => Ok(Self { active }),
            _ => Err(Error::Corrupt("principal row")),
        }
    }
}
