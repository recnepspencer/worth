//! Exact traversal steps over the edges a candidate growth step recorded.
//!
//! Each step keeps the forward semantics of `traverse_single`,
//! `modes::traverse_transitive` and `modes::traverse_all`, but expands only
//! into the next candidate layer. Liveness, kinds and relation identity are
//! checked and recorded exactly as the forward walk records them.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::super::{admission, field, Context, ObservationResult, State, Witness};
use super::candidates::RecordedStep;
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection, RelationalAuthorizationTraversalMode,
};
use worth_relational_contracts::internal_port::identity::data::primitives::KindId;
use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};

pub(super) fn traverse<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    step: &RecordedStep,
    targets: &BTreeSet<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let (target_kind, source_kind) = match traversal.direction() {
        RelationalAuthorizationTraversalDirection::Forward => {
            (traversal.to_kind(), traversal.from_kind())
        }
        RelationalAuthorizationTraversalDirection::Reverse => {
            (traversal.from_kind(), traversal.to_kind())
        }
    };
    match traversal.mode() {
        RelationalAuthorizationTraversalMode::Single => single(
            execution,
            context,
            target_kind,
            step,
            targets,
            frontier,
            state,
        ),
        RelationalAuthorizationTraversalMode::Transitive { .. } if step.indexed => {
            indexed(step, targets, frontier, state)
        }
        RelationalAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth,
        } => {
            let mut closures: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
            let mut next = BTreeSet::new();
            for witness in frontier {
                admission::prepare(state.admission, 1, 0)?;
                let start = witness.current();
                if !closures.contains_key(&start) {
                    let reached = closure(
                        execution,
                        context,
                        target_kind,
                        step,
                        start,
                        include_self,
                        max_depth,
                        state,
                    )?;
                    closures.insert(start, reached);
                }
                for &entity in closures[&start].intersection(targets) {
                    witness.extend_into(entity, &mut next, state)?;
                }
            }
            Ok(next)
        }
        RelationalAuthorizationTraversalMode::All => all(
            execution,
            context,
            target_kind,
            source_kind,
            step,
            targets,
            frontier,
            state,
        ),
    }
}

/// A closure-answered step: each witness extends to every target its
/// recorded closure reaches. The closure holds live entities only, and its
/// reads are already the decision's dependencies.
fn indexed<A: RelationalAuthorizationObservationAdmission>(
    step: &RecordedStep,
    targets: &BTreeSet<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut next = BTreeSet::new();
    for witness in frontier {
        admission::prepare(state.admission, 1, 0)?;
        let Some(reached) = step.reached.get(&witness.current()) else {
            continue;
        };
        for &entity in reached.intersection(targets) {
            witness.extend_into(entity, &mut next, state)?;
        }
    }
    Ok(next)
}

/// Record one recorded edge's relation and target, then report whether the
/// target is a live entity of `kind`.
fn admit_edge<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    entity: EntityId,
    relation: RelationId,
    kind: KindId,
    state: &mut State<'_, A>,
) -> ObservationResult<bool, A> {
    // Discovery read and counted this relation's metadata; no read repeats here.
    admission::prepare(state.admission, 1, 0)?;
    state.relation(relation)?;
    state.entity(entity)?;
    field::live(execution, context, entity, kind, state)
}

fn single<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    kind: KindId,
    step: &RecordedStep,
    targets: &BTreeSet<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut next = BTreeSet::new();
    for witness in frontier {
        admission::prepare(state.admission, 1, 0)?;
        let Some(edges) = step.outgoing.get(&witness.current()) else {
            continue;
        };
        for &(target, relation) in edges {
            if !targets.contains(&target) {
                continue;
            }
            if admit_edge(execution, context, target, relation, kind, state)? {
                witness.extend_into(target, &mut next, state)?;
            }
        }
    }
    Ok(next)
}

/// The forward bounded closure of `modes::compute_transitive_closure`, run
/// over recorded edges. The backward step recorded every edge on every path
/// into its candidate layer within the depth bound, so the closure agrees with
/// the full graph on every candidate entity.
#[allow(clippy::too_many_arguments)]
fn closure<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    kind: KindId,
    step: &RecordedStep,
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
    admission::prepare(
        state.admission,
        1,
        std::mem::size_of::<(EntityId, u32)>() as u64,
    )?;
    queue.push_back((start, 0_u32));
    while let Some((current, depth)) = queue.pop_front() {
        admission::prepare(state.admission, 1, 0)?;
        if depth >= max_depth {
            continue;
        }
        let Some(edges) = step.outgoing.get(&current) else {
            continue;
        };
        for &(candidate, relation) in edges {
            if !admit_edge(execution, context, candidate, relation, kind, state)? {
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

/// `modes::traverse_all` over recorded edges: a candidate enters iff it is
/// live and its live predecessor set is non-empty and inside the frontier.
/// The backward step read each candidate's whole inverse list, so
/// `step.incoming` is the complete predecessor set.
#[allow(clippy::too_many_arguments)]
fn all<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    target_kind: KindId,
    source_kind: KindId,
    step: &RecordedStep,
    targets: &BTreeSet<EntityId>,
    frontier: &BTreeSet<Witness>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<Witness>, A> {
    let mut reached: BTreeMap<EntityId, &Witness> = BTreeMap::new();
    for witness in frontier {
        admission::prepare(state.admission, 1, 0)?;
        reached.entry(witness.current()).or_insert(witness);
    }
    let mut next = BTreeSet::new();
    if reached.is_empty() {
        return Ok(next);
    }
    for &candidate in targets {
        admission::prepare(state.admission, 1, 0)?;
        let Some(edges) = step.incoming.get(&candidate) else {
            continue;
        };
        if !edges.iter().any(|(source, _)| reached.contains_key(source)) {
            continue;
        }
        state.entity(candidate)?;
        if !field::live(execution, context, candidate, target_kind, state)? {
            continue;
        }
        let mut predecessors = BTreeSet::new();
        for &(source, relation) in edges {
            if admit_edge(execution, context, source, relation, source_kind, state)?
                && !predecessors.contains(&source)
            {
                admission::ordered_insert::<A, EntityId>(
                    state.admission,
                    predecessors.len(),
                    1,
                    0,
                )?;
                predecessors.insert(source);
            }
        }
        // Fail closed on an empty predecessor set, as the forward step does.
        let Some(first) = predecessors.first() else {
            continue;
        };
        if predecessors
            .iter()
            .all(|source| reached.contains_key(source))
        {
            reached[first].extend_into(candidate, &mut next, state)?;
        }
    }
    Ok(next)
}
