//! Target-anchored point check: may the principal reach this scope along
//! one path?
//!
//! Discovery (`candidates`) grows structural candidate layers from both ends
//! of the path until they meet. Each step tries both sides under one edge
//! budget that doubles from a single edge, so the side that grows is the one
//! whose reads first fit: the cheaper side, within a factor of two. The exact
//! evaluation then runs the forward witness semantics over the edges
//! discovery recorded: forward steps up to the meet (a forward universal step
//! reads its candidates' predecessors live), the meet layer as a filter, and
//! backward-recorded steps after it. A witness that ends at the scope names,
//! at every ordinal, an entity of that ordinal's candidate layer, so the
//! filter keeps every such witness and the decision and witness equal the
//! full forward walk's: the least witness, in canonical order, that ends at
//! the scope.
//!
//! Dependencies. Both the allow and the deny decision record every read the
//! check's successful growth steps and its exact evaluation made: each
//! adjacency list, each live relation on those lists, each entity whose
//! liveness or fields were judged. A growth attempt abandoned for its budget
//! retains nothing; its partial reads chose a side, never the decision. A new
//! witness after a write must cross a recorded locus: walk it backward from
//! the scope and each backward step uses an edge on a recorded inverse list,
//! walk it forward from the principal and each forward step uses an edge on a
//! recorded forward list, so it meets inside the old candidate layers; there,
//! the exact evaluation judged it and every judgement that rejected it is a
//! recorded read. A lost witness changes one of its own recorded relations,
//! entities or fields.
//!
//! Cost. Each growth step reads at most twice the cheaper side's edges, plus
//! the abandoned probes, whose budgets double from one edge. A forward
//! universal step and related-entity or exact-adjacency constraints read the
//! lists they name in full, as the forward walk does.
use std::collections::BTreeSet;

use super::{admission, constraints, Context, ObservationResult, State, Witness};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationCounters,
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathObservation,
    RelationalAuthorizationPathPlan, RelationalAuthorizationPathWitness,
    RelationalAuthorizationTraversalMode,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
use worth_relational_contracts::internal_port::schema::data::aspect_contracts::lowered_plan::AspectContractPlanCatalog;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;

mod candidates;
mod indexed_growth;
mod recorded;
mod side_choice;

pub(in crate::internal_port::authorization) fn evaluate_path<
    A: RelationalAuthorizationObservationAdmission,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    (aspect_plans, closures): (
        &AspectContractPlanCatalog,
        &crate::authorization::RelationalAuthorizationReachabilityIndexes,
    ),
    view: &VisibilityProjectionView,
    plan: &RelationalAuthorizationObservationPlan,
    path: &RelationalAuthorizationPathPlan,
    counters: &mut RelationalAuthorizationObservationCounters,
    admission: &mut A,
) -> ObservationResult<RelationalAuthorizationPathObservation, A> {
    let context = Context {
        aspect_plans,
        view,
        closures,
    };
    let mut state = State::new(plan.principal(), counters, admission)?;
    // A materialized path answers from one stored pair (and, when allowed,
    // rebuilds the least witness); its closures never truncate.
    if let Some(found) = super::materialized::point_check(
        execution,
        &context,
        (plan.principal(), plan.scope()),
        path,
        &mut state,
    )? {
        let witness = found.map(RelationalAuthorizationPathWitness::new);
        let dependencies = state.finish()?;
        return Ok(RelationalAuthorizationPathObservation::new(
            witness.is_some(),
            witness,
            dependencies,
            true,
        ));
    }
    if saturation_required(path) {
        return forward(execution, &context, plan, path, state);
    }
    state.counters.paths_evaluated += 1;
    admission::ordered_insert::<A, Witness>(
        state.admission,
        0,
        1,
        std::mem::size_of::<EntityId>(),
    )?;
    let mut frontier = BTreeSet::from([Witness {
        entities: vec![plan.principal()],
    }]);
    state.counters.maximum_frontier_width = state.counters.maximum_frontier_width.max(1);
    // The principal's own constraints are the cheapest rejection; judge them
    // before any adjacency read.
    constraints::apply(execution, &context, path, 0, &mut frontier, &mut state)?;
    // A pinned resource segment ends every witness at that resource, so a
    // point check on any other scope has no witness; this reads no record. A
    // path without traversals has no segment to pin.
    let pinned = path
        .resource_path()
        .filter(|_| !path.traversals().is_empty());
    let pinned_elsewhere = pinned.is_some_and(|(_, resource)| resource != plan.scope());
    // A segment pinned from the principal itself reads the principal as a
    // predecessor, which must be live, as the pinned forward walk judges it.
    let principal_unavailable =
        matches!(pinned, Some((0, _))) && !frontier.is_empty() && !pinned_elsewhere && {
            state.entity(plan.principal())?;
            !super::field::live(
                execution,
                &context,
                plan.principal(),
                plan.principal_kind(),
                &mut state,
            )?
        };
    let witness = if frontier.is_empty() || pinned_elsewhere || principal_unavailable {
        None
    } else {
        match candidates::discover(
            execution,
            &context,
            path,
            plan.principal(),
            plan.scope(),
            &mut state,
        )? {
            Some(candidates) => witness(
                execution,
                &context,
                plan,
                path,
                &candidates,
                frontier,
                &mut state,
            )?,
            None => None,
        }
    };
    let dependencies = state.finish()?;
    Ok(RelationalAuthorizationPathObservation::new(
        witness.is_some(),
        witness,
        dependencies,
        true,
    ))
}

fn witness<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    plan: &RelationalAuthorizationObservationPlan,
    path: &RelationalAuthorizationPathPlan,
    candidates: &candidates::Candidates,
    mut frontier: BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<RelationalAuthorizationPathWitness>, A> {
    let meet = candidates.meet;
    for (index, traversal) in path.traversals().iter().enumerate() {
        if index == meet {
            keep_candidates(&mut frontier, &candidates.layers[0], state)?;
        }
        state.counters.maximum_frontier_width =
            state.counters.maximum_frontier_width.max(frontier.len());
        if frontier.is_empty() {
            return Ok(None);
        }
        admission::prepare(state.admission, 1 + path.entity_anchors().len() as u64, 0)?;
        frontier = if index >= meet {
            recorded::traverse(
                execution,
                context,
                traversal,
                &candidates.steps[index - meet],
                &candidates.layers[index + 1 - meet],
                &frontier,
                state,
            )?
        } else if traversal.mode() == RelationalAuthorizationTraversalMode::All {
            // A forward universal step needs each candidate's predecessor
            // list, which forward growth did not read.
            let anchor = super::super::unique_anchor_at(path, index + 1);
            super::traverse(
                execution,
                context,
                traversal,
                anchor,
                &frontier,
                state,
                path.complete_transitive_required(),
            )?
        } else {
            let targets = candidates
                .forward
                .get(index + 1)
                .unwrap_or(&candidates.layers[0]);
            recorded::traverse(
                execution,
                context,
                traversal,
                &candidates.forward_steps[index],
                targets,
                &frontier,
                state,
            )?
        };
        constraints::apply(execution, context, path, index + 1, &mut frontier, state)?;
    }
    if meet == path.traversals().len() {
        keep_candidates(&mut frontier, &candidates.layers[0], state)?;
    }
    state.counters.maximum_frontier_width =
        state.counters.maximum_frontier_width.max(frontier.len());
    for candidate in &frontier {
        admission::prepare(state.admission, 1, 0)?;
        if candidate.current() == plan.scope() {
            admission::array::<A, EntityId>(state.admission, candidate.entities.len())?;
            return Ok(Some(RelationalAuthorizationPathWitness::new(
                candidate.entities.clone(),
            )));
        }
    }
    Ok(None)
}

fn keep_candidates<A: RelationalAuthorizationObservationAdmission>(
    frontier: &mut BTreeSet<Witness>,
    layer: &BTreeSet<EntityId>,
    state: &mut State<'_, A>,
) -> ObservationResult<(), A> {
    admission::prepare(state.admission, frontier.len() as u64, 0)?;
    frontier.retain(|witness| layer.contains(&witness.current()));
    Ok(())
}

/// A transitive step that must saturate refuses unless the bounded search
/// from every frontier root reached a fixed point. That judgement covers the
/// principal's whole reach, so such a path keeps the forward walk.
fn saturation_required(path: &RelationalAuthorizationPathPlan) -> bool {
    path.complete_transitive_required()
        && path.traversals().iter().any(|traversal| {
            matches!(
                traversal.mode(),
                RelationalAuthorizationTraversalMode::Transitive { .. }
            )
        })
}

/// The forward walk's point check: every witness from the principal, then the
/// least one that ends at the scope.
fn forward<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    plan: &RelationalAuthorizationObservationPlan,
    path: &RelationalAuthorizationPathPlan,
    mut state: State<'_, A>,
) -> ObservationResult<RelationalAuthorizationPathObservation, A> {
    let frontier = super::reach(execution, context, plan.principal(), path, &mut state)?;
    let mut witness = None;
    for candidate in &frontier {
        admission::prepare(state.admission, 1, 0)?;
        if candidate.current() == plan.scope() {
            admission::array::<A, EntityId>(state.admission, candidate.entities.len())?;
            witness = Some(RelationalAuthorizationPathWitness::new(
                candidate.entities.clone(),
            ));
            break;
        }
    }
    let dependencies = state.finish()?;
    Ok(RelationalAuthorizationPathObservation::new(
        witness.is_some(),
        witness,
        dependencies,
        true,
    ))
}
