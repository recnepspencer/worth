//! Branch-local ownership. One bounded scan over a writer and subject
//! returns precisely the previous complete set, including the full keys.

use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{InlineBytes, PersistentNameId, Value};

use crate::rows::{cell, RowKey, StoredCell, SystemCluster, NO_ITEM, PRESENCE};
use crate::Error;

pub(crate) fn ownership(subject: EntityId, output: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Emissions, subject, output)
}

pub fn source_record(child: EntityId) -> RowKey {
    ownership(child, PRESENCE)
}

/// The merge a slot last settled under a plan that still stands, so the same
/// plan stated again is told from a new one.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub(crate) struct KeptMerge {
    /// The key whose name stayed.
    pub(crate) keeper: InlineBytes,
    /// Each absorbed key, with the name it stood for.
    pub(crate) absorbed: BTreeMap<InlineBytes, PersistentNameId>,
}

impl KeptMerge {
    /// Whether a plan that keeps `keeper` and absorbs `absorbed` is this one.
    pub(crate) fn states(&self, keeper: &InlineBytes, absorbed: &BTreeSet<InlineBytes>) -> bool {
        self.keeper == *keeper && self.absorbed.keys().eq(absorbed)
    }
}

/// The key a child is emitted under, and what its slot last settled.
pub(crate) struct OwnershipRow {
    pub(crate) key: InlineBytes,
    pub(crate) settled: Option<KeptMerge>,
}

impl OwnershipRow {
    pub(crate) fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let corrupt = || Error::Corrupt("emitted row key");
        let (key, settled) = match fields {
            [Value::Bytes(key)] => (key, None),
            [Value::Bytes(key), Value::Bytes(keeper), rest @ ..] => {
                let mut absorbed = BTreeMap::new();
                for pair in rest.chunks(2) {
                    let [Value::Bytes(key), Value::Name(name)] = pair else {
                        return Err(corrupt());
                    };
                    if absorbed
                        .last_key_value()
                        .is_some_and(|(last, _)| last >= key)
                    {
                        return Err(corrupt());
                    }
                    absorbed.insert(key.clone(), **name);
                }
                if absorbed.is_empty() && keeper == key {
                    return Err(corrupt());
                }
                let keeper = keeper.clone();
                (key, Some(KeptMerge { keeper, absorbed }))
            }
            _ => return Err(corrupt()),
        };
        Ok(Self {
            key: key.clone(),
            settled,
        })
    }

    pub(crate) fn cell(self) -> StoredCell {
        let mut fields = vec![Value::Bytes(self.key)];
        if let Some(KeptMerge { keeper, absorbed }) = self.settled {
            fields.push(Value::Bytes(keeper));
            for (key, name) in absorbed {
                fields.extend([Value::Bytes(key), Value::name(name)]);
            }
        }
        cell(fields)
    }
}

/// The reverse of the subject's ownership entry. A preview can follow
/// one point per ancestor even when a surviving parent did not reevaluate.
// v2-guard: plain-data
pub struct EmissionSource {
    pub subject: EntityId,
    pub(crate) rank: Option<RootRank>,
}

#[derive(Clone, Copy)]
pub(crate) struct RootRank {
    pub(crate) root: EntityId,
    pub(crate) rank: u64,
}

impl EmissionSource {
    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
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

    pub(crate) fn cell(self) -> StoredCell {
        let subject = Value::Entity(self.subject);
        match self.rank {
            Some(position) => cell(vec![
                subject,
                Value::Entity(position.root),
                Value::UInt(position.rank),
            ]),
            None => cell(vec![subject]),
        }
    }
}

pub fn validate_emission(key: &RowKey, fields: &StoredCell) -> Result<(), Error> {
    if *key == source_record(key.entity()) {
        EmissionSource::decode(fields).map(drop)
    } else if key.aspect() != PRESENCE && key.item() != NO_ITEM {
        OwnershipRow::decode(fields).map(drop)
    } else {
        Err(Error::Corrupt("emitted row ownership"))
    }
}
