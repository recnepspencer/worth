//! Reconstruct finite outstanding membership from original outboxes minus canonical terminals.
use super::super::WorthQueryPrimaryGraphProvider;
use super::*;
use worth_query_execution_contracts::facade::WorthQueryCommittedDispatchOutboxReadDenial as Denial;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_runtime_world::facade::{RuntimeWorldInspectionPort, RuntimeWorldObservationPort};

impl OutstandingDispatchOwner {
    fn readmit_original(
        &self,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
        source: OutstandingDispatchOriginal,
        contact_started: bool,
        retain_basis: impl FnOnce() -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        let record = owner.record();
        let contract = record.inbound().ok_or(Denial::RecordMismatch)?;
        if !source.matches(owner.committed_product_publication()) {
            return Err(Denial::CommitMismatch);
        }
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(existing) = entries.by_correlation.get(record.correlation()) {
            return if existing.contract == *contract
                && existing
                    .original
                    .as_ref()
                    .is_some_and(|source| source.matches(owner.committed_product_publication()))
            {
                Ok(())
            } else {
                Err(Denial::RecordMismatch)
            };
        }
        let count = entries.counts.get(contract).copied().unwrap_or(0);
        if count
            >= contract
                .limits()
                .maximum_outstanding_dispatch_provenance
                .get()
        {
            return Err(Denial::RecordMismatch);
        }
        retain_basis()?;
        let publication = owner.committed_product_publication();
        entries.counts.insert(contract.clone(), count + 1);
        *entries
            .by_branch
            .entry(publication.product_incarnation())
            .or_default() += 1;
        entries.by_correlation.insert(
            *record.correlation(),
            OutstandingDispatchEntry {
                contract: contract.clone(),
                branch: publication.product_branch().clone(),
                incarnation: publication.product_incarnation(),
                commit: Some(owner.commit_reference().commit_id),
                original: Some(source),
                in_flight: 0,
                contact_started,
                awaiting_atomic_completion: false,
                terminal_world: None,
            },
        );
        Ok(())
    }
}

impl WorthQueryPrimaryGraphProvider {
    /// Reserve an original outbox with no outstanding custody before contact.
    /// The caller holds the branch commit lane through contact admission.
    pub fn reserve_dispatch_for_contact(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        original: &WorthQueryCommittedDispatchOutboxObservation,
        observation: &RuntimeWorldObservationPort,
        inspection: &RuntimeWorldInspectionPort,
    ) -> Result<(), Denial> {
        let correlation = original.record().correlation();
        if self
            .lookup_completed_inbound(correlation)
            .map_err(|_| Denial::CommittedIndexUnavailable)?
            .is_some()
        {
            return Ok(());
        }
        let evidence = self
            .completed_commit_evidence
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let live = evidence
            .observe_correlation(correlation)
            .map_err(|()| Denial::AmbiguousCorrelation)?;
        if let Some(live) = live {
            drop(evidence);
            let owner = self.observe_live_dispatch_original(execution, correlation, &live)?;
            require_same_original(original, &owner)?;
            return self.reserve_live_dispatch(execution, &owner);
        }
        let selector = evidence
            .recovered_dispatch_correlation(correlation)
            .map_err(|()| Denial::AmbiguousCorrelation)?;
        drop(evidence);
        let Some(selector) = selector else {
            return Ok(());
        };
        let (owner, world) =
            self.read_recovered_dispatch_source(execution, &selector, observation, inspection)?;
        require_same_original(original, &owner)?;
        self.outstanding_dispatch.readmit_original(
            &owner,
            OutstandingDispatchOriginal::Readmitted(world),
            false,
            || Ok(()),
        )
    }

    fn reserve_live_dispatch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<(), Denial> {
        let publication = owner.committed_product_publication();
        let basis = publication
            .retained_relational_basis()
            .ok_or(Denial::ExactCommitUnavailable)?;
        let commit = owner.commit_reference().commit_id;
        self.graph.with_runtime(execution, |runtime| {
            let mut retention = self
                .receipt_basis_retention
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            self.outstanding_dispatch.readmit_original(
                owner,
                OutstandingDispatchOriginal::Performed(publication.clone()),
                false,
                || {
                    retention.retain_dispatch_claim(commit, || {
                        runtime
                            .retain_component_basis(basis)
                            .map_err(|_| Denial::ExactCommitUnavailable)
                    })
                },
            )
        })
    }

    pub fn readmit_outstanding_dispatches(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &RuntimeWorldObservationPort,
        inspection: &RuntimeWorldInspectionPort,
        admit: impl Fn(&WorthQueryCommittedDispatchOutboxObservation) -> Option<bool>,
    ) -> Result<Vec<WorthQueryCommittedDispatchOutboxObservation>, Denial> {
        let mut after = None;
        let mut outstanding = Vec::new();
        loop {
            execution.consult().map_err(|_| Denial::NotAuthoritative)?;
            let next = self
                .completed_commit_evidence
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .next_recovered_dispatch(after.as_ref());
            let Some((correlation, source)) = next else {
                return Ok(outstanding);
            };
            after = Some(correlation);
            if self
                .lookup_completed_inbound(&correlation)
                .map_err(|_| Denial::CommittedIndexUnavailable)?
                .is_some()
            {
                continue;
            }
            let (owner, world) =
                self.read_recovered_dispatch_source(execution, &source, observation, inspection)?;
            let Some(contact_started) = admit(&owner) else {
                continue;
            };
            if owner.record().inbound().is_some() {
                self.outstanding_dispatch.readmit_original(
                    &owner,
                    OutstandingDispatchOriginal::Readmitted(world),
                    contact_started,
                    || Ok(()),
                )?;
                outstanding.push(owner);
            } else if contact_started {
                self.readmit_scoped_transport_dispatch(&owner)
                    .map_err(|_| Denial::RecordMismatch)?;
            }
        }
    }
}

fn require_same_original(
    requested: &WorthQueryCommittedDispatchOutboxObservation,
    authoritative: &WorthQueryCommittedDispatchOutboxObservation,
) -> Result<(), Denial> {
    if requested.commit_reference() != authoritative.commit_reference()
        || requested.committed_product_publication()
            != authoritative.committed_product_publication()
        || requested.record_ref() != authoritative.record_ref()
        || requested.record() != authoritative.record()
    {
        return Err(Denial::CommitMismatch);
    }
    Ok(())
}
