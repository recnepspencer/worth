//! Correlation selects owner evidence; the exact Relational row and World publication decide authority.

use super::WorthQueryCommittedDispatchOutboxObservation;
use crate::domain_computation::primary_graph::provider::{
    outstanding_dispatch::OutstandingDispatchPosture, WorthQueryPrimaryGraphCommittedApplication,
    WorthQueryPrimaryGraphProvider,
};
use worth_query_execution_contracts::facade::ExternalEffectCorrelationIdentity;
use worth_query_execution_contracts::facade::WorthQueryCommittedDispatchOutboxReadDenial as Denial;

impl WorthQueryPrimaryGraphProvider {
    pub fn committed_dispatch_outbox_for_correlation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        correlation: &ExternalEffectCorrelationIdentity,
        observation: &worth_runtime_world::facade::RuntimeWorldObservationPort,
        inspection: &worth_runtime_world::facade::RuntimeWorldInspectionPort,
    ) -> Result<WorthQueryCommittedDispatchOutboxObservation, Denial> {
        let outstanding = self.outstanding_dispatch.posture(correlation);
        if matches!(
            outstanding,
            Some(OutstandingDispatchPosture::PendingPublication)
        ) {
            return Err(Denial::PendingPublication);
        }
        let committed = self
            .completed_commit_evidence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .observe_correlation(correlation)
            .map_err(|()| Denial::AmbiguousCorrelation)?;
        let Some(committed) = committed else {
            if let Some(recovered) = self.recovered_dispatch_for_correlation(
                execution,
                correlation,
                observation,
                inspection,
            )? {
                if let Some(OutstandingDispatchPosture::Committed(expected)) = outstanding
                    && recovered.commit_reference().commit_id != expected
                {
                    return Err(Denial::CommitMismatch);
                }
                return Ok(recovered);
            }
            return match outstanding {
                Some(OutstandingDispatchPosture::Committed(_)) => {
                    Err(Denial::CommittedIndexUnavailable)
                }
                Some(OutstandingDispatchPosture::PendingPublication) | None => Err(Denial::Missing),
            };
        };
        if let Some(OutstandingDispatchPosture::Committed(expected)) = outstanding
            && committed.commit_reference().commit_id != expected
        {
            return Err(Denial::CommitMismatch);
        }
        self.observe_live_dispatch_original(execution, correlation, &committed)
    }

    pub(in crate::domain_computation::primary_graph::provider) fn observe_live_dispatch_original(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        correlation: &ExternalEffectCorrelationIdentity,
        committed: &WorthQueryPrimaryGraphCommittedApplication,
    ) -> Result<WorthQueryCommittedDispatchOutboxObservation, Denial> {
        let binding = committed
            .commit_evidence()
            .committed_dispatch_outbox()
            .seal_for_receipt()
            .map_err(|_| Denial::NotAuthoritative)?
            .into_binding()
            .ok_or(Denial::Missing)?;
        if binding.record().correlation() != correlation {
            return Err(Denial::RecordMismatch);
        }
        let publication = committed.committed_product_publication().clone();
        let owner = self.observe_held_original(
            execution,
            &binding,
            committed.commit_reference(),
            committed.runtime_instance_id(),
            &publication,
        )?;
        if owner.commit_reference() != publication.relational_commit() {
            return Err(Denial::CommitMismatch);
        }
        Ok(WorthQueryCommittedDispatchOutboxObservation::seal(
            owner,
            publication,
        ))
    }
}
