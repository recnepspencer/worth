//! Branch-local ownership. One bounded scan over a writer and subject
//! returns precisely the previous complete set, including the full keys.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use crate::rows::{RowKey, SystemCluster, NO_ITEM, PRESENCE};
use crate::Error;

pub(crate) fn ownership(subject: EntityId, output: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Emissions, subject, output)
}

pub(crate) fn rank_record(child: EntityId) -> RowKey {
    ownership(child, PRESENCE)
}

pub(crate) struct OwnershipRow(pub(crate) worth_value::InlineBytes);

impl OwnershipRow {
    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match fields {
            [Value::Bytes(key)] => Ok(Self(key.clone())),
            _ => Err(Error::Corrupt("emitted row key")),
        }
    }

    pub(crate) fn cell(self) -> crate::rows::Cell {
        [Value::Bytes(self.0)].into()
    }
}

/// Descendants of a ranked writer inherit its root and authored position.
pub(crate) struct RootRank {
    pub(crate) root: EntityId,
    pub(crate) rank: u64,
}

impl RootRank {
    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match fields {
            [Value::Entity(root), Value::UInt(rank)] => Ok(Self {
                root: *root,
                rank: *rank,
            }),
            _ => Err(Error::Corrupt("emitted row rank")),
        }
    }

    pub(crate) fn cell(self) -> crate::rows::Cell {
        [Value::Entity(self.root), Value::UInt(self.rank)].into()
    }
}

pub(crate) fn validate_emission(key: &RowKey, fields: &[Value]) -> Result<(), Error> {
    if *key == rank_record(key.entity()) {
        RootRank::decode(fields).map(drop)
    } else if key.aspect() != PRESENCE && key.item() != NO_ITEM {
        OwnershipRow::decode(fields).map(drop)
    } else {
        Err(Error::Corrupt("emitted row ownership"))
    }
}
