//! Branch-local ownership. One bounded scan over a writer and subject
//! returns precisely the previous complete set, including the full keys.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use crate::rows::{RowKey, SystemCluster, NO_ITEM, PRESENCE};
use crate::Error;

pub(crate) fn ownership(subject: EntityId, output: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Emissions, subject, output)
}

pub(crate) fn source_record(child: EntityId) -> RowKey {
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

/// The reverse of the subject's ownership entry. A preview can follow
/// one point per ancestor even when a surviving parent did not reevaluate.
pub(crate) struct EmissionSource {
    pub(crate) subject: EntityId,
    pub(crate) rank: Option<RootRank>,
}

#[derive(Clone, Copy)]
pub(crate) struct RootRank {
    pub(crate) root: EntityId,
    pub(crate) rank: u64,
}

impl EmissionSource {
    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match fields {
            [Value::Entity(subject)] => Ok(Self {
                subject: *subject,
                rank: None,
            }),
            [Value::Entity(subject), Value::Entity(root), Value::UInt(rank)] => Ok(Self {
                subject: *subject,
                rank: Some(RootRank {
                    root: *root,
                    rank: *rank,
                }),
            }),
            _ => Err(Error::Corrupt("emitted row source")),
        }
    }

    pub(crate) fn cell(self) -> crate::rows::Cell {
        let subject = Value::Entity(self.subject);
        match self.rank {
            Some(position) => [
                subject,
                Value::Entity(position.root),
                Value::UInt(position.rank),
            ]
            .into(),
            None => [subject].into(),
        }
    }
}

pub(crate) fn validate_emission(key: &RowKey, fields: &[Value]) -> Result<(), Error> {
    if *key == source_record(key.entity()) {
        EmissionSource::decode(fields).map(drop)
    } else if key.aspect() != PRESENCE && key.item() != NO_ITEM {
        OwnershipRow::decode(fields).map(drop)
    } else {
        Err(Error::Corrupt("emitted row ownership"))
    }
}
