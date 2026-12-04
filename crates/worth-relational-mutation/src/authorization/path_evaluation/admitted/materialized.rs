//! Answering a whole path from its maintained materialization.
//!
//! The materialization holds the closure of the path's product graph
//! (`PathMaterializationIndex`): the path reaches scope `s` from principal
//! `p` iff the pair `((p, 0), (s, last))` is stored, and every scope `p`
//! reaches is the last layer of `p`'s row. A decision depends on the entries
//! it read, as a closure read does.
//!
//! Coverage needs every transitive step's closure exact, and those closures
//! are not dependencies. That is sound: a denial over the unbounded product
//! closure is a denial over the bounded steps, and an allow's witness checks
//! each of its own steps (a closure probe or an adjacency read, each
//! recorded). A cached listing is invalidated by the touches of the
//! principal's materialized row: an edge change that moves a principal's
//! bounded answer lies on a product path from that principal, so the
//! commit's over-delete or insertion product edits (and touches) its row.
//!
//! An allowed point check also reports layer 1's least witness. It is built
//! greedily: at each stage the next entity is the least one that still
//! reaches the scope (the scope's row answers this for every stage at once)
//! and that the step reaches from the current entity: a closure step probes
//! each candidate in the step's own closure, a single step reads each
//! candidate's incoming list while that is cheaper than the current entity's
//! list (and the current entity's list otherwise), so each read records its
//! own dependency. Greedy choice over "still reaches the scope" yields the
//! lexicographically least witness.
use std::collections::BTreeSet;

use super::state::{Context, State, Witness};
use crate::authorization::admission::{self, ObservationResult};
use crate::authorization::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationPathPlan,
    RelationalAuthorizationReachabilityDependency as Read, RelationalAuthorizationTraversalMode,
};
use worth_relational_branch::internal_port::indexes::data::path_materialization::PathMaterializationIndex;
use worth_relational_branch::internal_port::indexes::data::relation_reachability::ReachabilityDirection;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;

/// Every scope `path` reaches from `principal`, when a covering
/// materialization is selected; `None` leaves the path to the walk.
pub(in crate::internal_port::authorization) fn scopes<
    A: RelationalAuthorizationObservationAdmission,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    principal: EntityId,
    path: &RelationalAuthorizationPathPlan,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<BTreeSet<EntityId>>, A> {
    let Some((index, materialized)) = context.closures.for_path(path) else {
        return Ok(None);
    };
    crate::contracts::execution::request_custody::check_request(execution)
        .map_err(Stop::Execution)?;
    state.counters.paths_evaluated += 1;
    let row = materialized.row(principal, ReachabilityDirection::Descendants);
    let length = row.map_or(0, |row| row.len());
    admission::prepare(state.admission, length as u64 + 1, 0)?;
    state.counters.reachability_ranges_read += 1;
    state.counters.reachability_entries_read += length;
    state.reachability(Read::Range {
        index,
        root: principal,
        direction: ReachabilityDirection::Descendants,
    })?;
    let mut scopes = BTreeSet::new();
    for (scope, _) in PathMaterializationIndex::layer(row, materialized.last_layer()) {
        admission::ordered_insert::<A, EntityId>(state.admission, scopes.len(), 1, 0)?;
        scopes.insert(scope);
    }
    Ok(Some(scopes))
}

/// The point check of `path` from `principal` to `scope`, when a covering
/// materialization is selected: `Some(witness)` (`None` inside when denied);
/// `None` leaves the path to the anchored evaluator.
pub(in crate::internal_port::authorization) fn point_check<
    A: RelationalAuthorizationObservationAdmission,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    (principal, scope): (EntityId, EntityId),
    path: &RelationalAuthorizationPathPlan,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<Option<Vec<EntityId>>>, A> {
    let Some((index, materialized)) = context.closures.for_path(path) else {
        return Ok(None);
    };
    crate::contracts::execution::request_custody::check_request(execution)
        .map_err(Stop::Execution)?;
    admission::prepare(state.admission, 1, 0)?;
    state.counters.reachability_pairs_probed += 1;
    state.reachability(Read::Pair {
        index,
        from: principal,
        to: scope,
    })?;
    if materialized.distance(principal, scope).is_none() {
        state.counters.paths_evaluated += 1;
        return Ok(Some(None));
    }
    let row = materialized.row(scope, ReachabilityDirection::Ancestors);
    let length = row.map_or(0, |row| row.len());
    admission::prepare(state.admission, length as u64 + 1, 0)?;
    state.counters.reachability_ranges_read += 1;
    state.counters.reachability_entries_read += length;
    state.reachability(Read::Range {
        index,
        root: scope,
        direction: ReachabilityDirection::Ancestors,
    })?;
    let mut witness = Witness {
        entities: vec![principal],
    };
    let last = path.traversals().len();
    for (step, traversal) in path.traversals().iter().enumerate() {
        admission::prepare(state.admission, 1, 0)?;
        let layer =
            PathMaterializationIndex::departure(u16::try_from(step + 1).unwrap_or(u16::MAX));
        // The entities that still reach the scope from this stage, ascending.
        let candidates: Vec<EntityId> = if step + 1 == last {
            vec![scope]
        } else {
            PathMaterializationIndex::layer(row, layer)
                .map(|(entity, _)| entity)
                .collect()
        };
        admission::array::<A, EntityId>(state.admission, candidates.len())?;
        let next = match traversal.mode() {
            // A closure step: probe each candidate in the step's closure, so
            // the cost follows the scope's ancestry, not the current entity's
            // reach.
            RelationalAuthorizationTraversalMode::Transitive {
                include_self,
                max_depth,
            } => {
                let Some(closure) = super::indexed::IndexedStep::select(context, traversal) else {
                    return Ok(None);
                };
                let bounds = super::transitive::Bounds {
                    include_self,
                    max_depth,
                    require_complete: false,
                };
                let mut chosen = None;
                for candidate in candidates {
                    admission::prepare(state.admission, 1, 0)?;
                    if closure.probe(execution, witness.current(), candidate, bounds, state)? {
                        chosen = Some(candidate);
                        break;
                    }
                }
                chosen
            }
            // A single step: the cheaper side, as a point check reads it.
            _ => single_step(execution, context, traversal, &witness, &candidates, state)?,
        };
        match next {
            Some(next) => witness.entities.push(next),
            // The materialization and the steps disagree: leave the decision
            // to the evaluator that reads the steps alone.
            None => return Ok(None),
        }
    }
    admission::array::<A, EntityId>(state.admission, witness.entities.len())?;
    state.counters.paths_evaluated += 1;
    Ok(Some(Some(witness.entities)))
}

/// The least candidate a single step reaches from the witness's current
/// entity. Each candidate's own incoming list is read (anchored on it) while
/// those reads cost less than the current entity's whole list; otherwise the
/// current entity's list is read once. Either way the read is the step's
/// own, so it records its own dependency.
fn single_step<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &crate::authorization::RelationalAuthorizationTraversal,
    witness: &Witness,
    candidates: &[EntityId],
    state: &mut State<'_, A>,
) -> ObservationResult<Option<EntityId>, A> {
    let current = BTreeSet::from([witness.clone()]);
    let forward =
        super::relations::exact_list_len(execution, context, witness.current(), traversal, state)?;
    let inverse = traversal.inverse();
    let mut spent = 0_usize;
    for &candidate in candidates {
        let backward =
            super::relations::exact_list_len(execution, context, candidate, &inverse, state)?;
        let (Some(forward), Some(backward)) = (forward, backward) else {
            break;
        };
        spent = spent.saturating_add(backward);
        if spent > forward {
            break;
        }
        let reached = super::traverse(
            execution,
            context,
            traversal,
            Some(candidate),
            &current,
            state,
            false,
        )?;
        if !reached.is_empty() {
            return Ok(Some(candidate));
        }
    }
    let reached = super::traverse(execution, context, traversal, None, &current, state, false)?;
    Ok(reached
        .iter()
        .map(Witness::current)
        .find(|entity| candidates.binary_search(entity).is_ok()))
}
