//! Shared memoization table for single-pass subject reachability.
//!
//! Caches live adjacency lists, cycle-safe monotone fixed-point transitive
//! closures, and observed field values across every path evaluated for one
//! `(snapshot, principal)` policy pass while preserving complete dependencies.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational_contracts::internal_port::identity::data::primitives::KindId;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

use crate::authorization::admission::{self, ObservationResult};
use crate::authorization::path_evaluation::admitted::state::{Context, State, Witness};
use crate::authorization::path_evaluation::admitted::{field, relations};
use crate::authorization::{
    RelationalAuthorizationBudgetedObservationStop, RelationalAuthorizationObservationAdmission,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection,
    RelationalAuthorizationTraversalMode,
};

type AdjacencyKey = (EntityId, KindId, RelationalAuthorizationTraversalDirection);
type TransitiveKey = (
    EntityId,
    KindId,
    RelationalAuthorizationTraversalDirection,
    bool,
    u32,
);

#[derive(Default)]
pub(super) struct ReachabilityMemo {
    adjacency: BTreeMap<AdjacencyKey, Vec<EntityId>>,
    transitive: BTreeMap<TransitiveKey, BTreeSet<EntityId>>,
    fields: BTreeMap<(EntityId, AspectFieldLocator), Option<AspectValue>>,
}

impl ReachabilityMemo {
    pub(super) fn step<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        frontier: &BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeSet<Witness>, A> {
        match traversal.mode() {
            RelationalAuthorizationTraversalMode::Single => {
                self.step_single(execution, context, traversal, frontier, state)
            }
            RelationalAuthorizationTraversalMode::Transitive {
                include_self,
                max_depth,
            } => self.step_transitive(
                execution,
                context,
                traversal,
                include_self,
                max_depth,
                frontier,
                state,
            ),
            RelationalAuthorizationTraversalMode::All => {
                self.step_all(execution, context, traversal, frontier, state)
            }
        }
    }

    fn step_single<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        frontier: &BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeSet<Witness>, A> {
        let single = single_step(traversal);
        let mut next = BTreeSet::new();
        for witness in frontier {
            admission::prepare(state.admission, 1, 0)?;
            let neighbors = self.live_neighbors(execution, context, witness.current(), &single, state)?;
            for neighbor in neighbors {
                insert_extended(witness, neighbor, &mut next, state)?;
            }
        }
        Ok(next)
    }

    /// Monotone least fixed-point tabulation over bounded transitive hops
    /// (`0..=max_depth` when `include_self`, `1..=max_depth` otherwise).
    #[allow(clippy::too_many_arguments)]
    fn step_transitive<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        include_self: bool,
        max_depth: u32,
        frontier: &BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeSet<Witness>, A> {
        let single = single_step(traversal);
        let mut next = BTreeSet::new();
        for witness in frontier {
            admission::prepare(state.admission, 1, 0)?;
            let start = witness.current();
            let key = (
                start,
                traversal.relation_kind(),
                traversal.direction(),
                include_self,
                max_depth,
            );
            if !self.transitive.contains_key(&key) {
                let reached = self.tabulate_fixed_point(
                    execution,
                    context,
                    &single,
                    start,
                    include_self,
                    max_depth,
                    state,
                )?;
                self.transitive.insert(key, reached);
            }
            for &entity in &self.transitive[&key] {
                insert_extended(witness, entity, &mut next, state)?;
            }
        }
        Ok(next)
    }

    /// Cycle-safe monotone fixed-point iteration up to `max_depth`.
    /// Stabilizes as soon as a round discovers no new entities (`frontier_layer.is_empty()`).
    #[allow(clippy::too_many_arguments)]
    fn tabulate_fixed_point<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        single: &RelationalAuthorizationTraversal,
        start: EntityId,
        include_self: bool,
        max_depth: u32,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeSet<EntityId>, A> {
        let mut emitted = BTreeSet::new();
        let mut expanded = BTreeSet::from([start]);
        if include_self {
            emitted.insert(start);
        }
        let mut current_layer = vec![start];
        for _depth in 0..max_depth {
            if current_layer.is_empty() {
                break;
            }
            let mut next_layer = Vec::new();
            for node in current_layer {
                admission::prepare(state.admission, 1, 0)?;
                let neighbors = self.live_neighbors(execution, context, node, single, state)?;
                for neighbor in neighbors {
                    if !emitted.contains(&neighbor) {
                        admission::ordered_insert::<A, EntityId>(
                            state.admission,
                            emitted.len(),
                            1,
                            0,
                        )?;
                        emitted.insert(neighbor);
                    }
                    if !expanded.contains(&neighbor) {
                        admission::ordered_insert::<A, EntityId>(
                            state.admission,
                            expanded.len(),
                            1,
                            0,
                        )?;
                        expanded.insert(neighbor);
                        next_layer.push(neighbor);
                    }
                }
            }
            current_layer = next_layer;
        }
        Ok(emitted)
    }

    /// Non-vacuous fail-closed universal step (`throughAll`).
    fn step_all<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        traversal: &RelationalAuthorizationTraversal,
        frontier: &BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<BTreeSet<Witness>, A> {
        let mut reached_prev: BTreeMap<EntityId, &Witness> = BTreeMap::new();
        for witness in frontier {
            reached_prev.entry(witness.current()).or_insert(witness);
        }
        if reached_prev.is_empty() {
            return Ok(BTreeSet::new());
        }
        let single = single_step(traversal);
        let inverse = inverse_step(traversal);
        let mut candidates = BTreeSet::new();
        for &prev in reached_prev.keys() {
            let neighbors = self.live_neighbors(execution, context, prev, &single, state)?;
            for candidate in neighbors {
                candidates.insert(candidate);
            }
        }
        let mut next = BTreeSet::new();
        for candidate in candidates {
            let predecessors = self.live_neighbors(execution, context, candidate, &inverse, state)?;
            let Some(&first_pred) = predecessors.first() else {
                continue;
            };
            if predecessors
                .iter()
                .all(|pred| reached_prev.contains_key(pred))
            {
                let witness = reached_prev[&first_pred];
                insert_extended(witness, candidate, &mut next, state)?;
            }
        }
        Ok(next)
    }

    pub(super) fn live_neighbors<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        entity: EntityId,
        single: &RelationalAuthorizationTraversal,
        state: &mut State<'_, A>,
    ) -> ObservationResult<Vec<EntityId>, A> {
        let key = (entity, single.relation_kind(), single.direction());
        if let Some(cached) = self.adjacency.get(&key) {
            return Ok(cached.clone());
        }
        let ids = relations::collect(execution, context, entity, single, state)?;
        let mut neighbors = Vec::new();
        for id in ids {
            admission::prepare(state.admission, 1, 0)?;
            state.counters.relation_records_inspected += 1;
            let Some((candidate, kind)) =
                relations::traverse(execution, context, id, entity, single, state)?
            else {
                continue;
            };
            state.entity(candidate)?;
            if field::live(execution, context, candidate, kind, state)? {
                neighbors.push(candidate);
            }
        }
        neighbors.sort_unstable();
        neighbors.dedup();
        self.adjacency.insert(key, neighbors.clone());
        Ok(neighbors)
    }

    pub(super) fn observe_field<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        entity: EntityId,
        kind: KindId,
        locator: &AspectFieldLocator,
        state: &mut State<'_, A>,
    ) -> ObservationResult<Option<AspectValue>, A> {
        let key = (entity, locator.clone());
        if let Some(cached) = self.fields.get(&key) {
            return Ok(cached.clone());
        }
        state.counters.predicate_fields_inspected += 1;
        state.counters.entity_records_inspected += 1;
        state.field(entity, locator)?;
        let observed = field::observe(execution, context, entity, kind, locator, state)?;
        self.fields.insert(key, observed.clone());
        Ok(observed)
    }
}

fn insert_extended<A: RelationalAuthorizationObservationAdmission>(
    witness: &Witness,
    next_entity: EntityId,
    target: &mut BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<(), A> {
    let count = witness
        .entities
        .len()
        .checked_add(1)
        .ok_or(RelationalAuthorizationBudgetedObservationStop::AccountingOverflow)?;
    admission::ordered_insert::<A, Witness>(state.admission, target.len(), count, 0)?;
    admission::array::<A, EntityId>(state.admission, count)?;
    let mut entities = Vec::with_capacity(count);
    entities.extend_from_slice(&witness.entities);
    entities.push(next_entity);
    target.insert(Witness { entities });
    Ok(())
}

pub(super) fn single_step(
    traversal: &RelationalAuthorizationTraversal,
) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::new(
        traversal.relation_kind(),
        traversal.from_kind(),
        traversal.to_kind(),
        traversal.direction(),
    )
}

fn inverse_step(traversal: &RelationalAuthorizationTraversal) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::new(
        traversal.relation_kind(),
        traversal.from_kind(),
        traversal.to_kind(),
        match traversal.direction() {
            RelationalAuthorizationTraversalDirection::Forward => {
                RelationalAuthorizationTraversalDirection::Reverse
            }
            RelationalAuthorizationTraversalDirection::Reverse => {
                RelationalAuthorizationTraversalDirection::Forward
            }
        },
    )
}
