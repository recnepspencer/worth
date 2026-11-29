//! Recorded physical coordinates read from the selected native root.
use super::*;
use worth_foundational::facade::{AspectFieldLocator, AspectKey};
use worth_relational::facade::{
    identity::{RelationId, VersionId},
    runtime::{
        AdjacencyStructuralRevisionDenial, RelationalAdjacencyDirection, RelationalFieldRevision,
    },
};

pub(super) fn source_entity_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    entity_id: EntityId,
) -> Result<bool, Failure> {
    let view = image.view().ok_or(Failure::Unavailable)?;
    Ok(view
        .entity_record_with_projection_scope(
            execution,
            entity_id,
            worth_relational::facade::runtime::ProjectionAspectScope::empty(),
            |record| {
                Some(
                    record.lifecycle()
                        == worth_relational::facade::storage::RecordLifecycleState::Live,
                )
            },
        )
        .map_err(Failure::Execution)?
        == Some(true))
}
pub(super) fn aspect_revision_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    entity_id: EntityId,
    aspect: &AspectKey,
    native_revision: Option<u64>,
    source_currentness: bool,
) -> Result<bool, Failure> {
    // The native symbol lookup hashes initialized aspect text.
    // Admit it before borrowing the exact selected root.
    let Some(current) = image
        .aspect_revision(execution, entity_id, aspect)
        .map_err(attempt_failure)?
    else {
        return if !source_currentness {
            Ok(false)
        } else {
            unanswered_probe(image, execution, entity_id)
        };
    };
    Ok(current == native_revision)
}
pub(super) fn field_revision_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    entity_id: EntityId,
    locator: &AspectFieldLocator,
    native_revision: Option<RelationalFieldRevision>,
    source_currentness: bool,
) -> Result<bool, Failure> {
    let Some(expected) = native_revision else {
        return if !source_currentness {
            Ok(false)
        } else {
            Err(Failure::Unavailable)
        };
    };
    let Some(current) = image
        .view()
        .map(|view| view.entity_field_revision(execution, entity_id, locator))
        .transpose()
        .map_err(Failure::Execution)?
        .flatten()
    else {
        return if !source_currentness {
            Ok(false)
        } else {
            unanswered_probe(image, execution, entity_id)
        };
    };
    Ok(current == expected)
}
pub(super) fn adjacency_revision_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    anchor: EntityId,
    relation_kind: KindId,
    direction: RelationalAdjacencyDirection,
    native_revision: Option<VersionId>,
) -> Result<bool, Failure> {
    let view = image.view().ok_or(Failure::Unavailable)?;
    // The owner-index lookup costs one unit whatever the fact's
    // recorded limit.
    match view.bounded_adjacency_structural_revision(execution, anchor, relation_kind, direction, 1)
    {
        Ok(comparison) => Ok(comparison.revision() == native_revision),
        Err(AdjacencyStructuralRevisionDenial::Execution(cause)) => Err(Failure::Execution(cause)),
        Err(AdjacencyStructuralRevisionDenial::AnchorUnavailable) => {
            unanswered_probe(image, execution, anchor)
        }
        Err(AdjacencyStructuralRevisionDenial::WorkBudgetExceeded) => {
            Err(Failure::WorkBudgetExceeded)
        }
        Err(AdjacencyStructuralRevisionDenial::BasisUnavailable) => Err(Failure::Unavailable),
    }
}
pub(super) fn relation_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    relation_kind: KindId,
    from: EntityId,
    to: EntityId,
    matching_relations: &[RelationId],
    source_currentness: bool,
) -> Result<bool, Failure> {
    if source_currentness && image.applied.is_none() {
        let view = image.view().ok_or(Failure::Unavailable)?;
        let current = view
            .bounded_outgoing_relations_of_kind(execution, from, relation_kind, None)
            .map_err(Failure::Execution)?
            .expect("no separate traversal quota");
        Ok(current
            .into_records()
            .iter()
            .filter(|relation| relation.target == to)
            .map(|relation| relation.relation_id)
            .eq(matching_relations.iter().copied()))
    } else {
        Ok(image
            .relations(execution, relation_kind, from, to)
            .map_err(attempt_failure)?
            == matching_relations)
    }
}
/// A native probe that found nothing still answers when its entity is no
/// longer live at this snapshot: the fact changed. So no fact's answer
/// depends on the entity fact beside it being read first. Any other silence
/// is a snapshot that could not be read.
// A selected fixed-key read still admits its region and preserves storage failure.
fn unanswered_probe(
    image: &FactReadImage<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    entity: worth_relational::facade::identity::EntityId,
) -> Result<bool, Failure> {
    match image
        .live_kind(execution, entity)
        .map_err(Failure::Execution)?
    {
        Some(None) => Ok(false),
        _ => Err(Failure::Unavailable),
    }
}
