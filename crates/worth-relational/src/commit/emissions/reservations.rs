//! A pool holds each restored entity once. Lending changes its physical
//! location, but the lender remains a claimant until its next plan.
//! Restored births participate too, so a temporary loan can go either way.
use super::names::held;
use super::{Error, Tx};
use crate::kernel::{split_handoff, split_revival, SplitAction};
use crate::naming::{NameHolder, NameState, Record};
use std::collections::BTreeMap;
use worth_id::EntityId;

#[derive(Clone)]
struct Reservation {
    slot: usize,
    // Birth plans already publish through the naming batch.
    split: Option<Record>,
}

#[derive(Clone, Default)]
pub(super) struct Reservations {
    by_child: BTreeMap<EntityId, Reservation>,
    // Stable dense indices for the verified handoff table. Withdrawals
    // leave other indices alone, even when the last writer leaves.
    writers: Vec<Vec<[u8; 16]>>,
}

impl Reservations {
    pub(super) fn contains(&self, child: EntityId) -> bool {
        self.by_child.contains_key(&child)
    }

    pub(super) fn reserve(
        &mut self,
        child: EntityId,
        subject: EntityId,
        split: Option<Record>,
    ) -> Result<(), Error> {
        let entry = self.by_child.entry(child).or_insert_with(|| {
            let slot = self.writers.len();
            self.writers.push(Vec::new());
            Reservation { slot, split }
        });
        let action = split_handoff(&mut self.writers, entry.slot, subject.to_le_bytes(), None);
        if action != SplitAction::Pending {
            return Err(Error::Corrupt("premature restoration decision"));
        }
        Ok(())
    }

    pub(super) fn release(&mut self, child: EntityId, subject: EntityId) -> Result<(), Error> {
        let Some(entry) = self.by_child.get(&child) else {
            return Ok(());
        };
        let slot = entry.slot;
        let writer = subject.to_le_bytes();
        let i = self
            .writers
            .get(slot)
            .and_then(|row| row.iter().position(|w| *w == writer))
            .ok_or(Error::Corrupt("missing restoration claim"))?;
        match split_handoff(&mut self.writers, slot, writer, Some(i)) {
            SplitAction::Discard => {
                self.by_child.remove(&child);
            }
            SplitAction::Pending => {}
            SplitAction::Revive(_) | SplitAction::KeepLanded(_) | SplitAction::Refuse => {
                return Err(Error::Corrupt("premature restoration decision"));
            }
        }
        Ok(())
    }

    fn decision(&self, slot: usize, already_landed: bool) -> Result<SplitAction, Error> {
        let writers = self
            .writers
            .get(slot)
            .ok_or(Error::Corrupt("missing restoration slot"))?;
        Ok(split_revival(writers, true, already_landed))
    }

    pub(super) fn contested(&self, child: EntityId) -> Result<bool, Error> {
        match self.by_child.get(&child) {
            Some(entry) => Ok(self.decision(entry.slot, false)? == SplitAction::Refuse),
            None => Ok(false),
        }
    }

    pub(super) fn settle(
        &mut self,
        tx: &mut Tx,
        child: EntityId,
        subject: EntityId,
    ) -> Result<(), Error> {
        let Some(entry) = self.by_child.remove(&child) else {
            return Ok(());
        };
        // An earlier boundary may have landed this name before deferring the writer.
        let already_landed = match &entry.split {
            Some(record) => held(tx, child)? == Some(record.name),
            None => false,
        };
        match self.decision(entry.slot, already_landed)? {
            SplitAction::KeepLanded(writer) if writer == subject.to_le_bytes() => Ok(()),
            SplitAction::Revive(writer) if writer == subject.to_le_bytes() => {
                if let Some(mut record) = entry.split {
                    record.state = NameState::Live {
                        holder: NameHolder::Entity(child),
                    };
                    tx.with_naming(|n| n.revive(record))?;
                }
                Ok(())
            }
            SplitAction::Refuse => Err(Error::Naming("multiple claims on a restored holder")),
            SplitAction::Pending
            | SplitAction::Discard
            | SplitAction::Revive(_)
            | SplitAction::KeepLanded(_) => Err(Error::Corrupt("restoration claimant changed")),
        }
    }
}
