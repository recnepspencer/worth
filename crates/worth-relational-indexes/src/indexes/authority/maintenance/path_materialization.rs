//! Maintain one materialized authorization path from a commit's relation and
//! entity changes, in the same publication as the edges.
//!
//! Every relation of a step's kind fills product slots (`PathEdgeKey`): the
//! relation is re-read at the new root, oriented by each step that reads its
//! kind, and joins its endpoints' layers iff it is live and both endpoints
//! are live entities of the step's kinds. An inclusive closure step adds one
//! identity edge per live entity of its kind. The commit's product-edge moves
//! are applied as one closure edit (`ReachabilityGraph::apply_relations`):
//! deletions first, then insertions, then the declared pair ceiling judged
//! on the final closure: past it, the materialization goes over budget (its
//! paths are then evaluated without it) instead of refusing the commit.
use super::{
    change_routing::ChangeRouting, record_metadata, root_view::IndexRootView, work::MaintenanceWork,
};
use crate::branch::indexes::data::path_materialization::{
    PathEdgeKey, PathMaterializationGraph, PathMaterializationIndex, PathVertex,
};
use crate::branch::indexes::data::relation_reachability::{
    closure::{ClosureWork, RelationMove},
    ReachabilityCapacity, ReachabilityDirection, ReachabilityEdges,
};
use crate::contracts::identity::data::{EntityId, RelationId};
use crate::contracts::indexes::data::definition::{DerivedIndexId, DerivedIndexKind};
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind as Denial;
use crate::contracts::indexes::data::path_materialization::{
    AuthorizationPathMaterializationDefinition as Definition, MaterializedStepDirection,
    MaterializedStepMode,
};
use std::collections::BTreeSet;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch;

type Move = RelationMove<PathEdgeKey, PathVertex>;

#[derive(Clone, Copy)]
pub(super) struct Contract<'d> {
    index: DerivedIndexId,
    path: &'d Definition,
}

impl<'d> Contract<'d> {
    pub(super) fn from_kind(index: DerivedIndexId, kind: &'d DerivedIndexKind) -> Option<Self> {
        let DerivedIndexKind::AuthorizationPathMaterialization(path) = kind else {
            return None;
        };
        Some(Self { index, path })
    }

    fn steps(self) -> u16 {
        u16::try_from(self.path.steps.len()).unwrap_or(u16::MAX)
    }

    fn capacity(self) -> ReachabilityCapacity {
        ReachabilityCapacity {
            maximum_depth: u32::MAX,
            maximum_pairs: self.path.max_pairs,
        }
    }
}

pub(super) fn empty(
    path: &Definition,
    work: &mut MaintenanceWork,
) -> Result<PathMaterializationIndex, Denial> {
    work.prepare(4, std::mem::size_of::<PathMaterializationIndex>() as u64)?;
    let steps = u16::try_from(path.steps.len()).map_err(|_| Denial::WorkBudgetExceeded)?;
    Ok(PathMaterializationIndex::new(steps))
}

/// Apply one commit's changes. Returns whether the generation changed.
pub(super) fn refresh(
    execution: &ExecutionRequest<'_, '_>,
    index: &mut PathMaterializationIndex,
    contract: Contract<'_>,
    changes: &ChangeRouting,
    after: &IndexRootView,
    mut rows: Option<&mut Vec<RelationalDescriptiveTouch>>,
    work: &mut MaintenanceWork,
) -> Result<bool, Denial> {
    let mut relations = BTreeSet::new();
    for kind in contract.path.relation_kinds() {
        for relation in changes.relations(kind, work)? {
            work.ordered::<RelationId, ()>(relations.len(), 1, 0)?;
            relations.insert(relation.id);
        }
    }
    let mut entities = BTreeSet::new();
    for kind in contract.path.entity_kinds() {
        for entity in changes.entities(kind, work)? {
            work.ordered::<EntityId, ()>(entities.len(), 1, 0)?;
            entities.insert(entity.id);
            // A stage entity that stops being live takes every product edge
            // it carries with it, edited in this commit or not.
            if entity.old.is_some() && entity.new.is_none() {
                for relation in incident_relations(index.graph().edges(), entity.id, contract) {
                    work.ordered::<RelationId, ()>(relations.len(), 1, 0)?;
                    relations.insert(relation);
                }
            }
        }
    }
    let mut moves = Vec::new();
    for relation in relations {
        relation_moves(execution, after, relation, contract, &mut moves, work)?;
    }
    for entity in entities {
        identity_moves(execution, after, entity, contract, &mut moves, work)?;
    }
    apply(index, &moves, contract, rows.as_deref_mut(), work)
}

/// Build the materialization of every live relation and entity at `view`.
pub(super) fn rebuild(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    relations: &BTreeSet<RelationId>,
    entities: &BTreeSet<EntityId>,
    contract: Contract<'_>,
    work: &mut MaintenanceWork,
) -> Result<PathMaterializationIndex, Denial> {
    let mut moves = Vec::new();
    for relation in relations {
        relation_moves(execution, view, *relation, contract, &mut moves, work)?;
    }
    for entity in entities {
        identity_moves(execution, view, *entity, contract, &mut moves, work)?;
    }
    let mut edges = ReachabilityEdges::default();
    for (key, coordinate) in moves {
        if coordinate.is_some() {
            work.lookup(edges.relation_count(), 1)?;
            work.prepare(3, 3 * std::mem::size_of::<(PathEdgeKey, PathVertex, PathVertex)>() as u64)?;
            edges.set(key, coordinate);
        }
    }
    let mut meter = |charge: ClosureWork<PathVertex>| super::relation_reachability::charge_closure_work(work, charge.steps, charge.pair_edits);
    PathMaterializationGraph::from_edges(edges, contract.capacity(), &mut meter)
        .map(|graph| PathMaterializationIndex::from_graph(graph, contract.steps()))
}

fn apply(
    index: &mut PathMaterializationIndex,
    moves: &[Move],
    contract: Contract<'_>,
    mut rows: Option<&mut Vec<RelationalDescriptiveTouch>>,
    work: &mut MaintenanceWork,
) -> Result<bool, Denial> {
    let last = index.last_layer();
    let mut meter = |charge: ClosureWork<PathVertex>| {
        super::relation_reachability::charge_closure_work(work, charge.steps, charge.pair_edits)?;
        // Reads name a principal's whole row or a scope's whole row; touch
        // the rows an edited pair belongs to.
        if let (Some(rows), Some((from, to))) = (rows.as_deref_mut(), charge.edited) {
            let touched = [
                (from.layer == 0).then_some((from.entity, ReachabilityDirection::Descendants)),
                (to.layer == last).then_some((to.entity, ReachabilityDirection::Ancestors)),
            ];
            for (root, direction) in touched.into_iter().flatten() {
                work.grow_vec(rows)?;
                rows.push(RelationalDescriptiveTouch::ReachabilityRow {
                    index: contract.index,
                    root,
                    direction,
                });
            }
        }
        Ok(())
    };
    index
        .graph_mut()
        .apply_relations(moves, contract.capacity(), &mut meter, None)
}

/// Every product slot of `relation`, with its coordinate at `view`.
fn relation_moves(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    relation: RelationId,
    contract: Contract<'_>,
    moves: &mut Vec<Move>,
    work: &mut MaintenanceWork,
) -> Result<(), Denial> {
    let edge = record_metadata::relation(execution, Some(view), relation, work)?
        .filter(|edge| edge.live);
    for (step_ordinal, step) in contract.path.steps.iter().enumerate() {
        let step_ordinal = u16::try_from(step_ordinal).map_err(|_| Denial::WorkBudgetExceeded)?;
        let mut oriented = None;
        if let Some(edge) = edge.filter(|edge| edge.kind == step.relation_kind) {
            let (x, y) = match step.direction {
                MaterializedStepDirection::Forward => (edge.source, edge.target),
                MaterializedStepDirection::Reverse => (edge.target, edge.source),
            };
            let from = record_metadata::entity_kind(execution, Some(view), x, work)?;
            let to = record_metadata::entity_kind(execution, Some(view), y, work)?;
            if from == Some(step.from_kind) && to == Some(step.to_kind) {
                oriented = Some((x, y));
            }
        }
        let departure = PathMaterializationIndex::departure(step_ordinal);
        let arrival = PathMaterializationIndex::departure(step_ordinal.saturating_add(1));
        let interior = PathMaterializationIndex::interior(step_ordinal);
        let slots: &[(u16, u16)] = match step.mode {
            MaterializedStepMode::Single => &[(departure, arrival)],
            MaterializedStepMode::Closure { .. } => &[
                (departure, arrival),
                (departure, interior),
                (interior, interior),
                (interior, arrival),
            ],
        };
        for (offset, (near, far)) in slots.iter().enumerate() {
            let slot = u32::from(step_ordinal) * 4 + offset as u32;
            let coordinate = oriented.map(|(x, y)| {
                (
                    PathVertex { layer: *near, entity: x },
                    PathVertex { layer: *far, entity: y },
                )
            });
            work.grow_vec(moves)?;
            moves.push((PathEdgeKey::Relation { relation, slot }, coordinate));
        }
    }
    Ok(())
}

/// The identity edge of every inclusive closure step over `entity`'s kind.
fn identity_moves(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    entity: EntityId,
    contract: Contract<'_>,
    moves: &mut Vec<Move>,
    work: &mut MaintenanceWork,
) -> Result<(), Denial> {
    let kind = record_metadata::entity_kind(execution, Some(view), entity, work)?;
    for (step_ordinal, step) in contract.path.steps.iter().enumerate() {
        if step.mode != (MaterializedStepMode::Closure { include_self: true }) {
            continue;
        }
        let step_ordinal = u16::try_from(step_ordinal).map_err(|_| Denial::WorkBudgetExceeded)?;
        let coordinate = (kind == Some(step.from_kind)).then(|| {
            (
                PathVertex {
                    layer: PathMaterializationIndex::departure(step_ordinal),
                    entity,
                },
                PathVertex {
                    layer: PathMaterializationIndex::departure(step_ordinal.saturating_add(1)),
                    entity,
                },
            )
        });
        work.grow_vec(moves)?;
        moves.push((PathEdgeKey::Identity { entity, step: step_ordinal }, coordinate));
    }
    Ok(())
}

/// Every relation with a product edge at any layer of `entity`.
fn incident_relations(
    edges: &ReachabilityEdges<PathEdgeKey, PathVertex>,
    entity: EntityId,
    contract: Contract<'_>,
) -> Vec<RelationId> {
    let mut relations: Vec<RelationId> = (0..=PathMaterializationIndex::departure(contract.steps()))
        .flat_map(|layer| edges.incident_relations(PathVertex { layer, entity }))
        .filter_map(|key| match key {
            PathEdgeKey::Relation { relation, .. } => Some(relation),
            PathEdgeKey::Identity { .. } => None,
        })
        .collect();
    relations.sort_unstable();
    relations.dedup();
    relations
}
