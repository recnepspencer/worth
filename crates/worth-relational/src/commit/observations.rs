//! Volatile transaction dependencies. Only the revision lock crosses
//! into the spine. No payload or dependency enters a commit record.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::EntityId;
use worth_value::Timestamp;

use super::Tx;
use crate::{ConflictReason, Error};

type Key = (&'static str, EntityId);

/// A single slot's monotone sequence is also its publication revision.
/// The owner serializes payload access and advances this before replacing
/// the bytes. The publication fence never needs the owner's map lock.
pub struct ObservationRevision {
    key: Key,
    sequence: Mutex<u64>,
}

impl ObservationRevision {
    pub fn new(channel: &'static str, subject: EntityId, sequence: u64) -> Self {
        Self {
            key: (channel, subject),
            sequence: Mutex::new(sequence),
        }
    }

    pub fn current(&self) -> Result<u64, Error> {
        Ok(*self.sequence.lock().map_err(|_| Error::Poisoned)?)
    }

    pub fn advance(&self, sequence: u64) -> Result<(), Error> {
        let mut current = self.sequence.lock().map_err(|_| Error::Poisoned)?;
        if sequence <= *current {
            return Err(unavailable());
        }
        *current = sequence;
        Ok(())
    }
}

fn unavailable() -> Error {
    Error::Conflict(ConflictReason::ObservationUnavailable)
}

struct Required {
    slot: Arc<ObservationRevision>,
    sequence: u64,
    deadline: Timestamp,
}

#[derive(Default)]
pub(crate) struct Observations(BTreeMap<Key, Required>);

impl Tx {
    /// Retain the first revision read, even when the action reads twice.
    pub fn require_observation(
        &mut self,
        slot: &Arc<ObservationRevision>,
        deadline: Timestamp,
    ) -> Result<(), Error> {
        let sequence = slot.current()?;
        let first = self
            .observations
            .0
            .entry(slot.key)
            .or_insert_with(|| Required {
                slot: slot.clone(),
                sequence,
                deadline,
            });
        if !Arc::ptr_eq(slot, &first.slot)
            || first.sequence != sequence
            || first.deadline != deadline
        {
            return Err(unavailable());
        }
        Ok(())
    }
}

impl Observations {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Lock once per slot in channel/subject order. Sample the authority
    /// clock after acquiring the last lock, including any wait in the age.
    pub(crate) fn lock_fresh(
        &self,
        now: impl FnOnce() -> Result<Timestamp, Error>,
    ) -> Result<Vec<MutexGuard<'_, u64>>, Error> {
        let mut held = Vec::with_capacity(self.0.len());
        let mut earliest = None;
        for required in self.0.values() {
            let revision = required.slot.sequence.lock().map_err(|_| Error::Poisoned)?;
            if *revision != required.sequence {
                return Err(unavailable());
            }
            earliest = Some(required.deadline.min(earliest.unwrap_or(required.deadline)));
            held.push(revision);
        }
        if let Some(deadline) = earliest
            && now()? >= deadline
        {
            return Err(unavailable());
        }
        Ok(held)
    }
}
