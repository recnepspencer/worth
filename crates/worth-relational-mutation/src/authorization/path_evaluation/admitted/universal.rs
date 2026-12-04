//! Non-vacuous universal (`all`)
//! traversal steps for admitted authorization path evaluation.
use std::collections::{BTreeMap, BTreeSet};

use super::{admission, field, relations, Context, ObservationResult, State, Witness};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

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
        let current = witness.current();
        admission::ordered_lookup(state.admission, reached_prev.len(), 1)?;
        if !reached_prev.contains_key(&current) {
            admission::ordered_insert::<A, (EntityId, &Witness)>(
                state.admission,
                reached_prev.len(),
                1,
                0,
            )?;
            reached_prev.insert(current, witness);
        }
    }
    if reached_prev.is_empty() {
        return Ok(BTreeSet::new());
    }
    let inverse = traversal.inverse();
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
            let ids = relations::collect(execution, context, prev, traversal, state)?;
            for id in ids {
                admission::prepare(state.admission, 1, 0)?;
                state.counters.relation_records_inspected += 1;
                let Some((candidate, kind)) =
                    relations::traverse(execution, context, id, prev, traversal, state)?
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
            witness.extend_into(candidate, &mut next, state)?;
        }
    }
    Ok(next)
}
