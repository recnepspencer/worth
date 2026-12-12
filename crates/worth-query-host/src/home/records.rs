//! Program records and home entities use keyed global rows. Branch
//! registries and compute checkpoints have closed relational operations.

use worth_id::{EntityId, SchemaAspectId};
use worth_relational::HomeRecords as Snapshot;
use worth_value::{InlineBytes, Value};

use super::Core;
use crate::schema::HomeLayout;
use crate::Error;

/// A record that does not decode.
pub(crate) fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

/// `key` admitted as the bytes a record stores beside its fields: refused
/// only past the longest byte string a value holds.
fn key_bytes(key: &[u8]) -> Result<InlineBytes, Error> {
    Ok(InlineBytes::try_new(key.to_vec())?)
}

/// The space program keyed records of `home` live in.
pub(crate) fn program_space(home: &HomeLayout) -> String {
    format!("worth.record.{}", home.name)
}

/// The global record a program keyed record of `home` under `key` is, and
/// the row it stores for `fields` (`None` stores none).
pub(crate) fn program_record(
    home: &HomeLayout,
    key: &[u8],
    fields: Option<Vec<Value>>,
) -> Result<(EntityId, Option<Vec<Value>>), Error> {
    let id = Snapshot::record_id(&program_space(home), key);
    let stored = fields.map(|fields| key_bytes(key).map(|bytes| stored(bytes, fields)));
    Ok((id, stored.transpose()?))
}

/// A record's fields, written under its key bytes so a digest collision
/// reads as absent rather than as another record.
fn stored(key: InlineBytes, fields: Vec<Value>) -> Vec<Value> {
    let mut row = Vec::with_capacity(fields.len() + 1);
    row.push(Value::Bytes(key));
    row.extend(fields);
    row
}

/// The fields of `row` when it was stored under `key`; `None` for a
/// digest collision.
fn unstored(row: Option<Vec<Value>>, key: &[u8]) -> Option<Vec<Value>> {
    let mut row = row?;
    match row.first() {
        Some(Value::Bytes(tag)) if tag.as_bytes() == key => {
            row.remove(0);
            Some(row)
        }
        _ => None,
    }
}

/// The home tier's records: never rewound with a branch, never evicted.
pub(crate) struct HomeRecords<'c> {
    core: &'c Core,
}

impl Core {
    pub(crate) fn records(&self) -> HomeRecords<'_> {
        HomeRecords { core: self }
    }
}

impl HomeRecords<'_> {
    /// The record `id` as of the home's latest commit.
    fn row(&self, id: EntityId) -> Result<Option<Vec<Value>>, Error> {
        Ok(self.core.rel.home_records()?.get(id)?)
    }

    /// The untyped record `key` of `space`.
    pub(crate) fn fields(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        Ok(unstored(self.row(Snapshot::record_id(space, key))?, key))
    }

    /// The stored fields of home entity `id`.
    pub(crate) fn home_row(&self, id: EntityId) -> Result<Option<Vec<Value>>, Error> {
        self.row(id)
    }

    /// Observes record `key` of `space` (`None` clears it): shared with
    /// every reader at once, never logged, gone on reopen.
    pub(crate) fn observe(
        &self,
        space: &str,
        key: &[u8],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        let stored = fields.map(|fields| key_bytes(key).map(|bytes| stored(bytes, fields)));
        let id = Snapshot::record_id(space, key);
        self.core
            .rel
            .observe(id, SchemaAspectId::new(1), stored.transpose()?)?;
        Ok(())
    }

    /// The latest observation of record `key` of `space`.
    pub(crate) fn observed(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let found =
            (self.core.rel).observed(Snapshot::record_id(space, key), SchemaAspectId::new(1))?;
        Ok(unstored(found, key))
    }
}
