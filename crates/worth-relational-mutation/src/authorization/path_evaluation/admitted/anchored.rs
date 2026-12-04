//! Target-anchored point check: may the principal reach this scope along
//! one path?
//!
//! Discovery (`candidates`) grows structural candidate layers from both ends
//! of the path, choosing at each step whichever side reads fewer edges, until
//! they meet. The exact evaluation then runs the forward witness semantics:
//! live forward steps up to the meet, the meet layer as a filter, and steps
//! over recorded backward edges after it. A witness that ends at the scope
//! names, at every ordinal, an entity of that ordinal's candidate layer, so
//! the filter keeps every such witness and the decision and witness equal the
//! full forward walk's: the least witness, in canonical order, that ends at
//! the scope.
//!
//! Dependencies. Both the allow and the deny decision record every read this
//! check makes: each adjacency list read during discovery and evaluation,
//! each live relation on those lists, each entity whose liveness or fields
//! were judged. A new witness after a write must cross a recorded locus: walk
//! it backward from the scope and each backward step uses an edge on a
//! recorded inverse list, walk it forward from the principal and each forward
//! step uses an edge on a recorded forward list, so it meets inside the old
//! candidate layers; there, the exact evaluation judged it and every judgement
//! that rejected it is a recorded read. A lost witness changes one of its own
//! recorded relations, entities or fields. The read set is bounded by the
//! cheaper side's edge reads, not by the principal's reach.
use std::collections::BTreeSet;

use super::{admission, constraints, Context, ObservationResult, State, Witness};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationCounters,
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathObservation,
    RelationalAuthorizationPathPlan, RelationalAuthorizationPathWitness,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
use worth_relational_contracts::internal_port::schema::data::aspect_contracts::lowered_plan::AspectContractPlanCatalog;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;

mod candidates;
mod recorded;

pub(in crate::internal_port::authorization) fn evaluate_path<
    A: RelationalAuthorizationObservationAdmission,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    aspect_plans: &AspectContractPlanCatalog,
    view: &VisibilityProjectionView,
    plan: &RelationalAuthorizationObservationPlan,
    path: &RelationalAuthorizationPathPlan,
    counters: &mut RelationalAuthorizationObservationCounters,
    admission: &mut A,
) -> ObservationResult<RelationalAuthorizationPathObservation, A> {
    let context = Context { aspect_plans, view };
    let mut state = State::new(plan.principal(), counters, admission)?;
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
    let witness = if frontier.is_empty() {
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
        frontier = if index < meet {
            let anchor = super::super::unique_anchor_at(path, index + 1);
            super::traverse(execution, context, traversal, anchor, &frontier, state)?
        } else {
            recorded::traverse(
                execution,
                context,
                traversal,
                &candidates.steps[index - meet],
                &candidates.layers[index + 1 - meet],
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
