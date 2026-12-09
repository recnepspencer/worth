//! The entity directory row: the cluster an entity's rows live in and the
//! disclosure scope it is read under.

use worth_id::ScopeKey;
use worth_value::Value;

use super::super::cell::{cell, Cell};
use crate::Error;

/// Where an entity lives: its directory row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DirectoryRow {
    pub(crate) cluster: u64,
    pub(crate) scope: ScopeKey,
}

impl DirectoryRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { cluster, scope } = self;
        cell(vec![Value::UInt(cluster), Value::UInt(scope.get())])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::UInt(cluster), Value::UInt(scope)] => Ok(Self {
                cluster,
                scope: ScopeKey::new(scope),
            }),
            _ => Err(Error::Corrupt("entity directory row")),
        }
    }
}
