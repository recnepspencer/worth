//! The holder-index row of an entity or relation edge: the live name it
//! holds. Lineage records themselves belong to the naming layer, which
//! decodes them with its own cursor.

use worth_value::{PersistentNameId, Value};

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// A `NameHolders` or `EdgeNames` row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NameHolderRow {
    pub(crate) name: PersistentNameId,
}

impl NameHolderRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self { name } = self;
        cell(vec![Value::name(name)])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        match fields {
            [Value::Name(name)] => Ok(Self { name: **name }),
            _ => Err(Error::Corrupt("holder index row")),
        }
    }
}
