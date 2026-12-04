//! Structural candidate layers for one target-anchored point check.
//!
//! Layer `i` of a path holds the entities a witness may name at traversal
//! ordinal `i`. Discovery grows layers from both ends: forward from the
//! principal and backward from the scope, one traversal at a time, until the
//! two sides share a layer (the meet). Each growth step reads adjacency lists
//! under an edge budget that starts at one edge and doubles when neither side
//! fits, so the cheaper side wins within a factor of two. Liveness, predicates and field constraints are ignored
//! here, so every layer over-approximates the entities of the witnesses that
//! end at the scope. Entity anchors are exact and narrow a layer directly.
//!
//! Both sides record the edges they read, so the exact evaluation expands
//! only along recorded edges (a forward universal step reads its candidates'
//! predecessors live). That bounds a point check by
//! the cheaper end of the path, not by the principal's whole reach.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::super::relations::{self, RelationEdge};
use super::super::{admission, Context, ObservationResult, State};
use crate::authorization::dependency_collection::RelationalAuthorizationDependencySets;
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationPathPlan,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalMode,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};

/// First edge budget a growth step may spend before the other side is tried.
pub(super) const INITIAL_EDGE_BUDGET: usize = 1;

/// Edges one backward step read between layer `i` and candidate layer `i + 1`.
#[derive(Default)]
pub(super) struct RecordedStep {
    /// Source entity to its recorded `(target, relation)` edges.
    pub(super) outgoing: BTreeMap<EntityId, Vec<(EntityId, RelationId)>>,
    /// Target entity to every live `(source, relation)` edge into it. A
    /// single or universal step reads each candidate's whole inverse list.
    pub(super) incoming: BTreeMap<EntityId, Vec<(EntityId, RelationId)>>,
    /// A step answered by its maintained closure: source to every target the
    /// step reaches from it among the entities read, in the forward sense.
    pub(super) reached: BTreeMap<EntityId, BTreeSet<EntityId>>,
    pub(super) indexed: bool,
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

/// Candidate layers on both sides of the meet, with the recorded steps
/// between them.
pub(super) struct Candidates {
    /// Ordinal of the layer both sides reached.
    pub(super) meet: usize,
    /// Forward layers `0..meet`, indexed by ordinal.
    pub(super) forward: Vec<BTreeSet<EntityId>>,
    /// Steps `0..meet`, each holding every edge its forward growth read.
    pub(super) forward_steps: Vec<RecordedStep>,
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
    let mut forward = vec![anchored(path, 0, BTreeSet::from([principal]), state)?];
    let mut forward_steps = Vec::new();
    let mut forward_ordinal = 0;
    // Backward layers and steps are pushed from the scope towards the meet.
    let mut backward = vec![anchored(path, length, BTreeSet::from([scope]), state)?];
    let mut steps = Vec::new();
    loop {
        let backward_layer = backward.last().expect(
            /* Proof: `backward` starts with the scope layer and only grows. */
            "the scope layer is present",
        );
        let forward_layer = forward.last().expect(
            /* Proof: `forward` starts with the principal layer and only grows. */
            "the principal layer is present",
        );
        if forward_layer.is_empty() || backward_layer.is_empty() {
            return Ok(None);
        }
        let backward_ordinal = length - steps.len();
        if forward_ordinal == backward_ordinal {
            break;
        }
        // One step left between the sides: an indexed step may probe its
        // pairs between the two known layers instead of reading ranges.
        let adjacent = forward_ordinal + 1 == backward_ordinal;
        let (try_backward, try_forward, mut budget) = super::side_choice::sides(
            path.traversals()[backward_ordinal - 1].side(),
            path.traversals()[forward_ordinal].side(),
        );
        loop {
            let traversal = &path.traversals()[backward_ordinal - 1];
            let opposite = adjacent.then(|| forward.last()).flatten();
            if try_backward
                && let Some((layer, step)) = attempt(
                execution,
                context,
                traversal,
                Side::Backward,
                (backward_layer, opposite),
                budget,
                state,
            )? {
                let layer = anchored(path, backward_ordinal - 1, layer, state)?;
                backward.push(layer);
                steps.push(step);
                break;
            }
            let traversal = &path.traversals()[forward_ordinal];
            let current = forward.last().expect(
                /* Proof: `forward` starts with the principal layer and only grows. */
                "the principal layer is present",
            );
            let opposite = adjacent.then_some(backward_layer);
            if try_forward
                && let Some((layer, step)) = attempt(
                execution,
                context,
                traversal,
                Side::Forward,
                (current, opposite),
                budget,
                state,
            )? {
                let layer = anchored(path, forward_ordinal + 1, layer, state)?;
                forward.push(layer);
                forward_steps.push(step);
                forward_ordinal += 1;
                break;
            }
            budget = budget.saturating_mul(2);
        }
    }
    let mut layers: Vec<_> = backward.into_iter().rev().collect();
    let met = forward.pop().expect(
        /* Proof: `forward` starts with the principal layer and only grows. */
        "the principal layer is present",
    );
    admission::prepare(state.admission, layers[0].len() as u64, 0)?;
    layers[0].retain(|entity| met.contains(entity));
    if layers[0].is_empty() {
        return Ok(None);
    }
    admission::array::<A, BTreeSet<EntityId>>(state.admission, layers.len())?;
    steps.reverse();
    Ok(Some(Candidates {
        meet: forward_ordinal,
        forward,
        forward_steps,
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

/// The layer a growth step extends, and the other side's layer at the far
/// end of the step when only that step separates them.
type Layers<'l> = (&'l BTreeSet<EntityId>, Option<&'l BTreeSet<EntityId>>);

/// Which end of the path a growth step extends.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Side {
    Forward,
    Backward,
}

/// Grow one layer by one traversal, ignoring liveness, and record the edges
/// read on the way. Forward growth reaches every entity the traversal leads
/// to from `layer`; backward growth finds every entity that leads into it.
///
/// A transitive step searches breadth-first from all of `layer` at once, so
/// it expands every entity closer to `layer` than the depth bound and records
/// that entity's whole list: any path of bounded length between `layer` and
/// the new layer uses only recorded edges. A backward single or universal
/// step also keeps each candidate's complete predecessor list.
fn grow<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    side: Side,
    (layer, opposite): Layers<'_>,
    budget: &mut usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<(BTreeSet<EntityId>, RecordedStep)>, A> {
    if let RelationalAuthorizationTraversalMode::Transitive {
        include_self,
        max_depth,
    } = traversal.mode()
        && let Some(step) = super::super::indexed::IndexedStep::select(context, traversal)
    {
        let bounds = super::super::transitive::Bounds {
            include_self,
            max_depth,
            require_complete: false,
        };
        return super::indexed_growth::grow(
            execution,
            step,
            bounds,
            side == Side::Forward,
            (layer, opposite),
            budget,
            state,
        );
    }
    let read = match side {
        Side::Forward => traversal.clone(),
        Side::Backward => traversal.inverse(),
    };
    let mut grown = BTreeSet::new();
    let mut step = RecordedStep::default();
    let (include_self, max_depth, incoming) = match traversal.mode() {
        RelationalAuthorizationTraversalMode::Single
        | RelationalAuthorizationTraversalMode::All => (false, 1, side == Side::Backward),
        RelationalAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth,
        } => (include_self, max_depth, false),
    };
    // A single-hop read's cost is the degree the adjacency table keeps for
    // each list: decline before any read when it cannot fit the budget.
    if max_depth == 1
        && !super::side_choice::fits(execution, context, &read, layer, *budget, state)?
    {
        return Ok(None);
    }
    if include_self {
        for &entity in layer {
            insert(&mut grown, entity, state)?;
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
        let Some(edges) = edges(execution, context, current, &read, budget, state)? else {
            return Ok(None);
        };
        for edge in edges {
            let (source, target) = match side {
                Side::Forward => (current, edge.other),
                Side::Backward => (edge.other, current),
            };
            step.record(source, target, edge.relation, incoming, state)?;
            insert(&mut grown, edge.other, state)?;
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
    Ok(Some((grown, step)))
}

/// Run one budgeted growth attempt. An attempt that runs out of budget
/// leaves no dependency behind: its partial reads decide nothing, because
/// the decision is the same whichever side grows.
fn attempt<A: RelationalAuthorizationObservationAdmission>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &Context<'_, '_>,
    traversal: &RelationalAuthorizationTraversal,
    side: Side,
    layers: Layers<'_>,
    budget: usize,
    state: &mut State<'_, A>,
) -> ObservationResult<Option<(BTreeSet<EntityId>, RecordedStep)>, A> {
    let kept = std::mem::replace(
        &mut state.dependencies,
        RelationalAuthorizationDependencySets::empty(),
    );
    let mut remaining = budget;
    let grown = grow(
        execution,
        context,
        traversal,
        side,
        layers,
        &mut remaining,
        state,
    );
    let tried = std::mem::replace(&mut state.dependencies, kept);
    if matches!(grown, Ok(Some(_))) {
        admission::prepare(state.admission, tried.len() as u64, 0)?;
        state.dependencies.absorb(tried);
    }
    grown
}
