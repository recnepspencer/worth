//! Volatile transaction dependencies. Only the revision lock crosses
//! into the spine. No payload or dependency enters a commit record.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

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
pub(crate) struct Observations {
    slots: BTreeMap<Key, Required>,
    pub(crate) valid_until: Option<Timestamp>,
    /// Replaced on each decision against a new receiving root.
    pub(crate) probe_boundary: std::cell::Cell<Option<Timestamp>>,
}

impl Tx {
    /// Retain the first revision read, even when the action reads twice.
    pub fn require_observation(
        &mut self,
        slot: &Arc<ObservationRevision>,
        deadline: Timestamp,
    ) -> Result<(), Error> {
        self.rows.note_disclosure();
        // Retirement of the reporter invalidates the slot, even if its
        // revision is still pinned here after capacity was reclaimed.
        self.home
            .get_committed(&crate::constraints::principal_key(slot.key.1))?;
        let sequence = slot.current()?;
        let first = self
            .observations
            .slots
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
        self.slots.is_empty() && self.valid_until.is_none() && self.probe_boundary.get().is_none()
    }

    /// Lock once per slot in channel/subject order. Sample the authority
    /// clock after acquiring the last lock, including any wait in the age.
    pub(crate) fn check_fresh(
        &self,
        now: impl FnOnce() -> Result<Timestamp, Error>,
    ) -> Result<(), Error> {
        let mut held = Vec::with_capacity(self.slots.len());
        let mut earliest = self
            .valid_until
            .into_iter()
            .chain(self.probe_boundary.get())
            .min();
        for required in self.slots.values() {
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
            return Err(if self.slots.is_empty() {
                Error::Conflict(ConflictReason::ReadSetChanged)
            } else {
                unavailable()
            });
        }
        Ok(())
    }
}
