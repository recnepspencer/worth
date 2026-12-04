use super::{admission, Context, ObservationResult, State};
use crate::authorization::{
    RelationalAuthorizationAdjacencyDependency, RelationalAuthorizationBudgetedObservationStop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection,
};
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::storage::data::read_records::RecordLifecycleState;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::adjacency_revision_read::RelationalAdjacencyDirection;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::borrowed_adjacency::RelationalAdjacencyVisit;

type OrderedRelation = ((u32, u64, u32, u64, u32, u64), RelationEdge);

/// One live relation in an adjacency list, with the endpoint opposite the
/// entity whose list was read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RelationEdge {
    pub(super) relation: RelationId,
    pub(super) other: EntityId,
}

/// Stops one adjacency read either for its owner or because the caller's
/// edge budget ran out before the list ended.
enum ListStop<S> {
    Observation(S),
    Budget,
}

pub(super) fn collect<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    entity: EntityId,
    traversal: &RelationalAuthorizationTraversal,
    state: &mut State<'_, A>,
) -> ObservationResult<Vec<RelationId>, A> {
    let mut unbounded = usize::MAX;
    let edges = collect_edges(execution, context, entity, traversal, &mut unbounded, state)?
        .expect(/* Proof: a list read stops for its budget only after usize::MAX edge visits, more than any adjacency list can hold. */ "an unbounded adjacency read completes");
    admission::array::<A, RelationId>(state.admission, edges.len())?;
    let mut ids = Vec::with_capacity(edges.len());
    ids.extend(edges.into_iter().map(|edge| edge.relation));
    Ok(ids)
}

/// Read `entity`'s adjacency list along `traversal`, keeping its live edges
/// in canonical (source, target, relation) order.
///
/// Each visited edge spends one unit of `budget`. When the list holds more
/// edges than `budget` allows, the read stops and returns `None`; the caller
/// decides whether to retry with a larger budget or read elsewhere.
pub(super) fn collect_edges<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    entity: EntityId,
    traversal: &RelationalAuthorizationTraversal,
    budget: &mut usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<Vec<RelationEdge>>, A> {
    state.adjacency(RelationalAuthorizationAdjacencyDependency::new(
        entity,
        traversal.relation_kind(),
        traversal.direction(),
    ))?;
    let mut ordered = Vec::<OrderedRelation>::new();
    let direction = match traversal.direction() {
        RelationalAuthorizationTraversalDirection::Forward => {
            RelationalAdjacencyDirection::Outgoing
        }
        RelationalAuthorizationTraversalDirection::Reverse => {
            RelationalAdjacencyDirection::Incoming
        }
    };
    let mut read = |visit: RelationalAdjacencyVisit| -> ObservationResult<(), A> {
        if matches!(visit, RelationalAdjacencyVisit::Acquired) {
            return Ok(());
        }
        if let RelationalAdjacencyVisit::Prepare { work, bytes } = visit {
            return admission::prepare(state.admission, work, bytes);
        }
        admission::prepare(state.admission, 1, 0)?;
        let id = match visit {
            RelationalAdjacencyVisit::Prepare { .. } | RelationalAdjacencyVisit::Acquired => {
                unreachable!(
                    /* Proof: Both Acquired and Prepare return in the immediately preceding branches, before this match over the same immutable visit. */
                    "preparation is handled above"
                )
            }
            RelationalAdjacencyVisit::List => {
                state.counters.adjacency_lists_read += 1;
                return Ok(());
            }
            RelationalAdjacencyVisit::Relation(id) => id,
        };
        state.counters.adjacency_edges_inspected += 1;
        // Exact metadata borrows the selected native slot; no read record is built.
        crate::contracts::execution::request_custody::check_request(execution)
            .map_err(RelationalAuthorizationBudgetedObservationStop::Execution)?;
        let read_work = context
            .view
            .exact_relation_metadata_read_work_bound()
            .ok_or(RelationalAuthorizationBudgetedObservationStop::ExactBasisRequired)?;
        admission::prepare(state.admission, read_work, 0)?;
        let record = context
            .view
            .read_exact_relation_metadata(execution, id)
            .map_err(admission::borrowed_denial)?;
        let descriptor = record.and_then(|record| {
            if record.lifecycle != RecordLifecycleState::Live
                || record.kind_id != traversal.relation_kind()
                || match direction {
                    RelationalAdjacencyDirection::Outgoing => record.source != entity,
                    RelationalAdjacencyDirection::Incoming => record.target != entity,
                }
            {
                return None;
            }
            Some((
                (
                    record.source.partition_value(),
                    record.source.local_slot_value(),
                    record.target.partition_value(),
                    record.target.local_slot_value(),
                    record.relation_id.partition_value(),
                    record.relation_id.local_slot_value(),
                ),
                RelationEdge {
                    relation: record.relation_id,
                    other: match direction {
                        RelationalAdjacencyDirection::Outgoing => record.target,
                        RelationalAdjacencyDirection::Incoming => record.source,
                    },
                },
            ))
        });
        if let Some(descriptor) = descriptor {
            if ordered.len() == ordered.capacity() {
                let capacity = ordered
                    .capacity()
                    .checked_mul(2)
                    .map(|capacity| capacity.max(4))
                    .ok_or(RelationalAuthorizationBudgetedObservationStop::AccountingOverflow)?;
                admission::array::<A, OrderedRelation>(state.admission, capacity)?;
                ordered.reserve_exact(capacity - ordered.len());
            }
            admission::prepare(state.admission, 1, 0)?;
            ordered.push(descriptor);
        }
        Ok(())
    };
    let visited = context
        .view
        .try_visit_adjacency_ids(
            execution,
            entity,
            traversal.relation_kind(),
            direction,
            |visit| {
                if matches!(visit, RelationalAdjacencyVisit::Relation(_)) {
                    if *budget == 0 {
                        return Err(ListStop::Budget);
                    }
                    *budget -= 1;
                }
                read(visit).map_err(ListStop::Observation)
            },
        )
        .map_err(RelationalAuthorizationBudgetedObservationStop::Execution)?;
    match visited {
        Ok(()) => {}
        Err(ListStop::Budget) => return Ok(None),
        Err(ListStop::Observation(stop)) => return Err(stop),
    }
    if !ordered.is_empty() {
        let comparisons = ordered
            .len()
            .checked_mul(ordered.len().ilog2() as usize + 1)
            .and_then(|work| work.checked_mul(64))
            .ok_or(RelationalAuthorizationBudgetedObservationStop::AccountingOverflow)?;
        admission::prepare(state.admission, comparisons as u64, 0)?;
        ordered.sort_unstable_by_key(|entry| entry.0);
    }
    admission::array::<A, RelationEdge>(state.admission, ordered.len())?;
    let mut edges = Vec::with_capacity(ordered.len());
    edges.extend(ordered.into_iter().map(|(_, edge)| edge));
    Ok(Some(edges))
}

/// The number of ids `entity`'s list along `traversal` holds, from the
/// adjacency table's maintained count, without visiting it. `None` on an
/// inexact basis. The length chooses which side reads; it decides nothing,
/// so it is not a dependency.
pub(super) fn exact_list_len<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    entity: EntityId,
    traversal: &RelationalAuthorizationTraversal,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<usize>, A> {
    let direction = match traversal.direction() {
        RelationalAuthorizationTraversalDirection::Forward => {
            RelationalAdjacencyDirection::Outgoing
        }
        RelationalAuthorizationTraversalDirection::Reverse => {
            RelationalAdjacencyDirection::Incoming
        }
    };
    let length = context
        .view
        .exact_adjacency_len(
            execution,
            entity,
            traversal.relation_kind(),
            direction,
            |work| admission::prepare(state.admission, work, 0),
        )
        .map_err(RelationalAuthorizationBudgetedObservationStop::Execution)??;
    if length.is_some() {
        state.counters.adjacency_lengths_read += 1;
    }
    Ok(length)
}

pub(super) fn traverse<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    id: RelationId,
    current: EntityId,
    traversal: &RelationalAuthorizationTraversal,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<(EntityId, KindId)>, A> {
    crate::contracts::execution::request_custody::check_request(execution)
        .map_err(RelationalAuthorizationBudgetedObservationStop::Execution)?;
    let read_work = context
        .view
        .exact_relation_metadata_read_work_bound()
        .ok_or(RelationalAuthorizationBudgetedObservationStop::ExactBasisRequired)?;
    admission::prepare(state.admission, read_work, 0)?;
    let record = context
        .view
        .read_exact_relation_metadata(execution, id)
        .map_err(admission::borrowed_denial)?;
    if let Some(record) = record {
        let candidate = if record.lifecycle != RecordLifecycleState::Live
            || record.kind_id != traversal.relation_kind()
        {
            None
        } else {
            match traversal.direction() {
                RelationalAuthorizationTraversalDirection::Forward if record.source == current => {
                    Some((record.target, traversal.to_kind()))
                }
                RelationalAuthorizationTraversalDirection::Reverse if record.target == current => {
                    Some((record.source, traversal.from_kind()))
                }
                _ => None,
            }
        };
        state.relation(record.relation_id)?;
        Ok(candidate)
    } else {
        Ok(None)
    }
}
