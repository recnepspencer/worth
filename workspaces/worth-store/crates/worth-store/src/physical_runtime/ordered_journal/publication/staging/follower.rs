//! An entry that follows a lead entry in the same WAL member.
//!
//! One owner thread may register a follower for a lead journal. When that same
//! thread publishes the lead through [`ServingPhysicalRuntime::publish_led`],
//! the follower sees the lead's position and payload digest and supplies the
//! entries that must commit with it, or refuses the lead before any effect.
//! The follower is settled exactly once with what became of its entries.
use super::super::super::*;
use super::StagedJournalEntry;
use std::sync::Arc;
use std::thread::ThreadId;

/// The lead entry a follower answers, framed but not yet written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderedJournalLead {
    pub journal: OrderedJournalName,
    pub position: u64,
    pub payload_sha256: [u8; 32],
    /// The lead owner's own identity and digest of the entry, opaque to Store.
    pub owner_identity: u64,
    pub owner_digest: [u8; 32],
}

/// A follower's refusal: the lead must not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedJournalFollowerRefusal {
    pub detail: String,
}

/// What became of a follower's entries.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderedJournalFollowerFate {
    /// Durable with the lead: each entry's real receipt, in supplied order.
    Committed(Vec<(OrderedJournalName, OrderedJournalEntry)>),
    /// The entries were not written; the lead was (or was not) written alone.
    /// The owner publishes them through its ordinary path.
    Declined,
    /// The lead and its entries were proven to have had no effect.
    ProvenNoEffect,
    /// The member's fate is unknown until recovery.
    Unresolved,
}

/// Entries that commit with a lead entry. Called under the Home journal
/// writer: implementations must not publish ordered journals themselves.
pub trait OrderedJournalFollower: Send + Sync {
    fn follow(
        &self,
        lead: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal>;
    fn settle(&self, fate: OrderedJournalFollowerFate);
}

pub(in crate::physical_runtime) struct RegisteredFollower {
    pub(super) thread: ThreadId,
    pub(super) lead: OrderedJournalName,
    pub(super) follower: Arc<dyn OrderedJournalFollower>,
}

impl ServingPhysicalRuntime {
    /// Registers `follower` for this thread's next led publication of `lead`.
    /// One follower at a time per Home; `false` leaves the registered one.
    pub fn attach_journal_follower(
        &self,
        lead: OrderedJournalName,
        follower: Arc<dyn OrderedJournalFollower>,
    ) -> bool {
        let mut state = self.ordered_journal_state();
        if state.follower.is_some() {
            return false;
        }
        state.follower = Some(RegisteredFollower {
            thread: std::thread::current().id(),
            lead,
            follower,
        });
        true
    }

    /// Removes this thread's follower if no led publication consumed it.
    /// A consumed follower has been, or is being, settled.
    pub fn detach_journal_follower(&self) -> bool {
        let mut state = self.ordered_journal_state();
        let mine = state
            .follower
            .as_ref()
            .is_some_and(|registered| registered.thread == std::thread::current().id());
        if mine {
            state.follower = None;
        }
        mine
    }

    pub(super) fn take_follower(
        &self,
        lead: OrderedJournalName,
    ) -> Option<Arc<dyn OrderedJournalFollower>> {
        let mut state = self.ordered_journal_state();
        let mine = state.follower.as_ref().is_some_and(|registered| {
            registered.thread == std::thread::current().id() && registered.lead == lead
        });
        if mine {
            state.follower.take().map(|registered| registered.follower)
        } else {
            None
        }
    }

    /// Positions follower payloads after every staged entry and the lead,
    /// which may share a journal with them.
    pub(super) fn position_followers(
        &self,
        staged: &[StagedJournalEntry],
        (lead_journal, lead): (OrderedJournalName, &OrderedJournalPublication),
        entries: Vec<(OrderedJournalName, Vec<u8>)>,
    ) -> Result<Vec<(OrderedJournalName, OrderedJournalPublication)>, OrderedJournalReadFailure>
    {
        let mut placed: Vec<(OrderedJournalName, OrderedJournalPublication)> = Vec::new();
        for (name, payload) in entries {
            let last = placed
                .iter()
                .rev()
                .find(|(journal, _)| *journal == name)
                .map(|(_, publication)| publication.position)
                .or_else(|| (name == lead_journal).then_some(lead.position))
                .or_else(|| {
                    staged
                        .iter()
                        .rev()
                        .find(|entry| entry.journal == name)
                        .map(|entry| entry.publication.position)
                });
            let base = match last {
                Some(position) => position,
                None => OrderedJournal::new(self, name).head_position()?,
            };
            let position = base
                .checked_add(1)
                .ok_or(OrderedJournalReadFailure::Damaged)?;
            placed.push((
                name,
                OrderedJournalPublication::new(position, payload, lead.placement, lead.deadline),
            ));
        }
        Ok(placed)
    }

    /// Puts entries taken for a refused lead back at the front of the stage.
    pub(super) fn restore_staged(&self, mut staged: Vec<StagedJournalEntry>) {
        let mut state = self.ordered_journal_state();
        staged.append(&mut state.staged);
        state.staged = staged;
    }
}
