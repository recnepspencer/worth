//! Home records: the host's own (branch names, history lines, bookmarks,
//! commit journal, compute checkpoints and blob custody) and the program's
//! keyed records and home entities. Each is a home row of the spine's
//! records cluster — authoritative, durable, never rewound by undo or
//! checkout and never evicted like a tier-two memo. A volatile record is
//! observed instead: shared at once, never logged.
//!
//! Records are reached only through [`HomeRecords`], the home tier's
//! handle: reads see the home's latest root, and every write is one
//! [`RecordTxn`] the spine runs against its newest root under the writer
//! lock, so a read-modify-write of a record or a space's index is atomic
//! without any lock of the host's own.

use worth_id::{derive, Domain, EntityId, SchemaAspectId, TableId};
use worth_relational::{RecordEdit, Tx, MAIN};
use worth_value::{InlineBytes, Value};

use super::Core;
use crate::schema::{digest_u32_after_u64, digest_u64, name_id};
use crate::Error;

/// A typed host record: the space its keys live in and the one codec of
/// its fields.
pub(crate) trait HostRecord: Sized {
    const SPACE: &'static str;
    /// Whether the space keeps an index of its keys, in insertion order.
    const INDEXED: bool;
    fn key(&self) -> Vec<u8>;
    fn fields(&self) -> Vec<Value>;
    /// The record stored under `key` with `fields`; refused as corrupt
    /// when they do not decode.
    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error>;
}

/// A record that does not decode.
pub(crate) fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

/// The global record `key` names in `space`.
fn record_id(space: &str, key: &[u8]) -> EntityId {
    let digest = derive(Domain::Record, &[space.as_bytes(), key]);
    let table = TableId::new(name_id("table", "worth.host.record"));
    EntityId::new(
        table,
        digest_u64(&digest) >> 1,
        digest_u32_after_u64(&digest),
    )
}

/// `key` admitted as the bytes a record stores beside its fields: refused
/// only past the longest byte string a value holds.
fn key_bytes(key: &[u8]) -> Result<InlineBytes, Error> {
    Ok(InlineBytes::try_new(key.to_vec())?)
}

/// The key of a space's index record.
const INDEX: &[u8] = b"\0index";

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

fn decoded<R: HostRecord>(row: Option<Vec<Value>>, key: &[u8]) -> Result<Option<R>, Error> {
    unstored(row, key)
        .map(|fields| R::decode(key, &fields))
        .transpose()
}

/// The keys an index record lists.
fn indexed(row: Option<Vec<Value>>) -> Vec<InlineBytes> {
    (unstored(row, INDEX).unwrap_or_default().into_iter())
        .filter_map(|value| {
            if let Value::Bytes(key) = value {
                Some(key)
            } else {
                None
            }
        })
        .collect()
}

/// The writes of one atomic edit of home records.
pub(crate) struct RecordTxn<'e, 'r> {
    edit: &'e mut RecordEdit<'r>,
}

impl<'e, 'r> RecordTxn<'e, 'r> {
    pub(crate) fn new(edit: &'e mut RecordEdit<'r>) -> Self {
        Self { edit }
    }

    pub(crate) fn get<R: HostRecord>(&self, key: &[u8]) -> Result<Option<R>, Error> {
        decoded(self.edit.get(record_id(R::SPACE, key))?, key)
    }

    /// Every key of `R`'s space, in insertion order.
    pub(crate) fn keys<R: HostRecord>(&self) -> Result<Vec<InlineBytes>, Error> {
        Ok(indexed(self.edit.get(record_id(R::SPACE, INDEX))?))
    }

    /// Writes `record`, replacing the one under its key.
    pub(crate) fn put<R: HostRecord>(&mut self, record: &R) -> Result<(), Error> {
        self.write::<R>(&record.key(), Some(record.fields()))
    }

    /// Removes the record of `R` under `key`.
    pub(crate) fn remove<R: HostRecord>(&mut self, key: &[u8]) -> Result<(), Error> {
        self.write::<R>(key, None)
    }

    fn write<R: HostRecord>(
        &mut self,
        key: &[u8],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        let bytes = key_bytes(key)?;
        let present = fields.is_some();
        self.put_fields(R::SPACE, key, fields)?;
        if R::INDEXED {
            let mut keys = self.keys::<R>()?;
            let held = keys.iter().position(|held| *held == bytes);
            match (present, held) {
                (true, None) => keys.push(bytes),
                (false, Some(at)) => drop(keys.remove(at)),
                (true, Some(_)) | (false, None) => return Ok(()),
            }
            let index = keys.into_iter().map(Value::Bytes).collect();
            self.put_fields(R::SPACE, INDEX, Some(index))?;
        }
        Ok(())
    }

    /// Writes (or with `None` deletes) the untyped, unindexed record `key`
    /// of `space`: a program's keyed record, whose layout is its codec.
    pub(crate) fn put_fields(
        &mut self,
        space: &str,
        key: &[u8],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        let stored = fields.map(|fields| key_bytes(key).map(|bytes| stored(bytes, fields)));
        self.edit.put(record_id(space, key), stored.transpose()?);
        Ok(())
    }
}

/// Writes `record` in `tx`, so it lands with whatever `tx` commits. Its
/// space must be unindexed: `tx` cannot read-modify-write the index
/// atomically, so an indexed record is refused at compile time.
pub(crate) fn put_in<R: HostRecord>(tx: &mut Tx, record: &R) -> Result<(), Error> {
    const { assert!(!R::INDEXED) };
    let key = record.key();
    let fields = stored(key_bytes(&key)?, record.fields());
    tx.put_record(record_id(R::SPACE, &key), fields)?;
    Ok(())
}

/// The record of `R` under `key` as `tx` reads it.
pub(crate) fn get_in<R: HostRecord>(tx: &mut Tx, key: &[u8]) -> Result<Option<R>, Error> {
    decoded(tx.record(record_id(R::SPACE, key))?, key)
}

/// The record of `R` under `key` as of `rel`'s latest commit, for what a
/// home reads while it opens, before its [`HomeRecords`] exist.
pub(crate) fn read_stored<R: HostRecord>(
    rel: &worth_relational::Home,
    key: &[u8],
) -> Result<Option<R>, Error> {
    decoded(
        rel.begin(MAIN, None)?.record(record_id(R::SPACE, key))?,
        key,
    )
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
        Ok(self.core.rel.begin(MAIN, None)?.record(id)?)
    }

    pub(crate) fn get<R: HostRecord>(&self, key: &[u8]) -> Result<Option<R>, Error> {
        decoded(self.row(record_id(R::SPACE, key))?, key)
    }

    /// Every record of indexed space `R`, in insertion order, read from
    /// one root: the index and every entry it lists come from the same
    /// commit, so a concurrent edit never tears the listing.
    pub(crate) fn list<R: HostRecord>(&self) -> Result<Vec<R>, Error> {
        const { assert!(R::INDEXED) };
        let mut snapshot = self.core.rel.begin(MAIN, None)?;
        let index = snapshot.record(record_id(R::SPACE, INDEX))?;
        indexed(index)
            .iter()
            .map(|key| {
                let row = snapshot.record(record_id(R::SPACE, key.as_bytes()))?;
                decoded::<R>(row, key.as_bytes())?.ok_or_else(|| corrupt("record index"))
            })
            .collect()
    }

    /// The untyped record `key` of `space`.
    pub(crate) fn fields(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        Ok(unstored(self.row(record_id(space, key))?, key))
    }

    /// The stored fields of home entity `id`.
    pub(crate) fn home_row(&self, id: EntityId) -> Result<Option<Vec<Value>>, Error> {
        self.row(id)
    }

    /// Runs `edit` as one atomic, durable edit of home records.
    pub(crate) fn edit<T>(
        &self,
        edit: impl FnOnce(&mut RecordTxn<'_, '_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (answer, _) =
            (self.core.rel).edit_records(|records| edit(&mut RecordTxn::new(records)))?;
        Ok(answer)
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
        let id = record_id(space, key);
        self.core
            .rel
            .observe(id, SchemaAspectId::new(1), stored.transpose()?)?;
        Ok(())
    }

    /// The latest observation of record `key` of `space`.
    pub(crate) fn observed(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let found = (self.core.rel).observed(record_id(space, key), SchemaAspectId::new(1))?;
        Ok(unstored(found, key))
    }
}
