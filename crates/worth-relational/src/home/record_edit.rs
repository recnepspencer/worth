//! Global records edited in one root delta: every read sees the newest
//! root under the writer lock and the edit's own earlier writes, so a
//! read-modify-write of a record (an index, a registry) lands atomically
//! with whatever the delta also moves, and no caller serializes them.

use std::collections::BTreeMap;

use worth_id::{BranchId, CommitId, EntityId};
use worth_value::Value;

use super::receipt::Receipt;
use super::Home;
use crate::commit::{record_key, RootDelta};
use crate::lifecycle::{admit, WriteRecordsOp};
use crate::rows::{cell, LoggedWrite, RowKey, RowSpace};
use crate::Error;

/// The global records one root delta reads and writes.
pub struct RecordEdit<'r> {
    home: &'r RowSpace,
    writes: Vec<LoggedWrite>,
}

impl<'r> RecordEdit<'r> {
    pub(crate) fn over(home: &'r RowSpace) -> Self {
        Self {
            home,
            writes: Vec::new(),
        }
    }

    /// The fields of global record `record`: this edit's last write of it,
    /// else the newest root's.
    pub fn get(&self, record: EntityId) -> Result<Option<Vec<Value>>, Error> {
        let key = record_key(record);
        if let Some(write) = self.writes.iter().rev().find(|write| write.key == key) {
            return Ok(write.after.as_ref().map(|fields| fields.to_vec()));
        }
        Ok(self.home.get(&key)?.map(|row| row.cell().to_vec()))
    }

    /// Writes global record `record` (`None` deletes it). A later write of
    /// the same record in one edit replaces an earlier one.
    pub fn put(&mut self, record: EntityId, fields: Option<Vec<Value>>) {
        self.writes
            .push(LoggedWrite::authored(record_key(record), fields.map(cell)));
    }

    /// The delta's home writes: the last write of each key wins, a
    /// deletion of an absent row is dropped, and keys are in order.
    pub(crate) fn settled(self, beside: Vec<LoggedWrite>) -> Result<Vec<LoggedWrite>, Error> {
        let mut last: BTreeMap<RowKey, LoggedWrite> = BTreeMap::new();
        for write in beside.into_iter().chain(self.writes) {
            last.insert(write.key, write);
        }
        let mut kept = Vec::with_capacity(last.len());
        for (key, write) in last {
            if write.after.is_some() || self.home.get(&key)?.is_some() {
                kept.push(write);
            }
        }
        Ok(kept)
    }
}

/// The note of a fork that edits no record.
pub fn no_note(_: &mut RecordEdit<'_>, _: BranchId, _: CommitId) -> Result<(), Error> {
    Ok(())
}

/// The note of a close discarding a branch that names no record.
pub fn no_record(_: &mut RecordEdit<'_>, _: BranchId) -> Result<(), Error> {
    Ok(())
}

impl Home {
    /// Runs `edit` against the newest root's records under the home lane
    /// and publishes what it wrote as one durable delta. A refusal of
    /// `edit` publishes nothing and is returned as it was raised.
    pub fn edit_records<R, E: From<Error>>(
        &self,
        edit: impl FnOnce(&mut RecordEdit<'_>) -> Result<R, E>,
    ) -> Result<(R, Receipt), E> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let mut answer = None;
        let receipt = self.moved_with(&pass, &[], |root| {
            let mut records = RecordEdit::over(&root.home_rows);
            answer = Some(edit(&mut records)?);
            Ok::<_, E>(RootDelta::Home {
                writes: records.settled(Vec::new())?,
                effects: Vec::new(),
            })
        })?;
        Ok((answer.ok_or(Error::Poisoned)?, receipt))
    }
}
