//! The entity directory row: the cluster an entity's rows live in and the
//! disclosure scope it is read under.

use worth_id::ScopeKey;
use worth_value::Value;

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// Where an entity lives: its directory row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct DirectoryRow {
    pub cluster: u64,
    pub scope: ScopeKey,
}

impl DirectoryRow {
    pub fn cell(self) -> StoredCell {
        let Self { cluster, scope } = self;
        cell(vec![Value::UInt(cluster), Value::UInt(scope.get())])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        match *fields {
            [Value::UInt(cluster), Value::UInt(scope)] => Ok(Self {
                cluster,
                scope: ScopeKey::__from_raw_storage(scope),
            }),
            _ => Err(Error::Corrupt("entity directory row")),
        }
    }
}
