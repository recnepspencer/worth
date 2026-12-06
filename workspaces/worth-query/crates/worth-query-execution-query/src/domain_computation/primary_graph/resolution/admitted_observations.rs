//! Fresh principal observations at one issued native root and one request meter.

use worth_foundational::facade::AspectFieldLocator;
use worth_foundational::facade::AspectValue;
use worth_foundational::facade::AuthoritativeRecordAspectState;
use worth_foundational::facade::ContractValidatedAspectValue;
use worth_foundational::facade::ContractValidatedAspectValueView;
use worth_foundational::facade::FieldKey;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::runtime::RelationalAdjacencyDirection;
use worth_relational::facade::runtime::RelationalAdjacencyVisit;
use worth_relational::facade::runtime::RelationalEntityMetadata;
use worth_relational::facade::runtime::RelationalFieldRevision;
use worth_relational::facade::runtime::RelationalRelationMetadata;
use worth_relational::facade::runtime::VisibilityProjectionView;
use worth_relational::facade::storage::RecordLifecycleState;

use super::super::observations::WorthQueryPrincipalMappingObservation;
use super::super::observations::WorthQueryPrincipalTargetObservation;

use super::super::schema_layout::WorthQueryPrimaryPrincipalBindingLayout;
use super::admitted_lookup::CheckedMappingCandidate;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind;

#[derive(Debug)]
pub enum AdmittedPrincipalObservationStop {
    Semantic(WorthQueryPrincipalResolutionDenialKind),
}

type ObservationResult<T> = Result<T, AdmittedPrincipalObservationStop>;

fn stale() -> AdmittedPrincipalObservationStop {
    AdmittedPrincipalObservationStop::Semantic(WorthQueryPrincipalResolutionDenialKind::Refused(
        PrincipalRefusal::StalePrincipalProof,
    ))
}

fn borrowed_denial(
    denial: worth_relational::facade::runtime::RelationalBorrowedRecordReadDenial,
) -> AdmittedPrincipalObservationStop {
    match denial {
        worth_relational::facade::runtime::RelationalBorrowedRecordReadDenial::ExactBasisRequired => stale(),
        worth_relational::facade::runtime::RelationalBorrowedRecordReadDenial::Execution(cause) => AdmittedPrincipalObservationStop::Semantic(
            super::super::resolution_denial::relational_read_denial(cause, "principal metadata").kind()),
    }
}
fn revision(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    entity: EntityId,
    authoritative: &AspectFieldLocator,
) -> ObservationResult<RelationalFieldRevision> {
    view.entity_field_revision(execution, entity, authoritative)
        .map_err(revision_denial)?
        .ok_or_else(stale)
}

fn revision_denial(
    cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
) -> AdmittedPrincipalObservationStop {
    AdmittedPrincipalObservationStop::Semantic(
        super::super::resolution_denial::relational_read_denial(cause, "principal revision").kind(),
    )
}

fn selected_value(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    entity: EntityId,
    expected_kind: KindId,
    locator: &AspectFieldLocator,
    wrong_kind: WorthQueryPrincipalResolutionDenialKind,
) -> ObservationResult<(RelationalEntityMetadata, AspectValue)> {
    execution.consult().map_err(|cause| {
        AdmittedPrincipalObservationStop::Semantic(
            super::super::resolution_denial::relational_read_denial(
                cause.into(),
                "principal selected value",
            )
            .kind(),
        )
    })?;
    let result = view
        .read_exact_entity_state(execution, entity, |metadata, authoritative| {
            if metadata.kind_id != expected_kind {
                return Err(AdmittedPrincipalObservationStop::Semantic(wrong_kind));
            }
            if metadata.lifecycle != RecordLifecycleState::Live {
                return Ok(None);
            }
            let Some(authoritative) = authoritative else {
                return Ok(None);
            };
            Ok(selected_field_value(authoritative, locator)?.map(|value| (metadata, value)))
        })
        .map_err(borrowed_denial)?;
    result.unwrap_or(Ok(None))?.ok_or_else(stale)
}

fn selected_field_value(
    authoritative: &AuthoritativeRecordAspectState,
    locator: &AspectFieldLocator,
) -> ObservationResult<Option<AspectValue>> {
    let field = locator.field_path().fields().first().ok_or_else(stale)?;
    let aspect = locator.aspect().aspect_key();
    let Some(value) = authoritative.get(aspect) else {
        return Ok(None);
    };
    selected_field_from_aspect(value, field)
}

fn selected_field_from_aspect(
    value: &ContractValidatedAspectValue,
    field: &FieldKey,
) -> ObservationResult<Option<AspectValue>> {
    let value = match value.view() {
        ContractValidatedAspectValueView::Scalar(_) => None,
        ContractValidatedAspectValueView::Struct(value) => value.get(field),
    };
    let Some(value) = value else {
        return Ok(None);
    };
    Ok(Some(value.clone()))
}

pub fn observe_mapping(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    candidate: &CheckedMappingCandidate<'_, '_, '_>,
) -> ObservationResult<WorthQueryPrincipalMappingObservation> {
    let view = candidate.view();
    let mapping = candidate.mapping();
    let layout = candidate.resolution().layout;
    let expected_identity = candidate.resolution().expected_identity;
    let [identity_revision, status_revision] = view
        .entity_field_revisions(
            execution,
            mapping,
            [
                layout.reads().identity_revision(),
                layout.reads().status_revision(),
            ],
        )
        .map_err(revision_denial)?
        .ok_or_else(stale)?;
    // The immediately preceding Native indexed lookup compared the actual
    // identity at this same issued view. Re-read live kind and status, while
    // carrying that checked value into freshness without a second identity get.
    let (metadata, status) = selected_value(
        execution,
        view,
        mapping,
        layout.mapping_kind,
        layout.status_locator(),
        WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StalePrincipalProof),
    )?;
    let AspectValue::Bool(enabled) = status else {
        return Err(stale());
    };

    Ok(WorthQueryPrincipalMappingObservation {
        entity_id: metadata.entity_id,
        kind_id: metadata.kind_id,
        identity: expected_identity.clone(),
        enabled,
        identity_revision,
        status_revision,
    })
}

pub fn observe_target(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    mapping: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
) -> ObservationResult<WorthQueryPrincipalTargetObservation> {
    // Keep the bounded exact-root reads on the original request's meter.
    let (target, _) = execution
        .run_single_stage(|meter| observe_target_in_stage(execution, view, mapping, layout, meter))
        .map_err(|cause| execution_stop(cause.into()))?;
    target
}

fn observe_target_in_stage(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    mapping: EntityId,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    meter: &mut worth_execution::MapKernelContext<'_, '_>,
) -> ObservationResult<WorthQueryPrincipalTargetObservation> {
    let relation = select_target(execution, view, mapping, layout.relation_kind, meter)?;
    let entity_work = view
        .exact_entity_state_read_work_bound()
        .ok_or_else(stale)?;
    admit(meter, entity_work).map_err(|cause| execution_stop(cause.into()))?;
    let (principal, principal_identity) = selected_value(
        execution,
        view,
        relation.target,
        layout.principal_kind,
        layout.principal_identity_locator(),
        WorthQueryPrincipalResolutionDenialKind::Refused(
            PrincipalRefusal::WrongPrincipalTargetKind,
        ),
    )?;
    if principal.entity_id != relation.target {
        return Err(stale());
    }
    let principal_identity_revision = revision(
        execution,
        view,
        relation.target,
        layout.reads().principal_identity_revision(),
    )?;
    let adjacency_revision = view
        .read_exact_adjacency_structural_revision_admitted(
            execution,
            mapping,
            layout.relation_kind,
            RelationalAdjacencyDirection::Outgoing,
            |work| admit(meter, work).map_err(|cause| execution_stop(cause.into())),
        )?
        .map_err(borrowed_denial)?;
    Ok(WorthQueryPrincipalTargetObservation {
        relation_id: relation.relation_id,
        relation_kind: relation.kind_id,
        source: relation.source,
        target: relation.target,
        principal_kind: principal.kind_id,
        principal_identity,
        principal_identity_revision,
        adjacency_revision,
    })
}

fn select_target(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    mapping: EntityId,
    kind: KindId,
    meter: &mut worth_execution::MapKernelContext<'_, '_>,
) -> ObservationResult<RelationalRelationMetadata> {
    let relation_work = view
        .exact_relation_metadata_read_work_bound()
        .ok_or_else(stale)?;
    let mut selected = None;
    view.try_visit_adjacency_ids(
        execution,
        mapping,
        kind,
        RelationalAdjacencyDirection::Outgoing,
        |visit| {
            match visit {
                RelationalAdjacencyVisit::Prepare { work, .. } => {
                    admit(meter, work).map_err(|cause| execution_stop(cause.into()))?;
                }
                RelationalAdjacencyVisit::Relation(id) => {
                    admit(meter, relation_work).map_err(|cause| execution_stop(cause.into()))?;
                    if let Some(relation) = view
                        .read_exact_relation_metadata(execution, id)
                        .map_err(borrowed_denial)?
                        && relation.kind_id == kind
                        && relation.source == mapping
                        && relation.lifecycle == RecordLifecycleState::Live
                        && selected.replace(relation).is_some()
                    {
                        return Err(AdmittedPrincipalObservationStop::Semantic(
                            WorthQueryPrincipalResolutionDenialKind::Refused(
                                PrincipalRefusal::AmbiguousPrincipalTarget,
                            ),
                        ));
                    }
                }
                RelationalAdjacencyVisit::List | RelationalAdjacencyVisit::Acquired => {}
            }
            Ok(())
        },
    )
    .map_err(execution_stop)??;
    selected.ok_or(AdmittedPrincipalObservationStop::Semantic(
        WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::MissingPrincipalTarget),
    ))
}

pub(super) fn observe_single_target(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    source: EntityId,
    kind: KindId,
) -> ObservationResult<EntityId> {
    let (relation, _) = execution
        .run_single_stage(|meter| select_target(execution, view, source, kind, meter))
        .map_err(|cause| execution_stop(cause.into()))?;
    Ok(relation?.target)
}

fn execution_stop(
    cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
) -> AdmittedPrincipalObservationStop {
    AdmittedPrincipalObservationStop::Semantic(
        super::super::resolution_denial::relational_read_denial(cause, "principal target").kind(),
    )
}

/// An accounted request funds each bounded read; an unaccounted one has no
/// work counter to charge, so the read still observes its controls.
fn admit(
    meter: &mut worth_execution::MapKernelContext<'_, '_>,
    work: u64,
) -> Result<(), worth_execution::MapKernelStop> {
    if meter.has_accounting() {
        meter.checkpoint(work)
    } else {
        meter.poll()
    }
}
