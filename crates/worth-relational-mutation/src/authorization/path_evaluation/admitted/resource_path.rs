//! Evaluate the complete resource-side segment of a rooted authorization path.
use std::collections::{BTreeMap, BTreeSet};

use super::{
    admission, constraints, field, transitive, Context, ObservationResult, State, Witness,
};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationPathPlan,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_execution::ExecutionRequest;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

type Predecessors = BTreeMap<EntityId, BTreeSet<EntityId>>;

/// Materialize target-to-predecessor edges from the exact resource, then apply
/// the original forward witness and constraint semantics on those edges.
pub(super) fn extend<A: RelationalAuthorizationObservationAdmission>(
    execution: &ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    path: &RelationalAuthorizationPathPlan,
    start: usize,
    resource: EntityId,
    mut frontier: BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let layers = predecessors(execution, context, path, start, resource, state)?;
    for (offset, layer) in layers.into_iter().rev().enumerate() {
        let index = start + offset;
        frontier = advance(path.traversals()[index].mode(), layer, &frontier, state)?;
        constraints::apply(execution, context, path, index + 1, &mut frontier, state)?;
        state.counters.maximum_frontier_width =
            state.counters.maximum_frontier_width.max(frontier.len());
        if frontier.is_empty() {
            break;
        }
    }
    Ok(frontier)
}

fn predecessors<A: RelationalAuthorizationObservationAdmission>(
    execution: &ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    path: &RelationalAuthorizationPathPlan,
    start: usize,
    resource: EntityId,
    state: &mut State<'_, A>,
) -> ObservationResult<Vec<Predecessors>, A> {
    admission::array::<A, Predecessors>(state.admission, path.traversals().len() - start)?;
    let mut layers = Vec::with_capacity(path.traversals().len() - start);
    admission::ordered_insert::<A, EntityId>(state.admission, 0, 1, 0)?;
    let mut targets = BTreeSet::from([resource]);
    for (index, traversal) in path.traversals().iter().enumerate().skip(start).rev() {
        let mut layer = BTreeMap::new();
        let mut previous = BTreeSet::new();
        let inverse = traversal.inverse();
        let target_kind = match traversal.direction() {
            Direction::Forward => traversal.to_kind(),
            Direction::Reverse => traversal.from_kind(),
        };
        let (include_self, depth) = match traversal.mode() {
            Mode::Transitive {
                include_self,
                max_depth,
            } => (include_self, max_depth),
            Mode::Single | Mode::All => (false, 1),
        };
        let anchor = super::super::unique_anchor_at(path, index + 1);
        let indexed = matches!(traversal.mode(), Mode::Transitive { .. })
            .then(|| super::indexed::IndexedStep::select(context, traversal))
            .flatten();
        let mut memo = transitive::ClosureMemo::default();
        for target in targets {
            admission::prepare(state.admission, 1, 0)?;
            if anchor.is_some_and(|anchor| anchor != target) {
                continue;
            }
            state.entity(target)?;
            if !field::live(execution, context, target, target_kind, state)? {
                continue;
            }
            let bounds = transitive::Bounds {
                include_self,
                max_depth: depth,
                require_complete: matches!(traversal.mode(), Mode::Transitive { .. })
                    && path.complete_transitive_required(),
            };
            let inputs = match indexed {
                Some(step) => step
                    .range(execution, target, step.backward(), bounds, &mut { usize::MAX }, state)?
                    .expect(/* Proof: no range holds usize::MAX entries. */ "an unbounded range read completes"),
                None => memo.reach(execution, context, &inverse, target, bounds, state)?,
            };
            if index != start {
                for &entity in &inputs {
                    admission::ordered_insert::<A, EntityId>(
                        state.admission,
                        previous.len(),
                        1,
                        0,
                    )?;
                    previous.insert(entity);
                }
            }
            admission::ordered_insert::<A, (EntityId, BTreeSet<EntityId>)>(
                state.admission,
                layer.len(),
                1,
                0,
            )?;
            layer.insert(target, inputs);
        }
        layers.push(layer);
        targets = previous;
    }
    Ok(layers)
}

fn advance<A: RelationalAuthorizationObservationAdmission>(
    mode: Mode,
    layer: Predecessors,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut next = BTreeSet::new();
    if mode == Mode::All && !layer.is_empty() {
        let mut available = BTreeMap::new();
        for witness in frontier {
            let entity = witness.current();
            admission::ordered_insert::<A, (EntityId, &Witness)>(
                state.admission,
                available.len(),
                1,
                0,
            )?;
            available.entry(entity).or_insert(witness);
        }
        for (target, inputs) in layer {
            admission::prepare(state.admission, inputs.len() as u64, 0)?;
            if let Some(first) = inputs.first()
                && inputs.iter().all(|entity| available.contains_key(entity))
            {
                available[first].extend_into(target, &mut next, state)?;
            }
        }
    } else {
        for (target, inputs) in layer {
            for witness in frontier {
                admission::prepare(state.admission, 1, 0)?;
                if inputs.contains(&witness.current()) {
                    witness.extend_into(target, &mut next, state)?;
                }
            }
        }
    }
    Ok(next)
}
