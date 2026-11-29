use crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
pub mod principal_target_read_observation;
pub use principal_target_read_observation::principal_target_reads_on_this_thread_for_test;
use std::sync::Arc;

use worth_foundational::facade::AspectValue;
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::query::{
    DeterministicQueryPlanKey, PlannedQueryPacket, QueryAccessContract, QueryExecutionShape,
    QueryLocalityClass, QueryOrderingContract, QueryScope, ReductionDiscipline,
};
use worth_relational::facade::runtime::{
    ProjectionAspectRequirement, ProjectionAspectScope, RelationalRuntime, VisibilityProjectionView,
};
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::storage::RecordLifecycleState;

use super::schema_layout::WorthQueryPrimaryPrincipalBindingLayout;
use super::{WorthQueryPrincipalResolutionDenial, WorthQueryPrincipalResolutionDenialKind};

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

pub fn resolve_principal_target(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    mapping_id: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    binding: &str,
) -> Result<WorthQueryPrincipalTargetObservation, WorthQueryPrincipalResolutionDenial> {
    let context = runtime
        .read_truth()
        .query_plan_context(snapshot)
        .ok_or_else(|| stale_proof_denial(binding))?;
    let packet = PlannedQueryPacket {
        label: "application-principal-target".to_string(),
        context_id: context,
        scope: QueryScope::OutgoingNeighborhood {
            seeds: Arc::from([mapping_id]),
            relation_kind_scope: Some(Arc::from([layout.relation_kind])),
        },
        locality: QueryLocalityClass::CrossPartitionTraversal,
        ordering: QueryOrderingContract::CanonicalTraversalOrder,
        access_contract: QueryAccessContract::AuthoritativeStorageOnly,
        execution_shape: QueryExecutionShape::BulkPacketized,
        reduction: ReductionDiscipline::DeterministicMerge,
        plan_key: target_plan_key(mapping_id, layout.relation_kind),
        target_count_hint: 1,
    };
    let plan = runtime
        .read_truth()
        .plan_query_packet(snapshot, packet)
        .ok_or_else(|| stale_proof_denial(binding))?;
    principal_target_read_observation::record();
    let outcome = runtime
        .read_truth()
        .execute_query_plan(plan, execution)
        .map_err(|stop| super::resolution_denial::query_read_resolution_denial(stop, binding))?
        .ok_or_else(|| stale_proof_denial(binding))?
        .outcome;
    let mut relations = outcome.result.relations.iter().filter(|relation| {
        relation.kind.kind_id == layout.relation_kind
            && relation.source == mapping_id
            && relation.lifecycle == RecordLifecycleState::Live
    });
    let relation = relations.next().ok_or_else(|| {
        WorthQueryPrincipalResolutionDenial::new(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::MissingPrincipalTarget,
            ),
            binding,
        )
    })?;
    if relations.next().is_some() {
        return Err(WorthQueryPrincipalResolutionDenial::new(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::AmbiguousPrincipalTarget,
            ),
            binding,
        ));
    }
    let principal = outcome
        .result
        .entities
        .iter()
        .find(|entity| entity.entity_id == relation.target)
        .filter(|entity| entity.lifecycle == RecordLifecycleState::Live)
        .ok_or_else(|| stale_proof_denial(binding))?;
    if principal.kind.kind_id != layout.principal_kind {
        return Err(WorthQueryPrincipalResolutionDenial::new(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::WrongPrincipalTargetKind,
            ),
            binding,
        ));
    }
    let view = principal_view(execution, runtime, snapshot, binding)?;
    let (principal_identity, principal_identity_revision) = observe_principal_identity(
        execution,
        &view,
        principal.entity_id,
        layout,
        binding,
    )?;
    let adjacency_revision =
        principal_adjacency_revision(execution, &view, mapping_id, layout, binding)?;
    Ok(WorthQueryPrincipalTargetObservation {
        relation_id: relation.relation_id,
        relation_kind: relation.kind.kind_id,
        source: relation.source,
        target: relation.target,
        principal_kind: principal.kind.kind_id,
        principal_identity,
        principal_identity_revision,
        adjacency_revision,
    })
}

pub(super) fn observe_principal_freshness(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    mapping: EntityId,
    relation: RelationId,
    principal: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    binding: &str,
) -> Result<(WorthQueryPrincipalMappingObservation, WorthQueryPrincipalTargetObservation), WorthQueryPrincipalResolutionDenial> {
    let view = principal_view(execution, runtime, snapshot, binding)?;
    let mapping = observe_mapping_on_view(execution, &view, mapping, layout, binding)?;
    let target = observe_exact_principal_target(execution, &view, relation, principal, layout, binding)?;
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
    runtime.read_truth().project_snapshot(snapshot).ok_or_else(|| stale_proof_denial(binding))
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
    let scope = ProjectionAspectScope::from_requirements([projection_requirement(
        &layout.principal_identity_locator,
    )]);
    let revision = view
        .entity_field_revision(
            execution,
            principal_id,
            &authoritative(&layout.principal_identity_locator),
        )
        .map_err(|cause| super::resolution_denial::relational_read_denial(cause, binding))?
        .ok_or_else(|| stale_proof_denial(binding))?;
    view.entity_record_with_projection_scope(execution, principal_id, scope, |record| {
        if record.kind_id() != layout.principal_kind
            || record.lifecycle() != RecordLifecycleState::Live
        {
            return None;
        }
        projected_field(record, &layout.principal_identity_locator)
            .cloned()
            .map(|value| (value, revision))
    })
    .map_err(|cause| super::resolution_denial::relational_read_denial(cause, binding))?
    .ok_or_else(|| stale_proof_denial(binding))
}

fn mapping_projection_scope(
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
) -> ProjectionAspectScope {
    ProjectionAspectScope::from_requirements([
        projection_requirement(&layout.identity_locator),
        projection_requirement(&layout.status_locator),
    ])
}

pub fn authoritative(
    locator: &worth_foundational::facade::AspectFieldLocator,
) -> worth_foundational::facade::AspectFieldLocator {
    worth_foundational::facade::AspectFieldLocator::new(
        worth_foundational::facade::LocatorAuthority::Authoritative,
        locator.aspect().aspect_key().clone(),
        locator.field_path().clone(),
    )
}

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

fn projection_requirement(
    locator: &worth_foundational::facade::AspectFieldLocator,
) -> ProjectionAspectRequirement {
    ProjectionAspectRequirement::fields(
        locator.aspect().aspect_key().clone(),
        locator.field_path().fields().iter().cloned(),
    )
}

fn projected_field<'a>(
    record: worth_relational::facade::runtime::EntityProjectionRecord<'a>,
    locator: &worth_foundational::facade::AspectFieldLocator,
) -> Option<&'a AspectValue> {
    let field = locator.field_path().fields().first()?;
    record.aspect_field_value(locator.aspect().aspect_key(), field)
}

fn target_plan_key(mapping_id: EntityId, relation_kind: KindId) -> DeterministicQueryPlanKey {
    let partition = mapping_id.partition_value() as u128;
    let slot = mapping_id.local_slot_value() as u128;
    let generation = mapping_id.generation_value() as u128;
    let relation = relation_kind.as_u32() as u128;
    DeterministicQueryPlanKey((partition << 96) | (generation << 64) | (relation << 32) | slot)
}

fn stale_proof_denial(binding: &str) -> WorthQueryPrincipalResolutionDenial {
    WorthQueryPrincipalResolutionDenial::new(
        WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StalePrincipalProof),
        binding,
    )
}
