//! One selected candidate verified at the reader's own snapshot.

use std::sync::Arc;
use std::sync::OnceLock;
use worth_query_execution_contracts::facade::ConsumedOutputVerification;
use worth_query_execution_contracts::facade::ConsumedOutputVerificationStop;

use worth_relational::facade::runtime::PositionedRelationalSnapshot;

use super::*;
use crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence;
use crate::domain_computation::primary_graph::output_lineage::invalidation::{
    full_verification::{FullVerificationDecision, FullVerificationStop},
    output_availability::observation::publication_admission_stop,
    SourceInvalidationOwner,
};
use crate::domain_computation::primary_graph::output_lineage::SealedNativeOutputWitness;
use crate::domain_computation::primary_graph::output_lineage::WorthQueryCurrentOutputCandidate;
use worth_query_execution_contracts::facade::FullVerificationReason;

pub enum VerifiedCandidate {
    Current {
        facts: crate::domain_computation::primary_graph::output_lineage::ComparableSourceFacts,
        witness: Arc<OnceLock<SealedNativeOutputWitness>>,
    },
    Changed(ConsumedOutputVerification),
}

impl<'reader, 'runtime, Schema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        MUTABLE,
    >
where
    Schema: ApplicationSchema,
{
    /// The candidate's output witness and its verification at the selected
    /// snapshot. `None` when the candidate has no proof a reader can compare.
    ///
    /// A restored output no demand has verified carries no witness yet. Its
    /// reader compares the checkpoint facts and the output in full, and the
    /// lineage row keeps the witness that comparison built.
    pub(crate) fn verify_current_candidate(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &WorthQueryCurrentOutputCandidate,
        native: &worth_relational::facade::runtime::RelationalRuntime,
        selected: &PositionedRelationalSnapshot,
        subject: &str,
    ) -> Result<Option<VerifiedCandidate>, WorthQueryCurrentOutputDenial> {
        let Some(facts) = candidate.observed_source_facts.for_comparison() else {
            return Ok(Some(VerifiedCandidate::Changed(
                ConsumedOutputVerification::ChangedUpstream,
            )));
        };
        let sealed = candidate
            .native_output_witness
            .as_ref()
            .filter(|witness| witness.get().is_some());
        let restored = candidate.consumed_outputs.is_empty()
            && matches!(
                candidate.verification_requirement,
                Some(FullVerificationReason::CheckpointRestore)
            );
        if sealed.is_none() && !restored {
            return Ok(None);
        }

        let verification = match sealed {
            Some(witness) => ConsumedOutputEvidence::verify_at_observation(
                execution,
                &candidate.settlement_identity,
                &facts,
                &std::sync::Arc::clone(&candidate.consumed_outputs),
                candidate.verification_requirement,
                witness,
                &self.reader.invalidation_owner,
                native,
                self.reader.snapshot,
                selected,
            )
            .map(|verification| {
                Some(match verification {
                    ConsumedOutputVerification::Current => VerifiedCandidate::Current {
                        facts,
                        witness: Arc::clone(witness),
                    },
                    changed => VerifiedCandidate::Changed(changed),
                })
            }),
            None => ConsumedOutputEvidence::verify_restored_root_at(
                execution,
                &candidate.correspondence,
                &facts,
                self.reader.layout,
                native,
                self.reader.snapshot,
            )
            .map(|witness| {
                let witness = self
                    .reader
                    .output_lineage
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .retain_restored_witness(&candidate.settlement_identity, witness?);
                Some(VerifiedCandidate::Current { facts, witness })
            }),
        };
        verification.map_err(|stop| {
            if stop == ConsumedOutputVerificationStop::WorkExhausted {
                self.reader.work_budget.mark_exceeded();
            }
            self.reader.retention_exhausted |=
                matches!(stop, ConsumedOutputVerificationStop::CapacityExhausted(_));
            let pending = stop == ConsumedOutputVerificationStop::PendingUpstream;
            let mut denial = super::verification_denial::from_stop(stop, subject);
            if pending {
                match self.retain_requested_output(candidate, selected) {
                    Ok(read) => denial.requested_output = Some(read),
                    Err(stopped) => return stopped,
                }
            }
            denial
        })
    }
    pub(crate) fn retain_requested_output(
        &mut self,
        candidate: &WorthQueryCurrentOutputCandidate,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<
        crate::domain_computation::primary_graph::output_lineage::pending_output_read::RequestedOutputRead,
        WorthQueryCurrentOutputDenial,
    >{
        use crate::domain_computation::primary_graph::output_lineage::pending_output_read::RequestedOutputRead;
        Ok(RequestedOutputRead::new(
            Arc::clone(&candidate.settlement_identity),
            selected.clone(),
        ))
    }
}

impl WorthQueryCurrentOutputCandidate {
    /// Compare changed or previously excluded family candidates independently.
    /// This never clears marks or drives publication.
    pub(crate) fn compare_at(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        owner: &SourceInvalidationOwner,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<Option<FullVerificationDecision>, crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure>{
        use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Stop;
        let Some(facts) = self.observed_source_facts.for_comparison() else {
            return Ok(Some(FullVerificationDecision::Changed));
        };
        let Some(witness) = self
            .native_output_witness
            .as_ref()
            .filter(|witness| witness.get().is_some())
        else {
            // Restored support can become available without republishing the
            // slot. Its unsealed witness establishes neither verdict.
            return Ok(None);
        };
        let evidence =
            crate::domain_computation::primary_graph::output_lineage::consumed_output::EvidenceView {
                identity: &self.settlement_identity,
                source_facts: Some(&facts),
                upstream: &self.consumed_outputs,
                verification_requirement: self.verification_requirement,
                native_output_witness: Some(witness),
                selected_native_root: selected,
            };
        let comparison_stop = |stop| match stop {
            FullVerificationStop::Admission(stop) => publication_admission_stop(stop),
            FullVerificationStop::SourceRead(stop) => stop,
            _ => Stop::Unavailable,
        };
        let verifier = owner
            .capture_full_verification(runtime, snapshot, selected)
            .map_err(comparison_stop)?;
        verifier
            .verify_source_view(execution, evidence)
            .map(Some)
            .map_err(comparison_stop)
    }
}
