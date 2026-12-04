use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
pub mod principal_target_read_observation;
pub use principal_target_read_observation::principal_target_reads_on_this_thread_for_test;
use worth_foundational::facade::AspectValue;
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::runtime::{
    ProjectionAspectScope, RelationalRuntime, VisibilityProjectionView,
};
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::storage::RecordLifecycleState;

use super::schema_layout::WorthQueryPrimaryPrincipalBindingLayout;
use worth_query_execution_contracts::facade::{
    WorthQueryPrincipalResolutionDenial, WorthQueryPrincipalResolutionDenialKind,
};

#[derive(Clone, Debug, PartialEq)]
pub struct WorthQueryPrincipalMappingObservation {
    pub entity_id: EntityId,
    pub kind_id: KindId,
    pub identity: AspectValue,
    pub enabled: bool,
    pub identity_revision: worth_relational::facade::runtime::RelationalFieldRevision,
    pub status_revision: worth_relational::facade::runtime::RelationalFieldRevision,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorthQueryPrincipalTargetObservation {
    pub relation_id: RelationId,
    pub relation_kind: KindId,
    pub source: EntityId,
    pub target: EntityId,
    pub principal_kind: KindId,
    pub principal_identity: AspectValue,
    pub principal_identity_revision: worth_relational::facade::runtime::RelationalFieldRevision,
    pub adjacency_revision: Option<worth_relational::facade::identity::VersionId>,
}

pub mod principal_mapping;
pub use principal_mapping::observe_mapping;
use principal_mapping::observe_mapping_on_view;

pub(super) fn observe_principal_freshness(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    mapping: EntityId,
    relation: RelationId,
    principal: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    binding: &str,
) -> Result<
    (
        WorthQueryPrincipalMappingObservation,
        WorthQueryPrincipalTargetObservation,
    ),
    WorthQueryPrincipalResolutionDenial,
> {
    let view = principal_view(execution, runtime, snapshot, binding)?;
    let mapping = observe_mapping_on_view(execution, &view, mapping, layout, binding)?;
    let target =
        observe_exact_principal_target(execution, &view, relation, principal, layout, binding)?;
    Ok((mapping, target))
}

fn principal_view(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    binding: &str,
) -> Result<VisibilityProjectionView, WorthQueryPrincipalResolutionDenial> {
    execution.consult().map_err(|stop| {
        super::resolution_denial::query_read_resolution_denial(
            worth_relational::facade::runtime::QueryReadExecutionStop::Request(stop),
            binding,
        )
    })?;
    runtime
        .read_truth()
        .project_snapshot(snapshot)
        .ok_or_else(|| stale_proof_denial(binding))
}

fn observe_exact_principal_target(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    relation_id: RelationId,
    principal_id: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    binding: &str,
) -> Result<WorthQueryPrincipalTargetObservation, WorthQueryPrincipalResolutionDenial> {
    execution.consult().map_err(|stop| {
        super::resolution_denial::query_read_resolution_denial(
            worth_relational::facade::runtime::QueryReadExecutionStop::Request(stop),
            binding,
        )
    })?;
    let relation = view
        .relation_record_with_projection_scope(
            execution,
            relation_id,
            ProjectionAspectScope::empty(),
            |record| {
                Some((
                    record.kind_id(),
                    record.lifecycle(),
                    record.source(),
                    record.target(),
                ))
            },
        )
        .map_err(|cause| super::resolution_denial::relational_read_denial(cause, binding))?
        .ok_or_else(|| stale_proof_denial(binding))?;
    if relation.0 != layout.relation_kind
        || relation.1 != RecordLifecycleState::Live
        || relation.2 == relation.3
        || relation.3 != principal_id
    {
        return Err(stale_proof_denial(binding));
    }
    let (principal_identity, principal_identity_revision) =
        observe_principal_identity(execution, view, principal_id, layout, binding)?;
    let adjacency_revision =
        principal_adjacency_revision(execution, view, relation.2, layout, binding)?;
    Ok(WorthQueryPrincipalTargetObservation {
        relation_id,
        relation_kind: relation.0,
        source: relation.2,
        target: relation.3,
        principal_kind: layout.principal_kind,
        principal_identity,
        principal_identity_revision,
        adjacency_revision,
    })
}

fn observe_principal_identity(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    principal_id: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    binding: &str,
) -> Result<
    (
        AspectValue,
        worth_relational::facade::runtime::RelationalFieldRevision,
    ),
    WorthQueryPrincipalResolutionDenial,
> {
    execution.consult().map_err(|stop| {
        super::resolution_denial::query_read_resolution_denial(
            worth_relational::facade::runtime::QueryReadExecutionStop::Request(stop),
            binding,
        )
    })?;
    let revision = view
        .entity_field_revision(
            execution,
            principal_id,
            layout.reads().principal_identity_revision(),
        )
        .map_err(|cause| super::resolution_denial::relational_read_denial(cause, binding))?
        .ok_or_else(|| stale_proof_denial(binding))?;
    let scope = layout.reads().principal_identity_scope().clone();
    view.entity_record_with_projection_scope(execution, principal_id, scope, |record| {
        if record.kind_id() != layout.principal_kind
            || record.lifecycle() != RecordLifecycleState::Live
        {
            return None;
        }
        projected_field(record, layout.principal_identity_locator())
            .cloned()
            .map(|value| (value, revision))
    })
    .map_err(|cause| super::resolution_denial::relational_read_denial(cause, binding))?
    .ok_or_else(|| stale_proof_denial(binding))
}

pub use super::schema_layout::principal_binding::read_plan::authoritative;

fn principal_adjacency_revision(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    mapping: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    binding: &str,
) -> Result<
    Option<worth_relational::facade::identity::VersionId>,
    WorthQueryPrincipalResolutionDenial,
> {
    execution.consult().map_err(|stop| {
        super::resolution_denial::query_read_resolution_denial(
            worth_relational::facade::runtime::QueryReadExecutionStop::Request(stop),
            binding,
        )
    })?;
    view.bounded_adjacency_structural_revision(execution,
        mapping,
        layout.relation_kind,
        worth_relational::facade::runtime::RelationalAdjacencyDirection::Outgoing,
        1,
    )
    .map(|revision| revision.revision())
    .map_err(|unavailable| match unavailable {
        worth_relational::facade::runtime::AdjacencyStructuralRevisionDenial::Execution(cause) => super::resolution_denial::relational_read_denial(cause, binding),
        worth_relational::facade::runtime::AdjacencyStructuralRevisionDenial::WorkBudgetExceeded => {
            WorthQueryPrincipalResolutionDenial::new(
                WorthQueryPrincipalResolutionDenialKind::Stopped(Ok(crate::domain_computation::WorthQueryProviderSessionDenialKind::ExecutionResource { denial: crate::domain_computation::primary_graph::application_contribution::WorthQueryManagedComputationResourceDenial::WorkExhausted, partition_identity: None, policy_ancestor: None })),
                binding,
            )
        }
        worth_relational::facade::runtime::AdjacencyStructuralRevisionDenial::AnchorUnavailable
        | worth_relational::facade::runtime::AdjacencyStructuralRevisionDenial::BasisUnavailable => {
            stale_proof_denial(binding)
        }
    })
}

fn projected_field<'a>(
    record: worth_relational::facade::runtime::EntityProjectionRecord<'a>,
    locator: &worth_foundational::facade::AspectFieldLocator,
) -> Option<&'a AspectValue> {
    let field = locator.field_path().fields().first()?;
    record.aspect_field_value(locator.aspect().aspect_key(), field)
}

fn stale_proof_denial(binding: &str) -> WorthQueryPrincipalResolutionDenial {
    WorthQueryPrincipalResolutionDenial::new(
        WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StalePrincipalProof),
        binding,
    )
}
