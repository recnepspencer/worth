//! Query, authorization, and graph-integration boundary ports.
use crate::domain_computation::primary_graph::WorthQueryCurrentOutputDenial;

use crate::domain_computation::primary_graph::application_contribution::producer::observation_reads::ObservationComponents;
use std::any::Any;
use worth_relational::facade::{
    authorization::RelationalAuthorizationTraversalDirection,
    identity::{EntityId, KindId, RelationId},
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};

/// Live members of an exact, proved prerequisite publication.
pub struct SettledUpstreamRoster {
    pub root: EntityId,
    pub members: Vec<EntityId>,
    pub reservation: Option<worth_execution::ExecutionMemoryReservation>,
}
#[path = "settled_upstream_roster.rs"]
mod settled_upstream_roster;

/// Lower lineage-side port for owned managed-index denial causes.
pub trait ManagedIndexCausePort: Send + Sync {
    fn cause(
        &self,
    ) -> crate::domain_computation::primary_graph::application_query::managed_index::WorthQueryManagedIndexDenialCause<'_>;
}

/// Lower lineage-side port for diagnostic projection comparison admission.
pub trait DiagnosticComparisonAdmissionPort {
    fn graph(&self) -> &worth_query_installation::facade::WorthQueryInstalledGraphReadContract;
}

/// Conventional authorization locus observed during source read support validation.
pub enum SourceAuthorizationLocus<'a> {
    Entity(EntityId),
    Relation(RelationId),
    Field(EntityId, &'a worth_foundational::facade::AspectFieldLocator),
    Adjacency(EntityId, KindId, RelationalAuthorizationTraversalDirection),
}

/// Lower lineage-side port for retained source read authorization support.
pub trait SourceReadSupportPort: Any + Send + Sync {
    fn belongs_to_session(
        &self,
        session: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    ) -> bool;

    fn validate_current(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
    ) -> Result<(), worth_query_execution_contracts::facade::ConsumedOutputVerificationStop>;

    fn same_conventional_support_dyn(
        &self,
        other: &dyn SourceReadSupportPort,
        admit: &mut dyn FnMut(u64) -> Result<(), ()>,
    ) -> Result<bool, ()>;

    fn visit_loci_dyn(
        &self,
        visit: &mut dyn FnMut(SourceAuthorizationLocus<'_>) -> Result<(), ()>,
    ) -> Result<bool, ()>;

    fn principal_facts(
        &self,
    ) -> &[crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact];

    fn as_any(&self) -> &(dyn Any + Send + Sync);
}

/// Lower lineage-side port for primary-graph integration handle operations.
pub trait GraphIntegrationPort: Any + Send + Sync {
    fn relational_runtime_instance_id(&self) -> u64;

    fn with_runtime_dyn(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        visit: &mut dyn FnMut(&RelationalRuntime),
    );

    fn release_query_snapshot(&self, snapshot: &SnapshotHandle);

    fn as_any(&self) -> &(dyn Any + Send + Sync);
}

/// Applied output selection returned across the source-query reader port.
pub struct AppliedOutputsSelection {
    pub replaced: Vec<(Option<crate::equality_type_id::EqualityTypeId>, [u8; 32])>,
    pub upstream: Option<SettledUpstreamRoster>,
    pub outputs:
        Vec<crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence>,
}

/// Lower lineage-side port for source-query reader access inside operation projection.
pub trait SourceQueryReaderPort<Schema> {
    /// Refuse a handler's value read of derived output during fresh settlement.
    /// Write preimages are recorded separately and never exposed to the handler.
    fn refuses_output_search(&self, kind: &str) -> bool;
    fn refuses_output_entity_read(&self, kind: &str, entity: EntityId) -> bool;
    fn refuses_output_adjacency(
        &self,
        anchor_kind: &str,
        anchor: EntityId,
        related_kind: &str,
    ) -> bool;

    fn requires_settled_upstream(&self) -> bool;
    fn check_settled_upstream_route(&self, family: &str, scope: EntityId) -> bool;
    fn admit_settled_upstream_roster(
        &self,
        family: &str,
        scope: EntityId,
        roster: SettledUpstreamRoster,
    );

    fn clean_upstream_roster(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        family: &str,
        scope: EntityId,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<Option<SettledUpstreamRoster>, WorthQueryCurrentOutputDenial>;

    fn applied_outputs(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding_identity: &worth_query_installation::facade::ApplicationSchemaBindingIdentity,
        family: &'static str,
        producer: EntityId,
        settled_only: bool,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<AppliedOutputsSelection, WorthQueryCurrentOutputDenial>;

    fn with_committed_runtime_dyn(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        visit: &mut dyn FnMut(&RelationalRuntime),
    );

    fn applied_source_publication(
        &self,
    ) -> Option<(
        &crate::domain_computation::primary_graph::application_contribution::QualifiedOutputSource,
        &worth_relational::facade::runtime::PositionedRelationalSnapshot,
    )>;

    fn observation_control(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<
        (),
        crate::domain_computation::primary_graph::application_contribution::producer::observation_reads::WorthQueryProducerObservationReadDenial,
    >;

    fn record_observation_failure(
        &self,
        cause: &crate::domain_computation::primary_graph::application_contribution::producer::observation_reads::WorthQueryProducerObservationReadDenial,
    );

    fn authorize_observation_view(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
        installed_view: worth_query_installation::facade::InstalledOperationView<'_>,
    ) -> Result<
        std::sync::Arc<
            crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization,
        >,
        crate::domain_computation::primary_graph::application_contribution::producer::observation_reads::WorthQueryProducerObservationReadDenial,
    >;

    fn select_predecessor_input(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
        scope: EntityId,
        partition: [u8; 32],
    ) -> Result<
        (
            worth_relational::facade::mvcc::RelationalRequiredOutputPublication,
            worth_relational::facade::mvcc::RelationalPredecessorInput,
        ),
        crate::domain_computation::primary_graph::application_contribution::producer::observation_reads::WorthQueryProducerObservationReadDenial,
    >;

    /// On a coupled candidate: whether the unpublished envelope already
    /// claims group scheme `scheme`. When it does not, the decision's group
    /// read is retained with the envelope's owner, so any member appended
    /// after it that claims `scheme` refuses the envelope (#361). `None`
    /// when no coupled candidate is lent to this reader.
    fn retain_applied_group_read(&self, scheme: &str) -> Option<bool>;

    /// On a coupled candidate: runs `read` over the names the unpublished
    /// envelope gives its records so far (#426), previewed by the envelope's
    /// own naming authority, when the lent assembly's current pin is exactly
    /// `candidate`. Refuses `Unavailable` when no aligned assembly is lent.
    fn with_applied_candidate_names(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &RelationalAppliedCandidateReadIdentity,
        read: &mut dyn FnMut(&dyn worth_relational::facade::runtime::CustomInvariantNameSource),
    ) -> Result<(), worth_relational::facade::runtime::CustomInvariantNameReadDenial>;

    /// On a coupled candidate: retains a pending name or birth a decision
    /// read (#426) with the envelope's owner, which re-verifies it at every
    /// later append and refuses the envelope once one falsifies it. `false`
    /// when no coupled candidate is lent to this reader.
    fn retain_applied_pending_read(
        &self,
        read: worth_query_execution_contracts::facade::PendingNameRead,
    ) -> bool;

    fn observation_components(&self) -> ObservationComponents<'_, Schema>
    where
        Schema: 'static;
}

/// Lower lineage-side port for workflow compilation reuse and instance progress retention.
pub trait WorkflowRetentionPort: Any + Send + Sync {
    fn compilation_reuse_counters(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryWorkflowCompilationReuseCounters;

    fn instance_progress_counters(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryWorkflowInstanceProgressCounters;

    fn release_instance_progress(&self);

    fn release_instance_progress_for_branch(&self, branch_occurrence: u64);

    fn as_any(&self) -> &(dyn Any + Send + Sync);
}

/// Default empty workflow retention port.
pub struct EmptyWorkflowRetentionPort;

impl WorkflowRetentionPort for EmptyWorkflowRetentionPort {
    fn compilation_reuse_counters(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryWorkflowCompilationReuseCounters {
        Default::default()
    }

    fn instance_progress_counters(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryWorkflowInstanceProgressCounters {
        Default::default()
    }

    fn release_instance_progress(&self) {}

    fn release_instance_progress_for_branch(&self, _branch_occurrence: u64) {}

    fn as_any(&self) -> &(dyn Any + Send + Sync) {
        self
    }
}
