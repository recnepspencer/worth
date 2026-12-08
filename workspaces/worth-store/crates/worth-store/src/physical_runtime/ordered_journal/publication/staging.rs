//! Entries an owner stages to ride in the Home's next ordered-journal WAL
//! member instead of paying one member each.
//!
//! Staging never reorders durability. A staged entry holds its journal's next
//! position, and every later admission of the Home journal writer, whether a
//! single publication, a bundle or a led publication, first publishes the
//! entries staged before it. WAL order is therefore exactly staging order;
//! adjacent members only coalesce. Nothing is durable, and no receipt exists,
//! until that publication completes: a ticket answers `Staged` until then and
//! the real per-entry receipt afterwards. An owner that needs the receipt
//! sooner calls [`OrderedJournalStagedTicket::settle`], which publishes every
//! staged entry now.
use super::super::*;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

mod flush;
mod follower;
pub use follower::{
    OrderedJournalFollower, OrderedJournalFollowerFate, OrderedJournalFollowerRefusal,
    OrderedJournalFollowerScope, OrderedJournalLead,
};

/// Most entries the Home holds staged. A full stage refuses; the owner then
/// publishes on its own, which first publishes what is staged.
pub const MAXIMUM_STAGED_ENTRIES: usize = 48;
/// Most owner payload bytes the Home holds staged.
pub const MAXIMUM_STAGED_PAYLOAD_BYTES: u64 = 1 << 20;

/// One staged entry: its publication and the cell its owner observes.
pub(in crate::physical_runtime) struct StagedJournalEntry {
    pub(super) journal: OrderedJournalName,
    pub(super) publication: OrderedJournalPublication,
    pub(super) cell: Arc<Mutex<OrderedJournalStagedFate>>,
}

/// Staged entries a writer took from the stage to publish: how many, and
/// their earliest deadline. Present from the take until every taken cell has
/// left `Staged`, so a flush never reports them published early.
#[derive(Debug, Clone, Copy)]
pub(in crate::physical_runtime) struct StagedInFlight {
    entries: usize,
    deadline: PhysicalMutationDeadline,
}

/// Clears the stage's in-flight record when dropped, after the taken cells
/// settled, and wakes writers waiting on the Home journal writer.
pub(super) struct TakenStage<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
}

impl Drop for TakenStage<'_> {
    fn drop(&mut self) {
        let done = {
            let mut state = self.runtime.ordered_journal_state();
            state.in_flight = None;
            Arc::clone(&state.admitting_done)
        };
        done.notify_all();
    }
}

/// What became of a staged entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderedJournalStagedFate {
    /// Not yet published; nothing about it is durable.
    Staged,
    /// Published: the entry's real receipt.
    Committed(OrderedJournalEntry),
    /// Its publication was proven to have had no effect.
    ProvenNoEffect,
    /// Its publication's fate is unknown until recovery; the journal stays
    /// unresolved in this runtime incarnation.
    Unresolved,
    /// Its owner withdrew it before any publication.
    Withdrawn,
}

/// Why an entry could not be staged. Staging has no effect; the owner
/// publishes the entry on its own instead.
#[derive(Debug)]
#[non_exhaustive]
pub enum OrderedJournalStageDenial {
    Shutdown(crate::physical_runtime::ShutdownFenceDenial),
    EmptyPayload,
    /// The journal holds an indeterminate entry until reopen.
    Unresolved {
        position: u64,
    },
    /// The publication is not at the journal's next staged position.
    PositionMismatch {
        next: u64,
        requested: u64,
    },
    /// A writer is publishing this journal; its head is not stable.
    WriterBusy,
    /// The stage holds its maximum entries or bytes.
    Full,
    /// Every staged entry shares one placement policy.
    PlacementMismatch,
    /// The Home publishes each entry as its own WAL member.
    CoalescingDisabled,
    Read(OrderedJournalReadFailure),
}

/// An owner's handle on one staged entry.
#[derive(Clone)]
pub struct OrderedJournalStagedTicket {
    cell: Arc<Mutex<OrderedJournalStagedFate>>,
    journal: OrderedJournalName,
    position: u64,
    payload_sha256: [u8; 32],
    payload_bytes: u64,
}

impl std::fmt::Debug for OrderedJournalStagedTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrderedJournalStagedTicket")
            .field("journal", &self.journal)
            .field("position", &self.position)
            .field("fate", &self.fate())
            .finish()
    }
}

impl OrderedJournalStagedTicket {
    pub const fn journal(&self) -> OrderedJournalName {
        self.journal
    }
    pub const fn position(&self) -> u64 {
        self.position
    }
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.payload_sha256
    }
    pub const fn payload_bytes(&self) -> u64 {
        self.payload_bytes
    }
    /// The current fate, without publishing anything.
    pub fn fate(&self) -> OrderedJournalStagedFate {
        *self.cell.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// The fate once every entry staged so far is published. Answers
    /// `Staged` only when the Home journal writer stayed busy past the staged
    /// entries' deadline.
    pub fn settle(&self, runtime: &ServingPhysicalRuntime) -> OrderedJournalStagedFate {
        if self.fate() == OrderedJournalStagedFate::Staged {
            runtime.flush_staged_journal_entries(None);
        }
        self.fate()
    }
    /// Removes the entry before any publication. Only a journal's last staged
    /// entry can leave, because a later one names its position.
    pub fn withdraw(&self, runtime: &ServingPhysicalRuntime) -> bool {
        let mut state = runtime.ordered_journal_state();
        let last = state
            .staged
            .iter()
            .rposition(|entry| entry.journal == self.journal);
        match last {
            Some(index) if Arc::ptr_eq(&state.staged[index].cell, &self.cell) => {
                let entry = state.staged.remove(index);
                *entry.cell.lock().unwrap_or_else(|p| p.into_inner()) =
                    OrderedJournalStagedFate::Withdrawn;
                drop(state);
                true
            }
            _ => false,
        }
    }
}

impl OrderedJournal<'_> {
    /// The position the next staged or published entry of this journal takes:
    /// one past its last staged entry, or past its durable head.
    pub fn next_staged_position(&self) -> Result<u64, OrderedJournalReadFailure> {
        let _operation = self.runtime.enter_serving_operation().map_err(|denial| {
            OrderedJournalReadFailure::Protection(
                crate::physical_runtime::PhysicalReadProtectionDenial::Shutdown(denial),
            )
        })?;
        let staged = self
            .runtime
            .ordered_journal_state()
            .staged
            .iter()
            .rev()
            .find(|entry| entry.journal == self.name)
            .map(|entry| entry.publication.position);
        let base = match staged {
            Some(position) => position,
            None => self.head_position()?,
        };
        base.checked_add(1)
            .ok_or(OrderedJournalReadFailure::Damaged)
    }

    /// Stages `publication` to ride in the Home's next ordered-journal
    /// publication. See the module documentation for its durability order.
    pub fn stage(
        &self,
        publication: OrderedJournalPublication,
    ) -> Result<OrderedJournalStagedTicket, OrderedJournalStageDenial> {
        use OrderedJournalStageDenial as Denial;
        let _operation = self
            .runtime
            .enter_serving_operation()
            .map_err(Denial::Shutdown)?;
        if publication.payload.is_empty() {
            return Err(Denial::EmptyPayload);
        }
        let payload_sha256: [u8; 32] = Sha256::digest(&publication.payload).into();
        let mut state = self.runtime.ordered_journal_state();
        if state.coalescing_disabled || state.stage_sealed_for_close {
            return Err(Denial::CoalescingDisabled);
        }
        if let Some(position) = state.unresolved_first(self.name) {
            return Err(Denial::Unresolved { position });
        }
        let staged_last = state
            .staged
            .iter()
            .rev()
            .find(|entry| entry.journal == self.name)
            .map(|entry| entry.publication.position);
        let base = match staged_last {
            Some(position) => position,
            None => {
                // Only the writer advances a durable head; with none admitted
                // the head read under this lock is the head the entry follows.
                let active = state
                    .active
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                    .is_some_and(|active| active.state().live);
                if state.admitting || active {
                    return Err(Denial::WriterBusy);
                }
                self.head_position().map_err(Denial::Read)?
            }
        };
        let next = base.checked_add(1).ok_or(Denial::Full)?;
        if publication.position != next {
            return Err(Denial::PositionMismatch {
                next,
                requested: publication.position,
            });
        }
        let staged_bytes: u64 = state
            .staged
            .iter()
            .map(|entry| entry.publication.payload.len() as u64)
            .sum();
        let payload_bytes = publication.payload.len() as u64;
        if state.staged.len() >= MAXIMUM_STAGED_ENTRIES
            || staged_bytes.saturating_add(payload_bytes) > MAXIMUM_STAGED_PAYLOAD_BYTES
        {
            return Err(Denial::Full);
        }
        if state
            .staged
            .first()
            .is_some_and(|first| first.publication.placement != publication.placement)
        {
            return Err(Denial::PlacementMismatch);
        }
        let cell = Arc::new(Mutex::new(OrderedJournalStagedFate::Staged));
        let ticket = OrderedJournalStagedTicket {
            cell: cell.clone(),
            journal: self.name,
            position: publication.position,
            payload_sha256,
            payload_bytes,
        };
        state.staged.push(StagedJournalEntry {
            journal: self.name,
            publication,
            cell,
        });
        Ok(ticket)
    }

    fn head_position(&self) -> Result<u64, OrderedJournalReadFailure> {
        let reader = self.reader()?;
        Ok(self
            .head_anchor(&reader)
            .map_or(0, worth_store_physical_format::RecordAnchor::generation))
    }
}

impl ServingPhysicalRuntime {
    /// Whether owners may stage entries to share the Home's next WAL member.
    /// Disabling publishes what is already staged.
    pub fn set_journal_coalescing(&self, enabled: bool) {
        self.ordered_journal_state().coalescing_disabled = !enabled;
        if !enabled {
            self.flush_staged_journal_entries(None);
        }
    }

    pub(in crate::physical_runtime) fn flush_stage_for_close(&self) {
        let Ok(_operation) = self.enter_serving_operation() else {
            return;
        };
        // Freeze the accepted prefix before publishing it. A concurrent
        // coalescing preference may still change, but cannot reopen the stage.
        self.ordered_journal_state().stage_sealed_for_close = true;
        self.flush_staged_journal_entries(None);
    }

    /// Entries staged and not yet settled, including those a writer is
    /// publishing now, for drains and inspection.
    pub(in crate::physical_runtime) fn discard_uncommitted_staged_journal_entries(&self) {
        let mut state = self.ordered_journal_state();
        for entry in state.staged.drain(..) {
            *entry.cell.lock().unwrap_or_else(|error| error.into_inner()) =
                OrderedJournalStagedFate::ProvenNoEffect;
        }
    }

    pub fn staged_journal_entries(&self) -> usize {
        let state = self.ordered_journal_state();
        state.staged.len() + state.in_flight.map_or(0, |taken| taken.entries)
    }

    /// Takes every staged entry under the writer the caller holds. The stage
    /// reports them in flight until the returned guard drops, which the
    /// caller does only after settling every taken cell.
    pub(super) fn take_staged(
        &self,
        _writer: &super::admission::AdmissionReservation,
    ) -> (Vec<StagedJournalEntry>, TakenStage<'_>) {
        let mut state = self.ordered_journal_state();
        let staged = std::mem::take(&mut state.staged);
        state.in_flight = staged
            .iter()
            .map(|entry| entry.publication.deadline)
            .min_by_key(|deadline| deadline.signal_deadline().get())
            .map(|deadline| StagedInFlight {
                entries: staged.len(),
                deadline,
            });
        (staged, TakenStage { runtime: self })
    }

    /// The earliest deadline among staged and in-flight entries; `None` when
    /// every entry staged so far has settled.
    fn unsettled_stage_deadline(&self) -> Option<PhysicalMutationDeadline> {
        let state = self.ordered_journal_state();
        state
            .staged
            .iter()
            .map(|entry| entry.publication.deadline)
            .chain(state.in_flight.map(|taken| taken.deadline))
            .min_by_key(|deadline| deadline.signal_deadline().get())
    }
}
