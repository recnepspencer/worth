//! Volatile rows: observed channels — presence, progress, live readings —
//! shared with every reader at once but never logged, so a reopen starts
//! them empty and they can never conflict with a commit. Their tree is
//! never flushed, so its nodes stay in memory and never reach a page.

use worth_id::{CommitSeq, EntityId, RecoveryEpoch, SchemaAspectId, Stamp};
use worth_value::Value;

use super::Home;
use crate::Error;
use worth_relational::{cell, RowChange, RowKey, Scope};

fn channel_key(channel: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(Scope::Volatile, 0, channel, aspect)
}

impl Home {
    /// Publishes `fields` on `channel` (`None` clears it); answers the
    /// observation's sequence number.
    pub fn observe(
        &self,
        channel: EntityId,
        aspect: SchemaAspectId,
        fields: Option<Vec<Value>>,
    ) -> Result<u64, Error> {
        if fields.iter().flatten().any(|v| matches!(v, Value::Blob(_))) {
            return Err(worth_relational::unavailable());
        }
        let mut volatile = self.shared.volatile.write().map_err(|_| Error::Poisoned)?;
        volatile.1 += 1;
        let sequence = volatile.1;
        let key = channel_key(channel, aspect);
        let change = RowChange {
            key,
            before: volatile.0.get(&key)?,
            after: fields.map(cell),
            phase: worth_relational::AUTHORED,
        };
        volatile.0.apply(
            &[change],
            Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(sequence)),
        )?;
        Ok(sequence)
    }

    /// The latest observation on `channel`.
    pub fn observed(
        &self,
        channel: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        let volatile = self.shared.volatile.read().map_err(|_| Error::Poisoned)?;
        Ok(volatile
            .0
            .get(&channel_key(channel, aspect))?
            .map(|row| row.cell().to_vec()))
    }
}
