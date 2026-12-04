//! Native non-driving assessment of one actual selected publication.
use crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence;
use crate::domain_computation::primary_graph::output_lineage::WorthQueryCurrentOutputCandidate;
use crate::domain_computation::primary_graph::SourceInvalidationOwner;
use std::sync::Arc;
use worth_query_execution_contracts::facade::ConsumedOutputVerification as ResultMeaning;
use worth_query_execution_contracts::facade::ConsumedOutputVerificationStop as Stop;
mod dependencies;
use worth_relational::facade::runtime::PositionedRelationalSnapshot;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

pub struct ObservedOutputCandidate {
    candidate: CandidateEvidence,
    expected: ObservedOutputPosture,
    dependencies: dependencies::PostingDependencies,
}
struct CandidateEvidence {
    observed_source_facts:
        crate::domain_computation::primary_graph::output_lineage::RetainedSourceFacts,
    settlement_identity:
        Arc<crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity>,
    consumed_outputs: Arc<[ConsumedOutputEvidence]>,
    verification_requirement:
        Option<worth_query_execution_contracts::facade::FullVerificationReason>,
    native_output_witness: Option<
        Arc<
            std::sync::OnceLock<
                crate::domain_computation::primary_graph::output_lineage::SealedNativeOutputWitness,
            >,
        >,
    >,
}
impl ObservedOutputCandidate {
    pub fn issue(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: WorthQueryCurrentOutputCandidate,
        owner: &SourceInvalidationOwner,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<Arc<Self>, Stop> {
        let candidate = CandidateEvidence {
            observed_source_facts: candidate.observed_source_facts,
            settlement_identity: candidate.settlement_identity,
            consumed_outputs: candidate.consumed_outputs,
            verification_requirement: candidate.verification_requirement,
            native_output_witness: candidate.native_output_witness,
        };
        let expected = Self::assess(execution, &candidate, owner, runtime, snapshot, selected)?;

        let dependencies = dependencies::PostingDependencies::capture(&candidate, owner, selected)?;

        Ok(Arc::new(Self {
            candidate,
            expected,
            dependencies,
        }))
    }
    pub(crate) fn posting_facts(
        &self,
    ) -> impl Iterator<Item = &crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact>
    {
        self.dependencies.facts()
    }

    pub fn expected(&self) -> ObservedOutputPosture {
        self.expected
    }
    pub(crate) fn remains_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &SourceInvalidationOwner,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<bool, Stop> {
        Ok(Self::assess(
            execution,
            &self.candidate,
            owner,
            runtime,
            snapshot,
            selected,
        )? == self.expected)
    }
    fn assess(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &CandidateEvidence,
        owner: &SourceInvalidationOwner,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<ObservedOutputPosture, Stop> {
        let witness = candidate
            .native_output_witness
            .as_ref()
            .filter(|w| w.get().is_some())
            .ok_or(Stop::Unavailable)?;
        // A required target must still exist with its native identity/kind.
        // Authored source and produced output may share an entity: source-first
        // comparison below can establish Pending after a lawful source edit.
        // Only Current requires the complete output content witness unchanged.
        if !witness
            .get()
            .expect("checked sealed witness")
            .roles_remain_present_in(runtime, snapshot, execution)
            .map_err(
                worth_query_execution_contracts::facade::ConsumedOutputVerificationStop::from,
            )?
        {
            return Err(Stop::Unavailable);
        }
        let facts = candidate
            .observed_source_facts
            .for_comparison()
            .ok_or(Stop::Unavailable)?;
        match ConsumedOutputEvidence::observe_at_observation(
            execution,
            &candidate.settlement_identity,
            &facts,
            &std::sync::Arc::clone(&candidate.consumed_outputs),
            candidate.verification_requirement,
            witness,
            owner,
            runtime,
            snapshot,
            selected,
        )? {
            ResultMeaning::Current => Ok(ObservedOutputPosture::Current),
            ResultMeaning::ChangedDirectFact(_)
            | ResultMeaning::ChangedUpstream
            | ResultMeaning::PendingUpstream => Ok(ObservedOutputPosture::Pending),
            ResultMeaning::ChangedOutput | ResultMeaning::Unaligned => Err(Stop::Unavailable),
        }
    }
}

use worth_query_execution_contracts::facade::ObservedOutputPosture;
