//! Structural candidate layers for one target-anchored point check.
//!
//! Layer `i` of a path holds the entities a witness may name at traversal
//! ordinal `i`. Discovery grows layers from both ends: forward from the
//! principal and backward from the scope, one traversal at a time, until the
//! two sides share a layer (the meet). Each growth step reads adjacency lists
//! under an edge budget; the cheaper side wins, and the budget doubles when
//! neither side fits. Liveness, predicates and field constraints are ignored
//! here, so every layer over-approximates the entities of the witnesses that
//! end at the scope. Entity anchors are exact and narrow a layer directly.
//!
//! Backward steps record the edges they read, so the exact evaluation after
//! the meet expands only along recorded edges. That bounds a point check by
//! the cheaper end of the path, not by the principal's whole reach.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::super::relations::{self, RelationEdge};
use super::super::{admission, Context, ObservationResult, State};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationPathPlan,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalMode,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};

/// First edge budget a growth step may spend before the other side is tried.
const INITIAL_EDGE_BUDGET: usize = 64;

/// Edges one backward step read between layer `i` and candidate layer `i + 1`.
#[derive(Default)]
pub(super) struct RecordedStep {
    /// Source entity to its recorded `(target, relation)` edges.
    pub(super) outgoing: BTreeMap<EntityId, Vec<(EntityId, RelationId)>>,
    /// Target entity to every live `(source, relation)` edge into it. A
    /// single or universal step reads each candidate's whole inverse list.
    pub(super) incoming: BTreeMap<EntityId, Vec<(EntityId, RelationId)>>,
}

impl RecordedStep {
    fn record<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        source: EntityId,
        target: EntityId,
        relation: RelationId,
        incoming: bool,
        state: &mut State<'_, A>,
    ) -> ObservationResult<(), A> {
        let edge = std::mem::size_of::<(EntityId, RelationId)>() as u64;
        admission::ordered_insert::<A, EntityId>(state.admission, self.outgoing.len(), 1, 0)?;
        admission::prepare(state.admission, 1, edge)?;
        self.outgoing
            .entry(source)
            .or_default()
            .push((target, relation));
        if incoming {
            admission::ordered_insert::<A, EntityId>(state.admission, self.incoming.len(), 1, 0)?;
            admission::prepare(state.admission, 1, edge)?;
            self.incoming
                .entry(target)
                .or_default()
                .push((source, relation));
        }
        Ok(())
    }
}

/// Candidate layers from the meet to the scope, with the recorded steps
/// between them.
pub(super) struct Candidates {
    /// Ordinal of the layer both sides reached.
    pub(super) meet: usize,
    /// Layers `meet..=n`, indexed by `ordinal - meet`. The first layer is the
    /// intersection of both sides.
    pub(super) layers: Vec<BTreeSet<EntityId>>,
    /// Steps `meet..n`, indexed by `traversal - meet`.
    pub(super) steps: Vec<RecordedStep>,
}

/// Grow candidate layers until they meet. `None` means a layer became empty,
/// so no witness can exist and the point check denies.
pub(super) fn discover<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    path: &RelationalAuthorizationPathPlan,
    principal: EntityId,
    scope: EntityId,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<Candidates>, A> {
    let length = path.traversals().len();
    let mut forward = anchored(path, 0, BTreeSet::from([principal]), state)?;
    let mut forward_ordinal = 0;
    // Backward layers and steps are pushed from the scope towards the meet.
    let mut backward = vec![anchored(path, length, BTreeSet::from([scope]), state)?];
    let mut steps = Vec::new();
    loop {
        let backward_layer = backward.last().expect(
            /* Proof: `backward` starts with the scope layer and only grows. */
            "the scope layer is present",
        );
        if forward.is_empty() || backward_layer.is_empty() {
            return Ok(None);
        }
        let backward_ordinal = length - steps.len();
        if forward_ordinal == backward_ordinal {
            break;
        }
        let mut budget = INITIAL_EDGE_BUDGET;
        loop {
            let traversal = &path.traversals()[backward_ordinal - 1];
            let mut remaining = budget;
            if let Some((layer, step)) = grow_backward(
                execution,
                context,
                traversal,
                backward_layer,
                &mut remaining,
                state,
            )? {
                let layer = anchored(path, backward_ordinal - 1, layer, state)?;
                backward.push(layer);
                steps.push(step);
                break;
            }
            let traversal = &path.traversals()[forward_ordinal];
            let mut remaining = budget;
            if let Some(layer) = grow_forward(
                execution,
                context,
                traversal,
                &forward,
                &mut remaining,
                state,
            )? {
                forward = anchored(path, forward_ordinal + 1, layer, state)?;
                forward_ordinal += 1;
                break;
            }
            budget = budget.saturating_mul(2);
        }
    }
    let mut layers: Vec<_> = backward.into_iter().rev().collect();
    layers[0].retain(|entity| forward.contains(entity));
    if layers[0].is_empty() {
        return Ok(None);
    }
    steps.reverse();
    Ok(Some(Candidates {
        meet: forward_ordinal,
        layers,
        steps,
    }))
}

/// Keep only the entity every anchor at `ordinal` names, as the exact
/// evaluation's anchor constraint will.
fn anchored<A: RelationalAuthorizationObservationAdmission>(
    path: &RelationalAuthorizationPathPlan,
    ordinal: usize,
    mut layer: BTreeSet<EntityId>,
    state: &mut State<'_, A>,
) -> ObservationResult<BTreeSet<EntityId>, A> {
    admission::prepare(state.admission, path.entity_anchors().len() as u64, 0)?;
    for anchor in path
        .entity_anchors()
        .iter()
        .filter(|anchor| anchor.traversal_ordinal() == ordinal)
    {
        admission::prepare(state.admission, layer.len() as u64, 0)?;
        layer.retain(|entity| *entity == anchor.entity());
    }
    Ok(layer)
}

fn insert<A: RelationalAuthorizationObservationAdmission>(
    layer: &mut BTreeSet<EntityId>,
    entity: EntityId,
    state: &mut State<'_, A>,
) -> ObservationResult<bool, A> {
    admission::ordered_insert::<A, EntityId>(state.admission, layer.len(), 1, 0)?;
    Ok(layer.insert(entity))
}

/// Read one adjacency list within the budget, recording every live relation
/// it holds as a dependency of the decision.
fn edges<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    entity: EntityId,
    traversal: &RelationalAuthorizationTraversal,
    budget: &mut usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<Vec<RelationEdge>>, A> {
    let Some(edges) =
        relations::collect_edges(execution, context, entity, traversal, budget, state)?
    else {
        return Ok(None);
    };
    for edge in &edges {
        state.counters.relation_records_inspected += 1;
        state.relation(edge.relation)?;
    }
    Ok(Some(edges))
}

/// Every entity one traversal reaches from `layer`, ignoring liveness.
fn grow_forward<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    layer: &BTreeSet<EntityId>,
    budget: &mut usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<BTreeSet<EntityId>>, A> {
    let mut next = BTreeSet::new();
    let (include_self, max_depth) = match traversal.mode() {
        RelationalAuthorizationTraversalMode::Single
        | RelationalAuthorizationTraversalMode::All => (false, 1),
        RelationalAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth,
        } => (include_self, max_depth),
    };
    if include_self {
        for &entity in layer {
            insert(&mut next, entity, state)?;
        }
    }
    let mut expanded = BTreeSet::new();
    let mut queue = VecDeque::new();
    for &entity in layer {
        insert(&mut expanded, entity, state)?;
        admission::prepare(
            state.admission,
            1,
            std::mem::size_of::<(EntityId, u32)>() as u64,
        )?;
        queue.push_back((entity, 0_u32));
    }
    while let Some((current, depth)) = queue.pop_front() {
        admission::prepare(state.admission, 1, 0)?;
        if depth >= max_depth {
            continue;
        }
        let Some(edges) = edges(execution, context, current, traversal, budget, state)? else {
            return Ok(None);
        };
        for edge in edges {
            insert(&mut next, edge.other, state)?;
            if depth + 1 < max_depth && insert(&mut expanded, edge.other, state)? {
                admission::prepare(
                    state.admission,
                    1,
                    std::mem::size_of::<(EntityId, u32)>() as u64,
                )?;
                queue.push_back((edge.other, depth + 1));
            }
        }
    }
    Ok(Some(next))
}

/// Every entity from which one traversal reaches `layer`, ignoring liveness,
/// with the edges read on the way.
///
/// A transitive step searches backward breadth-first from all of `layer` at
/// once, so it expands each entity whose distance to `layer` is below the
/// depth bound and records that entity's whole inverse list. Any forward
/// path into `layer` within the bound therefore uses only recorded edges.
fn grow_backward<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    layer: &BTreeSet<EntityId>,
    budget: &mut usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<(BTreeSet<EntityId>, RecordedStep)>, A> {
    let inverse = traversal.inverse();
    let mut previous = BTreeSet::new();
    let mut step = RecordedStep::default();
    let (include_self, max_depth, incoming) = match traversal.mode() {
        RelationalAuthorizationTraversalMode::Single
        | RelationalAuthorizationTraversalMode::All => (false, 1, true),
        RelationalAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth,
        } => (include_self, max_depth, false),
    };
    if include_self {
        for &entity in layer {
            insert(&mut previous, entity, state)?;
        }
    }
    let mut expanded = BTreeSet::new();
    let mut queue = VecDeque::new();
    for &entity in layer {
        insert(&mut expanded, entity, state)?;
        admission::prepare(
            state.admission,
            1,
            std::mem::size_of::<(EntityId, u32)>() as u64,
        )?;
        queue.push_back((entity, 0_u32));
    }
    while let Some((current, depth)) = queue.pop_front() {
        admission::prepare(state.admission, 1, 0)?;
        if depth >= max_depth {
            continue;
        }
        let Some(edges) = edges(execution, context, current, &inverse, budget, state)? else {
            return Ok(None);
        };
        for edge in edges {
            step.record(edge.other, current, edge.relation, incoming, state)?;
            insert(&mut previous, edge.other, state)?;
            if depth + 1 < max_depth && insert(&mut expanded, edge.other, state)? {
                admission::prepare(
                    state.admission,
                    1,
                    std::mem::size_of::<(EntityId, u32)>() as u64,
                )?;
                queue.push_back((edge.other, depth + 1));
            }
        }
    }
    Ok(Some((previous, step)))
}
