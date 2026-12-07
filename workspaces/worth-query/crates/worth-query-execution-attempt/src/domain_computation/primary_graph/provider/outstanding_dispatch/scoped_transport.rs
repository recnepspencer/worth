//! Branch custody for scoped effects settled directly by the transport.
use super::super::WorthQueryPrimaryGraphProvider;
use super::*;
use worth_query_execution_contracts::facade::QueryDispatchRecordedObservation as Observation;

pub(super) struct TransportEntry {
    pub(super) branch: ProductBranchIncarnation,
    commit: CommitId,
    pub(super) in_flight: bool,
    unsettled: bool,
}

/// Keeps the original branch open during contact and until a terminal answer.
pub struct ScopedTransportDispatchLease {
    owner: OutstandingDispatchOwner,
    correlation: ExternalEffectCorrelationIdentity,
    started: bool,
    answer: Option<Observation>,
}

impl ScopedTransportDispatchLease {
    pub fn mark_contact_started(&mut self) {
        self.started = true;
    }

    pub fn observe(&mut self, answer: Observation) {
        self.answer = Some(answer);
    }
}

impl Drop for ScopedTransportDispatchLease {
    fn drop(&mut self) {
        let mut entries = self.owner.entries.lock().unwrap_or_else(|p| p.into_inner());
        let entry = entries
            .scoped_transport
            .get_mut(&self.correlation)
            .expect("the scoped transport owns its lease");
        entry.in_flight = false;
        entry.unsettled = match self.answer {
            Some(Observation::Completed) => false,
            Some(Observation::ProvenNoEffect(_)) => entry.unsettled,
            Some(Observation::Acknowledged | Observation::Unresolved(_)) => true,
            None => entry.unsettled || self.started,
        };
        if !entry.unsettled {
            let branch = entry.branch;
            entries.scoped_transport.remove(&self.correlation);
            decrement(&mut entries.by_branch, &branch);
        }
    }
}

impl OutstandingDispatchEntries {
    fn transport_only_entry(
        &mut self,
        original: &WorthQueryCommittedDispatchOutboxObservation,
        admit_new: bool,
    ) -> Result<&mut TransportEntry, WorthQueryOutstandingInFlightDenial> {
        use std::collections::btree_map::Entry;
        use WorthQueryOutstandingInFlightDenial as Denial;

        let record = original.record();
        if record.inbound().is_some() || self.by_correlation.contains_key(record.correlation()) {
            return Err(Denial::OriginalMismatch);
        }
        let branch = original
            .committed_product_publication()
            .product_incarnation();
        let commit = original.commit_reference().commit_id;
        match self.scoped_transport.entry(*record.correlation()) {
            Entry::Occupied(entry)
                if entry.get().branch == branch && entry.get().commit == commit =>
            {
                Ok(entry.into_mut())
            }
            Entry::Occupied(_) => Err(Denial::OriginalMismatch),
            Entry::Vacant(entry) if admit_new => {
                *self.by_branch.entry(branch).or_default() += 1;
                Ok(entry.insert(TransportEntry {
                    branch,
                    commit,
                    in_flight: false,
                    unsettled: false,
                }))
            }
            Entry::Vacant(_) => Err(Denial::Missing),
        }
    }
}

impl WorthQueryPrimaryGraphProvider {
    /// Reserve transport-only custody under the original branch's commit lane.
    pub fn begin_scoped_transport_dispatch(
        &self,
        original: &WorthQueryCommittedDispatchOutboxObservation,
        admit_new: bool,
    ) -> Result<ScopedTransportDispatchLease, WorthQueryOutstandingInFlightDenial> {
        let mut entries = self
            .outstanding_dispatch
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let entry = entries.transport_only_entry(original, admit_new)?;
        if entry.in_flight {
            return Err(WorthQueryOutstandingInFlightDenial::CapacityExhausted);
        }
        entry.in_flight = true;
        Ok(ScopedTransportDispatchLease {
            owner: self.outstanding_dispatch.clone(),
            correlation: *original.record().correlation(),
            started: false,
            answer: None,
        })
    }

    pub(super) fn readmit_scoped_transport_dispatch(
        &self,
        original: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<(), WorthQueryOutstandingInFlightDenial> {
        let mut entries = self
            .outstanding_dispatch
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        entries.transport_only_entry(original, true)?.unsettled = true;
        Ok(())
    }
}
