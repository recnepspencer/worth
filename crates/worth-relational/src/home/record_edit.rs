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

    /// Canonical address of a keyed host record. Lifecycle validation
    /// uses the same address as the writer, including on removal.
    pub fn record_id(space: &str, key: &[u8]) -> EntityId {
        use worth_id::{derive, Domain, SystemTable};
        let [a, b, c, d, e, f, g, h, i, j, k, l, ..] =
            derive(Domain::Record, &[space.as_bytes(), key]);
        EntityId::new(
            SystemTable::HostRecords.table(),
            u64::from_le_bytes([a, b, c, d, e, f, g, h]) >> 1,
            u32::from_le_bytes([i, j, k, l]),
        )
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

// A movement can carry a name and its reverse label, or a history
// entry and the exact corresponding index edit. Validate the complete
// pair against the pre-movement snapshot, never a callback-supplied tag.
impl RecordEdit<'_> {
    pub(super) fn check_lifecycle(
        &self,
        branch: BranchId,
        adding: bool,
        history: bool,
    ) -> Result<(), Error> {
        if self.writes.is_empty() {
            return Ok(());
        }
        let refused = Error::EffectPosture { branch };
        let [first, second, tail @ ..] = self.writes.as_slice() else {
            return Err(refused);
        };
        let old = self.home.get(&first.key)?;
        let row = if adding {
            if old.is_some() {
                return Err(refused);
            }
            first.after.as_deref()
        } else {
            if first.after.is_some() {
                return Err(refused);
            }
            old.as_ref().map(|a| a.cell().as_ref())
        };
        let Some([Value::Bytes(tag), fields @ ..]) = row else {
            return Err(refused);
        };
        let key = tag.as_bytes();
        let id = branch.get();
        let line = id.to_le_bytes();
        let at = |space, key: &[u8]| record_key(Self::record_id(space, key));
        if first.key == at("worth.host.branch-name", key) {
            let label = at("worth.host.branch-label", &line);
            let previous = self.home.get(&label)?;
            let paired = if adding {
                second.after.as_deref()
            } else {
                previous.as_ref().map(|a| a.cell().as_ref())
            };
            if fields == [Value::UInt(id)]
                && second.key == label
                && tail.is_empty()
                && previous.is_none() == adding
                && second.after.is_some() == adding
                && matches!(paired, Some([Value::Bytes(b), Value::Text(n)])
                    if b.as_bytes() == line && n.as_bytes() == key)
            {
                return Ok(());
            }
            return Err(refused);
        }
        if !history {
            return Err(refused);
        }
        let space = match fields {
            [Value::UInt(_), Value::Bytes(commit)]
                if key == line && commit.as_bytes().len() == 32 =>
            {
                "worth.host.history-line"
            }
            [Value::Bytes(commit), Value::UInt(_), Value::UInt(pin)]
                if *pin == id && commit.as_bytes().len() == 32 =>
            {
                "worth.host.bookmark"
            }
            _ => return Err(refused),
        };
        let index = at(space, b"\0index");
        if first.key != at(space, key) || second.key != index || first.key == index {
            return Err(refused);
        }
        let mut expected = self.home.get(&index)?.map_or_else(
            || {
                vec![Value::Bytes(worth_value::InlineBytes::from_array(
                    b"\0index",
                ))]
            },
            |row| row.cell().to_vec(),
        );
        let entry = Value::Bytes(tag.clone());
        if adding {
            expected.push(entry);
        } else {
            if let Some(pos) = expected.iter().skip(1).position(|v| *v == entry) {
                expected.remove(pos + 1);
            } else {
                return Err(refused);
            }
        }
        if second.after.as_deref() != Some(expected.as_slice()) {
            return Err(refused);
        }
        if tail.is_empty() {
            return Ok(());
        }
        let boundary = at("worth.host.history-boundary", &[]);
        if !adding
            && space == "worth.host.history-line"
            && let [write] = tail
            && write.key == boundary
        {
            let old = self.home.get(&boundary)?;
            let limit = match old.as_ref().map(|a| a.cell().as_ref()) {
                None => id,
                Some([_, Value::UInt(n)]) => id.max(*n),
                _ => return Err(refused),
            };
            if matches!(write.after.as_deref(),Some([Value::Bytes(b),Value::UInt(n)]) if b.as_bytes().is_empty() && *n==limit)
            {
                return Ok(());
            }
        }
        Err(refused)
    }
}
