//! Bounded transitive reach with shared live adjacency and exact witnesses.
use std::collections::{BTreeMap, BTreeSet};

use super::{admission, field, relations, Context, ObservationResult, State, Witness};
use crate::authorization::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationDenial,
    RelationalAuthorizationTraversal,
};
use worth_execution::ExecutionRequest;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) include_self: bool,
    pub(super) max_depth: u32,
    pub(super) require_complete: bool,
}

/// Distinct roots may share adjacency, but each must keep its own distances:
/// subsequent field constraints can distinguish the witnesses of two roots.
/// Identical roots share one expansion outright.
pub(super) fn traverse<A: RelationalAuthorizationObservationAdmission>(
    execution: &ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    bounds: Bounds,
    anchor: Option<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut roots = BTreeMap::<EntityId, Vec<&Witness>>::new();
    for witness in frontier {
        let root = witness.current();
        admission::ordered_lookup(state.admission, roots.len(), 1)?;
        if !roots.contains_key(&root) {
            admission::ordered_insert::<A, (EntityId, Vec<&Witness>)>(
                state.admission,
                roots.len(),
                1,
                0,
            )?;
        }
        let witnesses = roots.entry(root).or_default();
        if witnesses.len() == witnesses.capacity() {
            let capacity = next_capacity::<A>(witnesses.capacity())?;
            admission::array::<A, &Witness>(state.admission, capacity)?;
            witnesses.reserve_exact(capacity - witnesses.len());
        }
        witnesses.push(witness);
    }

    let closure_memo = match super::indexed::IndexedStep::select(context, traversal) {
        Some(step) => indexed_closures(execution, step, roots.keys().copied(), bounds, state)?,
        None => ClosureMemo::default().walk(
            execution,
            context,
            traversal,
            &mut roots.keys().copied(),
            bounds,
            state,
        )?,
    };
    let mut next = BTreeSet::new();
    for (root, witnesses) in roots {
        admission::ordered_lookup(state.admission, closure_memo.len(), 1)?;
        let reached = &closure_memo[&root];
        for witness in witnesses {
            if let Some(target) = anchor {
                admission::ordered_lookup(state.admission, reached.len(), 1)?;
                if reached.contains(&target) {
                    witness.extend_into(target, &mut next, state)?;
                }
            } else {
                for &entity in reached {
                    witness.extend_into(entity, &mut next, state)?;
                }
            }
        }
    }
    Ok(next)
}

/// Each root's set read from the step's maintained closure.
fn indexed_closures<A: RelationalAuthorizationObservationAdmission>(
    execution: &ExecutionRequest<'_, '_>,
    step: super::indexed::IndexedStep<'_>,
    roots: impl Iterator<Item = EntityId>,
    bounds: Bounds,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeMap<EntityId, BTreeSet<EntityId>>, A> {
    let mut closures = BTreeMap::new();
    for root in roots {
        let reached = step
            .range(execution, root, step.forward(), bounds, &mut { usize::MAX }, state)?
            .expect(/* Proof: no range holds usize::MAX entries. */ "an unbounded range read completes");
        admission::ordered_insert::<A, (EntityId, BTreeSet<EntityId>)>(
            state.admission,
            closures.len(),
            1,
            0,
        )?;
        closures.insert(root, reached);
    }
    Ok(closures)
}

/// Live adjacency per expanded vertex at one traversal step and exact basis.
/// Each live edge is inspected once across all root closures at this step.
#[derive(Default)]
pub(super) struct ClosureMemo {
    neighbors: BTreeMap<EntityId, Vec<EntityId>>,
}

impl ClosureMemo {
    pub(super) fn reach<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        root: EntityId,
        bounds: Bounds,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeSet<EntityId>, A> {
        let mut reached = self.walk(
            execution,
            context,
            traversal,
            &mut std::iter::once(root),
            bounds,
            state,
        )?;
        Ok(reached
            .remove(&root)
            .expect("the walk keeps a closure for every input root"))
    }

    /// Expand a layer once per vertex and propagate the roots that reached it.
    /// Each (root, vertex) pair is emitted at its shortest eligible distance.
    fn walk<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        roots: &mut dyn Iterator<Item = EntityId>,
        bounds: Bounds,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeMap<EntityId, BTreeSet<EntityId>>, A> {
        let mut reached = BTreeMap::new();
        let mut layer = BTreeMap::new();
        for root in roots {
            let mut closure = BTreeSet::new();
            if bounds.include_self {
                admission::ordered_insert::<A, EntityId>(state.admission, 0, 1, 0)?;
                closure.insert(root);
            }
            admission::ordered_insert::<A, (EntityId, BTreeSet<EntityId>)>(
                state.admission,
                reached.len(),
                1,
                0,
            )?;
            reached.insert(root, closure);
            schedule(&mut layer, root, root, state)?;
        }
        for depth in 0..=bounds.max_depth {
            let at_bound = depth == bounds.max_depth;
            if layer.is_empty() || (at_bound && !bounds.require_complete) {
                break;
            }

            let mut next = BTreeMap::new();
            for (current, roots) in layer {
                let neighbors = self.neighbors(execution, context, traversal, current, state)?;
                for &candidate in neighbors {
                    for &root in &roots {
                        admission::ordered_lookup(state.admission, reached.len(), 1)?;
                        let closure = reached.get_mut(&root).expect("layer roots are seeded");
                        if discover(closure, candidate, depth, bounds, state)?
                            && candidate != root
                            && (depth + 1 < bounds.max_depth || bounds.require_complete)
                        {
                            schedule(&mut next, candidate, root, state)?;
                        }
                    }
                }
            }
            layer = next;
        }
        Ok(reached)
    }

    fn neighbors<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        current: EntityId,
        state: &mut State<'_, A>,
    ) -> ObservationResult<&[EntityId], A> {
        admission::ordered_lookup(state.admission, self.neighbors.len(), 1)?;
        let entries = self.neighbors.len();
        match self.neighbors.entry(current) {
            std::collections::btree_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let ids = relations::collect(execution, context, current, traversal, state)?;
                admission::ordered_insert::<A, (EntityId, Vec<EntityId>)>(
                    state.admission,
                    entries,
                    1,
                    0,
                )?;
                admission::array::<A, EntityId>(state.admission, ids.len())?;
                let mut neighbors = Vec::with_capacity(ids.len());
                for id in ids {
                    admission::prepare(state.admission, 1, 0)?;
                    state.counters.relation_records_inspected += 1;
                    let Some((candidate, kind)) =
                        relations::traverse(execution, context, id, current, traversal, state)?
                    else {
                        continue;
                    };
                    state.entity(candidate)?;
                    if field::live(execution, context, candidate, kind, state)? {
                        neighbors.push(candidate);
                    }
                }
                Ok(entry.insert(neighbors))
            }
        }
    }
}

fn discover<A: RelationalAuthorizationObservationAdmission>(
    closure: &mut BTreeSet<EntityId>,
    candidate: EntityId,
    depth: u32,
    bounds: Bounds,
    state: &mut State<'_, A>,
) -> ObservationResult<bool, A> {
    admission::ordered_lookup(state.admission, closure.len(), 1)?;
    if closure.contains(&candidate) {
        return Ok(false);
    }
    // BFS has already discovered every in-bound vertex before this layer.
    // An unseen successor proves truncation even when a deny already matched.
    if depth == bounds.max_depth {
        return Err(Stop::Native(
            RelationalAuthorizationObservationDenial::TransitiveDepthExhausted {
                maximum_depth: bounds.max_depth,
            },
        ));
    }
    admission::ordered_insert::<A, EntityId>(state.admission, closure.len(), 1, 0)?;
    closure.insert(candidate);
    Ok(true)
}

fn schedule<A: RelationalAuthorizationObservationAdmission>(
    layer: &mut BTreeMap<EntityId, Vec<EntityId>>,
    vertex: EntityId,
    root: EntityId,
    state: &mut State<'_, A>,
) -> ObservationResult<(), A> {
    admission::ordered_lookup(state.admission, layer.len(), 1)?;
    if !layer.contains_key(&vertex) {
        admission::ordered_insert::<A, (EntityId, Vec<EntityId>)>(
            state.admission,
            layer.len(),
            1,
            0,
        )?;
    }
    let roots = layer.entry(vertex).or_default();
    if roots.len() == roots.capacity() {
        let capacity = next_capacity::<A>(roots.capacity())?;
        admission::array::<A, EntityId>(state.admission, capacity)?;
        roots.reserve_exact(capacity - roots.len());
    }
    roots.push(root);
    Ok(())
}

fn next_capacity<A: RelationalAuthorizationObservationAdmission>(
    capacity: usize,
) -> ObservationResult<usize, A> {
    capacity
        .checked_mul(2)
        .map(|doubled| doubled.max(4))
        .ok_or(Stop::AccountingOverflow)
}
