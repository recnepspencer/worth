//! Hand the output owner the exact evidence sealed for this performed writer.
use std::sync::Arc;

use super::WorthQueryPrimaryGraphCommittedApplication;
use crate::domain_computation::primary_graph::application_output_demand::PreparedPrerequisiteClaims;
use crate::domain_computation::primary_graph::output_lineage::{
    consumed_output::ConsumedOutputEvidence, invalidation::SourceInvalidationOwner,
    performed_commit::PerformedOutputCommit, PreparedOutputLineageSlot, ProductCoordinate,
    RecordedSettlementIdentity, SharedOutputLineage,
};
use worth_relational::facade::{runtime::RelationalRuntime, snapshots::SnapshotHandle};

impl WorthQueryPrimaryGraphCommittedApplication {
    pub fn settle_output(
        &mut self,
        slot: PreparedOutputLineageSlot,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &SourceInvalidationOwner,
        lineage: &SharedOutputLineage,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        consumed: Arc<[ConsumedOutputEvidence]>,
        prerequisites: Option<PreparedPrerequisiteClaims>,
    ) {
        let publication = self.committed_product_publication();
        let evidence = self.commit_evidence();
        let commit = PerformedOutputCommit {
            coordinate: ProductCoordinate {
                occurrence: publication.product_incarnation(),
                generation: publication.product_generation().get(),
            },
            correspondence: &evidence.output_correspondence,
            scope: evidence.operation_scope(),
            idempotency: evidence.idempotency(),
            rebased: &evidence.observed_source_facts,
        };
        let identity = slot.settle_published_output(
            execution,
            owner,
            lineage,
            runtime,
            snapshot,
            &commit,
            consumed,
            prerequisites,
        );
        self.retain_exact_output_settlement(identity);
    }

    pub fn coupled_output_settlements(&self) -> impl Iterator<Item = &RecordedSettlementIdentity> {
        self.publication_members()
            .filter(|member| member.is_coupled_member())
            .filter_map(|member| member.exact_output_settlement())
            .map(Arc::as_ref)
    }
}
