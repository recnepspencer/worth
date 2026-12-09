//! Home records: the host's own (branch names, history lines, bookmarks,
//! commit metadata, compute checkpoints and blob custody) and the
//! program's keyed records and home entities. Each is a home row of the
//! spine's records cluster — authoritative, durable, never rewound by undo
//! or checkout and never evicted like a tier-two memo — and the host's own
//! are written in a home-only transaction that moves no branch head and
//! wakes no subscriber. A volatile record is observed instead: shared at
//! once, never logged.

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{RecordWrites, Tx, MAIN};
use worth_value::{InlineBytes, Value};

use super::Core;
use crate::schema::name_id;
use crate::Error;

/// One record: a key within a named space of host records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RecordKey {
    id: EntityId,
}

impl RecordKey {
    /// The record `key` names in `space`.
    pub(crate) fn of(space: &str, key: &[u8]) -> Self {
        let digest = blake3::Hasher::new_derive_key("worth.host.record.v1")
            .update(space.as_bytes())
            .update(&[0])
            .update(key)
            .finalize();
        let bytes = digest.as_bytes();
        let slot = u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) >> 1;
        let generation = u32::from_le_bytes(bytes[8..12].try_into().expect("four bytes"));
        let table = TableId::new(name_id("table", "worth.host.record"));
        Self {
            id: EntityId::new(table, slot, generation),
        }
    }
}

pub(crate) fn bytes(key: &[u8]) -> Value {
    Value::Bytes(InlineBytes::try_new(key.to_vec()).expect("host record keys are short"))
}

/// A record's fields, written under its key bytes so a digest collision
/// reads as absent rather than as another record.
fn stored(key: &[u8], fields: Vec<Value>) -> Vec<Value> {
    let mut row = Vec::with_capacity(fields.len() + 1);
    row.push(bytes(key));
    row.extend(fields);
    row
}

/// Writes record `key` of `space` (unindexed) in `tx`, so it lands with
/// whatever `tx` commits.
pub(crate) fn put_record_in(
    tx: &mut Tx,
    space: &str,
    key: &[u8],
    fields: Vec<Value>,
) -> Result<(), Error> {
    tx.put_record(RecordKey::of(space, key).id, stored(key, fields))?;
    Ok(())
}

impl Core {
    /// The fields of record `key` of `space`, if it exists.
    pub(crate) fn record(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let mut tx = self.rel.begin(MAIN)?;
        let found = tx.record(RecordKey::of(space, key).id)?;
        Ok(match found {
            Some(mut row) if row.first() == Some(&bytes(key)) => {
                row.remove(0);
                Some(row)
            }
            _ => None,
        })
    }

    /// Observes record `key` of `space` (`None` clears it): shared with
    /// every reader at once, never logged, gone on reopen.
    pub(crate) fn observe_record(
        &self,
        space: &str,
        key: &[u8],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        let id = RecordKey::of(space, key).id;
        let fields = fields.map(|fields| stored(key, fields));
        self.rel.observe(id, SchemaAspectId::new(1), fields)?;
        Ok(())
    }

    /// The latest observation of record `key` of `space`.
    pub(crate) fn observed_record(
        &self,
        space: &str,
        key: &[u8],
    ) -> Result<Option<Vec<Value>>, Error> {
        let found = self
            .rel
            .observed(RecordKey::of(space, key).id, SchemaAspectId::new(1))?;
        Ok(match found {
            Some(mut row) if row.first() == Some(&bytes(key)) => {
                row.remove(0);
                Some(row)
            }
            _ => None,
        })
    }

    /// The stored fields of home entity `id`, as of the home's latest
    /// commit.
    pub(crate) fn home_row(&self, id: EntityId) -> Result<Option<Vec<Value>>, Error> {
        Ok(self.rel.begin(MAIN)?.record(id)?)
    }

    /// Every key of `space` in insertion order.
    pub(crate) fn record_keys(&self, space: &str) -> Result<Vec<Vec<u8>>, Error> {
        let index = self.record(space, b"\0index")?.unwrap_or_default();
        Ok(index
            .into_iter()
            .filter_map(|value| match value {
                Value::Bytes(key) => Some(key.as_bytes().to_vec()),
                _ => None,
            })
            .collect())
    }

    /// Adds to `note` the writes that set (or with `None` delete) each
    /// record of `space`, keeping the space's index when `indexed`.
    /// Callers that read before writing hold [`Core::records`].
    pub(crate) fn note_records(
        &self,
        note: &mut RecordWrites,
        space: &str,
        writes: &[(&[u8], Option<Vec<Value>>)],
        indexed: bool,
    ) -> Result<(), Error> {
        let mut keys = match indexed {
            true => self.record_keys(space)?,
            false => Vec::new(),
        };
        for (key, fields) in writes {
            note_record(note, space, key, fields.clone());
            let held = keys.iter().position(|held| held == key);
            match (fields, held) {
                (Some(_), None) => keys.push(key.to_vec()),
                (None, Some(at)) => drop(keys.remove(at)),
                _ => {}
            }
        }
        if indexed {
            note_index(note, space, &keys);
        }
        Ok(())
    }

    /// Writes (or with `None` deletes) each record of `space` in one
    /// durable home delta, keeping the space's index when `indexed`.
    pub(crate) fn put_records(
        &self,
        space: &str,
        writes: &[(&[u8], Option<Vec<Value>>)],
        indexed: bool,
    ) -> Result<(), Error> {
        self.admit()?;
        let mut note = RecordWrites::default();
        self.note_records(&mut note, space, writes, indexed)?;
        self.rel.write_records(note)?;
        Ok(())
    }
}

/// Adds to `note` the index of `space` listing exactly `keys`.
pub(crate) fn note_index(note: &mut RecordWrites, space: &str, keys: &[Vec<u8>]) {
    let index = keys.iter().map(|key| bytes(key)).collect();
    note_record(note, space, b"\0index", Some(index));
}

/// Adds to `note` the write of record `key` of `space` alone.
pub(crate) fn note_record(
    note: &mut RecordWrites,
    space: &str,
    key: &[u8],
    fields: Option<Vec<Value>>,
) {
    note.put(
        RecordKey::of(space, key).id,
        fields.map(|fields| stored(key, fields)),
    );
}
