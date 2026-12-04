use crate::authorization::admission::{self, ObservationResult};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationPathPlan,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalMode,
};
use std::collections::BTreeSet;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

mod anchored;
pub mod constraints;
mod indexed;
pub(in crate::internal_port::authorization) mod materialized;
pub mod field;
pub mod relations;
mod resource_path;
pub mod state;
mod transitive;
mod universal;
use state::{Context, State, Witness};

pub(in crate::internal_port::authorization) use anchored::evaluate_path;

/// Every witness `path` reaches from `principal`, with each step's
/// constraints applied. Subject reach enumerates with this walk; point
/// checks anchor on their scope instead (`anchored`).
pub(in crate::internal_port::authorization) fn reach<
    A: RelationalAuthorizationObservationAdmission,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    principal: EntityId,
    path: &RelationalAuthorizationPathPlan,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    admission::ordered_insert::<A, Witness>(
        state.admission,
        0,
        1,
        std::mem::size_of::<EntityId>(),
    )?;
    let mut frontier = BTreeSet::from([Witness {
        entities: vec![principal],
    }]);
    state.counters.paths_evaluated += 1;
    state.counters.maximum_frontier_width =
        state.counters.maximum_frontier_width.max(frontier.len());
    constraints::apply(execution, context, path, 0, &mut frontier, state)?;
    let stop = path
        .resource_path()
        .map_or(path.traversals().len(), |(start, _)| start);
    for (index, traversal) in path.traversals().iter().take(stop).enumerate() {
        admission::prepare(state.admission, 1 + path.entity_anchors().len() as u64, 0)?;
        let anchor = super::unique_anchor_at(path, index + 1);
        frontier = traverse(
            execution,
            context,
            traversal,
            anchor,
            &frontier,
            state,
            path.complete_transitive_required(),
        )?;
        constraints::apply(execution, context, path, index + 1, &mut frontier, state)?;
        state.counters.maximum_frontier_width =
            state.counters.maximum_frontier_width.max(frontier.len());
        if frontier.is_empty() {
            break;
        }
    }
    if !frontier.is_empty()
        && let Some((start, resource)) = path.resource_path()
    {
        return resource_path::extend(execution, context, path, start, resource, frontier, state);
    }
    Ok(frontier)
}

fn traverse<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    anchor: Option<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
    complete_transitive_required: bool,
) -> ObservationResult<BTreeSet<Witness>, A> {
    match traversal.mode() {
        RelationalAuthorizationTraversalMode::Single => {
            traverse_single(execution, context, traversal, anchor, frontier, state)
        }
        RelationalAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth,
        } => transitive::traverse(
            execution,
            context,
            traversal,
            transitive::Bounds {
                include_self,
                max_depth,
                require_complete: complete_transitive_required,
            },
            anchor,
            frontier,
            state,
        ),
        RelationalAuthorizationTraversalMode::All => {
            universal::traverse_all(execution, context, traversal, anchor, frontier, state)
        }
    }
}

fn traverse_single<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    anchor: Option<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut next = BTreeSet::new();
    for witness in frontier {
        admission::prepare(state.admission, 1, 0)?;
        let current = witness.current();
        let ids = if let Some(anchor) = anchor {
            relations::collect(execution, context, anchor, &traversal.inverse(), state)?
        } else {
            relations::collect(execution, context, current, traversal, state)?
        };
        for id in ids {
            admission::prepare(state.admission, 1, 0)?;
            state.counters.relation_records_inspected += 1;
            let Some(candidate) =
                relations::traverse(execution, context, id, current, traversal, state)?
            else {
                continue;
            };
            if anchor.is_some_and(|anchor| candidate.0 != anchor) {
                continue;
            }
            state.entity(candidate.0)?;
            if field::live(execution, context, candidate.0, candidate.1, state)? {
                witness.extend_into(candidate.0, &mut next, state)?;
            }
        }
    }
    Ok(next)
}

fn try_retain<A: RelationalAuthorizationObservationAdmission>(
    frontier: &mut BTreeSet<Witness>,
    mut predicate: impl FnMut(&Witness) -> ObservationResult<bool, A>,
) -> ObservationResult<(), A> {
    let mut stop = None;
    frontier.retain(|witness| {
        if stop.is_some() {
            return false;
        }
        match predicate(witness) {
            Ok(keep) => keep,
            Err(reason) => {
                stop = Some(reason);
                false
            }
        }
    });
    match stop {
        Some(stop) => Err(stop),
        None => Ok(()),
    }
}
