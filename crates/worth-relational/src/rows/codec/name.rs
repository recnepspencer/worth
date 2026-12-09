//! The holder-index row of an entity or relation edge: the live name it
//! holds. Lineage records themselves are the naming module's
//! [`Record`](crate::naming::Record), decoded by its own cursor.

use worth_value::{PersistentNameId, Value};

use super::super::cell::{cell, Cell};
use crate::Error;

/// A `NameHolders` or `EdgeNames` row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct NameHolderRow {
    pub(crate) name: PersistentNameId,
}

impl NameHolderRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { name } = self;
        cell(vec![Value::Name(name)])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::Name(name)] => Ok(Self { name }),
            _ => Err(Error::Corrupt("holder index row")),
        }
    }
}
