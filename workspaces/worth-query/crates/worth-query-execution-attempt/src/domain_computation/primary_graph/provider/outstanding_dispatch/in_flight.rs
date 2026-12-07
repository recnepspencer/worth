//! Physical dispatch lease transferred into Completed recovery custody.

use std::sync::{Arc, Mutex};

use super::{decrement, OutstandingDispatchOwner};
use crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation;
use worth_query_execution_contracts::facade::ExternalEffectCorrelationIdentity;

pub use worth_query_execution_lineage::facade::primary_graph::provider::outstanding_dispatch::WorthQueryOutstandingInFlightDenial;

/// Move-only claim that keeps the original dispatch's finite capacity charge
/// while a physical send or its Completed recovery custody may still act.
pub struct OutstandingDispatchInFlightLease {
    owner: OutstandingDispatchOwner,
    basis_retention: Arc<Mutex<super::super::session_commit::WorthQueryReceiptBasisRetentionStore>>,
    correlation: ExternalEffectCorrelationIdentity,
    release_when_uncontacted: bool,
}

impl OutstandingDispatchOwner {
    pub(in crate::domain_computation::primary_graph::provider) fn contact_started(
        &self,
        correlation: &ExternalEffectCorrelationIdentity,
    ) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .by_correlation
            .get(correlation)
            .is_some_and(|entry| entry.contact_started)
    }

    pub fn begin_in_flight(
        &self,
        original: &WorthQueryCommittedDispatchOutboxObservation,
        basis_retention: Arc<
            Mutex<super::super::session_commit::WorthQueryReceiptBasisRetentionStore>,
        >,
    ) -> Result<OutstandingDispatchInFlightLease, WorthQueryOutstandingInFlightDenial> {
        use WorthQueryOutstandingInFlightDenial as Denial;
        let record = original.record();
        let contract = record.inbound().ok_or(Denial::OriginalMismatch)?;
        let publication = original.committed_product_publication();
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = entries
            .by_correlation
            .get_mut(record.correlation())
            .ok_or(Denial::Missing)?;
        let commit = entry.commit.ok_or(Denial::PendingPublication)?;
        if entry.contract != *contract
            || commit != original.commit_reference().commit_id
            || publication.relational_commit() != original.commit_reference()
            || entry.branch != *publication.product_branch()
            || entry.incarnation != publication.product_incarnation()
            || entry
                .original
                .as_ref()
                .is_none_or(|source| !source.matches(publication))
        {
            return Err(Denial::OriginalMismatch);
        }
        if entry.terminal_world.is_some() {
            return Err(Denial::TerminalReached);
        }
        if entry.awaiting_atomic_completion {
            return Err(Denial::CompletionPublicationPending);
        }
        let next = entry
            .in_flight
            .checked_add(1)
            .ok_or(Denial::CapacityExhausted)?;
        if next
            > contract
                .limits()
                .maximum_outstanding_dispatch_provenance
                .get()
        {
            return Err(Denial::CapacityExhausted);
        }
        entry.in_flight = next;
        Ok(OutstandingDispatchInFlightLease {
            owner: self.clone(),
            basis_retention,
            correlation: *record.correlation(),
            release_when_uncontacted: false,
        })
    }
}

impl OutstandingDispatchInFlightLease {
    /// Give back a scoped reservation if the last attempt stops before contact.
    pub fn releasing_uncontacted(mut self) -> Self {
        self.release_when_uncontacted = true;
        self
    }

    /// Retain custody once an external provider may have observed the effect.
    pub fn mark_contact_started(&self) {
        self.owner
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .by_correlation
            .get_mut(&self.correlation)
            .expect("in-flight dispatch retains its original owner")
            .contact_started = true;
    }

    /// Retain physical completion on the original owner until signed publication.
    pub fn await_atomic_completion(&self) {
        let mut entries = self.owner.entries.lock().unwrap_or_else(|p| p.into_inner());
        let entry = entries
            .by_correlation
            .get_mut(&self.correlation)
            .expect("in-flight dispatch retains its original owner");
        debug_assert!(entry.contract.completion_operation().is_some());
        entry.awaiting_atomic_completion = true;
    }
}

impl Drop for OutstandingDispatchInFlightLease {
    fn drop(&mut self) {
        let mut basis = self
            .basis_retention
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut entries = self
            .owner
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(entry) = entries.by_correlation.get_mut(&self.correlation) else {
            return;
        };
        assert!(
            entry.in_flight > 0,
            "in-flight dispatch lease remains counted"
        );
        entry.in_flight -= 1;
        let releasable = entry.terminal_world.is_some()
            || (self.release_when_uncontacted && !entry.contact_started);
        if entry.in_flight != 0 || !releasable {
            return;
        }
        let Some(commit) = entry.commit else {
            return;
        };
        let has_live_basis = entry
            .original
            .as_ref()
            .is_some_and(super::OutstandingDispatchOriginal::has_live_basis);
        if has_live_basis && !basis.has_mandatory(commit) {
            return;
        }
        let removed = entries
            .by_correlation
            .remove(&self.correlation)
            .expect("lease owner remains");
        decrement(&mut entries.counts, &removed.contract);
        decrement(&mut entries.by_branch, &removed.incarnation);
        if has_live_basis {
            basis.release_mandatory(commit);
        }
    }
}
