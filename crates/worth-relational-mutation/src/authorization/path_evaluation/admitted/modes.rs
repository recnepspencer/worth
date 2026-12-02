//! Cycle-safe bounded transitive closure and non-vacuous universal (`all`)
//! traversal steps for admitted authorization path evaluation.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{admission, field, relations, Context, ObservationResult, State, Witness};
use crate::authorization::{
    RelationalAuthorizationBudgetedObservationStop, RelationalAuthorizationObservationAdmission,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

/// Bounded, cycle-safe BFS fixed-point expansion of a self-relation (`0..=max_depth`
/// when `include_self` is true, `1..=max_depth` when false).
///
/// Complexity: O((V_reached + E_reached) log V_reached) per distinct frontier
/// entity within `max_depth`, never re-expanding a visited node on cycles.
pub(super) fn traverse_transitive<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    include_self: bool,
    max_depth: u32,
    anchor: Option<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let single = single_step(traversal);
    let mut closure_memo: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
    let mut next = BTreeSet::new();
    for witness in frontier {
        admission::prepare(state.admission, 1, 0)?;
        let start = witness.current();
        if !closure_memo.contains_key(&start) {
            let reached =
                compute_transitive_closure(execution, context, &single, start, include_self, max_depth, state)?;
            closure_memo.insert(start, reached);
        }
        let reached = &closure_memo[&start];
        if let Some(target) = anchor {
            if reached.contains(&target) {
                insert_extended_witness(witness, target, &mut next, state)?;
            }
        } else {
            for &entity in reached {
                insert_extended_witness(witness, entity, &mut next, state)?;
            }
        }
    }
    Ok(next)
}

/// Computes the exact cycle-safe transitive closure from `start` up to `max_depth`.
///
/// Tracks `expanded` separately from `emitted` so strict (`include_self == false`)
/// traversals emit `start` only if a real cycle of length `1..=max_depth` returns
/// to it, while still expanding `start` at most once.
fn compute_transitive_closure<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    single: &RelationalAuthorizationTraversal,
    start: EntityId,
    include_self: bool,
    max_depth: u32,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<EntityId>, A> {
    let mut emitted = BTreeSet::new();
    let mut expanded = BTreeSet::new();
    let mut queue = VecDeque::new();
    if include_self {
        admission::ordered_insert::<A, EntityId>(state.admission, 0, 1, 0)?;
        emitted.insert(start);
    }
    admission::ordered_insert::<A, EntityId>(state.admission, 0, 1, 0)?;
    expanded.insert(start);
    admission::prepare(state.admission, 1, std::mem::size_of::<(EntityId, u32)>() as u64)?;
    queue.push_back((start, 0_u32));

    while let Some((current, depth)) = queue.pop_front() {
        admission::prepare(state.admission, 1, 0)?;
        if depth >= max_depth {
            continue;
        }
        let ids = relations::collect(execution, context, current, single, state)?;
        for id in ids {
            admission::prepare(state.admission, 1, 0)?;
            state.counters.relation_records_inspected += 1;
            let Some((candidate, kind)) =
                relations::traverse(execution, context, id, current, single, state)?
            else {
                continue;
            };
            state.entity(candidate)?;
            if !field::live(execution, context, candidate, kind, state)? {
                continue;
            }
            if !emitted.contains(&candidate) {
                admission::ordered_insert::<A, EntityId>(state.admission, emitted.len(), 1, 0)?;
                emitted.insert(candidate);
            }
            if depth + 1 < max_depth && !expanded.contains(&candidate) {
                admission::ordered_insert::<A, EntityId>(state.admission, expanded.len(), 1, 0)?;
                expanded.insert(candidate);
                admission::prepare(
                    state.admission,
                    1,
                    std::mem::size_of::<(EntityId, u32)>() as u64,
                )?;
                queue.push_back((candidate, depth + 1));
            }
        }
    }
    Ok(emitted)
}

/// Non-vacuous fail-closed universal step (`throughAll`): a target entity `b`
/// enters the next frontier iff its live predecessor set along `traversal` is
/// non-empty and every such live predecessor is present in `frontier`.
///
/// Complexity: O((|Reach_i| + |Cand|) * avg_degree * log |Reach_i|). If
/// `frontier` is empty, returns empty immediately with zero adjacency reads.
pub(super) fn traverse_all<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    anchor: Option<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut reached_prev: BTreeMap<EntityId, &Witness> = BTreeMap::new();
    for witness in frontier {
        admission::prepare(state.admission, 1, 0)?;
        reached_prev.entry(witness.current()).or_insert(witness);
    }
    if reached_prev.is_empty() {
        return Ok(BTreeSet::new());
    }
    let single = single_step(traversal);
    let inverse = inverse_step(traversal);
    let target_kind = match traversal.direction() {
        RelationalAuthorizationTraversalDirection::Forward => traversal.to_kind(),
        RelationalAuthorizationTraversalDirection::Reverse => traversal.from_kind(),
    };

    let mut candidates = BTreeSet::new();
    if let Some(target) = anchor {
        state.entity(target)?;
        if field::live(execution, context, target, target_kind, state)? {
            admission::ordered_insert::<A, EntityId>(state.admission, 0, 1, 0)?;
            candidates.insert(target);
        }
    } else {
        for &prev in reached_prev.keys() {
            admission::prepare(state.admission, 1, 0)?;
            let ids = relations::collect(execution, context, prev, &single, state)?;
            for id in ids {
                admission::prepare(state.admission, 1, 0)?;
                state.counters.relation_records_inspected += 1;
                let Some((candidate, kind)) =
                    relations::traverse(execution, context, id, prev, &single, state)?
                else {
                    continue;
                };
                state.entity(candidate)?;
                if field::live(execution, context, candidate, kind, state)?
                    && !candidates.contains(&candidate)
                {
                    admission::ordered_insert::<A, EntityId>(
                        state.admission,
                        candidates.len(),
                        1,
                        0,
                    )?;
                    candidates.insert(candidate);
                }
            }
        }
    }

    let mut next = BTreeSet::new();
    for candidate in candidates {
        admission::prepare(state.admission, 1, 0)?;
        let inv_ids = relations::collect(execution, context, candidate, &inverse, state)?;
        let mut predecessors = BTreeSet::new();
        for id in inv_ids {
            admission::prepare(state.admission, 1, 0)?;
            state.counters.relation_records_inspected += 1;
            let Some((pred, pred_kind)) =
                relations::traverse(execution, context, id, candidate, &inverse, state)?
            else {
                continue;
            };
            state.entity(pred)?;
            if field::live(execution, context, pred, pred_kind, state)?
                && !predecessors.contains(&pred)
            {
                admission::ordered_insert::<A, EntityId>(
                    state.admission,
                    predecessors.len(),
                    1,
                    0,
                )?;
                predecessors.insert(pred);
            }
        }
        // Fail closed on empty predecessor set (`throughAll_vacuous_fails_closed`).
        let Some(&first_pred) = predecessors.first() else {
            continue;
        };
        if predecessors
            .iter()
            .all(|pred| reached_prev.contains_key(pred))
        {
            let witness = reached_prev[&first_pred];
            insert_extended_witness(witness, candidate, &mut next, state)?;
        }
    }
    Ok(next)
}

fn insert_extended_witness<A: RelationalAuthorizationObservationAdmission>(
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

fn single_step(traversal: &RelationalAuthorizationTraversal) -> RelationalAuthorizationTraversal {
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
