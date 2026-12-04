//! Maintain one declared reachability closure from a commit's relation and
//! endpoint changes, in the same publication as the edges.
//!
//! Only relations of the declared kind and lifecycle changes of the declared
//! entity kind reach this maintainer (installed routing). Each changed
//! relation is re-read at the new root: it is a closure edge iff it is live
//! and both endpoints are live entities of the declared kind. The closure
//! kernel then applies the commit as one edit, every deletion before any
//! insertion, and judges the declared capacity on the final closure
//! (`RelationReachabilityIndex::apply_relations`), so whether a commit fits
//! depends only on the graph it leaves, not on the order of its edits.
//! A refused capacity check refuses the publication, which discards every
//! prepared generation with it.
use super::{
    change_routing::ChangeRouting, record_metadata, root_view::IndexRootView, work::MaintenanceWork,
};
use crate::branch::indexes::data::relation_reachability::{
    closure::{ClosureWork, RelationMove},
    ReachabilityCapacity, ReachabilityClosureStop, ReachabilityDirection, ReachabilityEdges,
    RelationReachabilityIndex,
};
use crate::contracts::identity::data::{EntityId, KindId, RelationId};
use crate::contracts::indexes::data::definition::{DerivedIndexId, DerivedIndexKind};
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceDenialKind as Denial, ReachabilityCapacityLimit,
};
use std::collections::BTreeSet;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch;

#[derive(Clone, Copy)]
pub(super) struct Contract {
    index: DerivedIndexId,
    relation_kind: KindId,
    entity_kind: KindId,
    capacity: ReachabilityCapacity,
}

impl Contract {
    pub(super) fn from_kind(index: DerivedIndexId, kind: &DerivedIndexKind) -> Option<Self> {
        let DerivedIndexKind::RelationReachability {
            relation_kind,
            entity_kind,
            max_depth,
            max_pairs,
        } = kind
        else {
            return None;
        };
        Some(Self {
            index,
            relation_kind: *relation_kind,
            entity_kind: *entity_kind,
            capacity: ReachabilityCapacity {
                maximum_depth: *max_depth,
                maximum_pairs: *max_pairs,
            },
        })
    }
}

pub(super) fn empty(work: &mut MaintenanceWork) -> Result<RelationReachabilityIndex, Denial> {
    work.prepare(4, std::mem::size_of::<RelationReachabilityIndex>() as u64)?;
    Ok(RelationReachabilityIndex::default())
}

/// Apply one commit's changes. Returns whether the generation changed.
/// `rows` receives one touch per changed closure range, so a read that
/// depended on a range learns the commit moved it.
pub(super) fn refresh(
    execution: &ExecutionRequest<'_, '_>,
    index: &mut RelationReachabilityIndex,
    contract: Contract,
    changes: &ChangeRouting,
    after: &IndexRootView,
    mut rows: Option<&mut Vec<RelationalDescriptiveTouch>>,
    work: &mut MaintenanceWork,
) -> Result<bool, Denial> {
    let mut relations = BTreeSet::new();
    for relation in changes.relations(contract.relation_kind, work)? {
        work.ordered::<RelationId, ()>(relations.len(), 1, 0)?;
        relations.insert(relation.id);
    }
    // An endpoint that stops being live takes every closure edge it carries
    // with it, whether or not its relations were edited in this commit.
    for entity in changes.entities(contract.entity_kind, work)? {
        if entity.old.is_some() && entity.new.is_none() {
            work.lookup(index.edges().relation_count(), 1)?;
            for relation in index.edges().incident_relations(entity.id) {
                work.ordered::<RelationId, ()>(relations.len(), 1, 0)?;
                relations.insert(relation);
            }
        }
    }
    let mut moves = Vec::new();
    for relation in relations {
        let coordinate = closure_edge(execution, after, relation, contract, work)?;
        work.lookup(index.edges().relation_count(), 1)?;
        work.grow_vec(&mut moves)?;
        moves.push((relation, coordinate));
    }
    apply(index, &moves, contract, rows.as_deref_mut(), work)
}

/// Build the closure of every live relation in `relations` at `view`.
pub(super) fn rebuild(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    relations: &BTreeSet<RelationId>,
    contract: Contract,
    work: &mut MaintenanceWork,
) -> Result<RelationReachabilityIndex, Denial> {
    let mut edges = ReachabilityEdges::default();
    for relation in relations {
        if let Some(coordinate) = closure_edge(execution, view, *relation, contract, work)? {
            work.lookup(edges.relation_count(), 1)?;
            work.prepare(
                3,
                3 * std::mem::size_of::<(RelationId, EntityId, EntityId)>() as u64,
            )?;
            edges.set(*relation, Some(coordinate));
        }
    }
    let mut meter = |charge: ClosureWork| charge_closure(work, charge);
    RelationReachabilityIndex::from_edges(edges, contract.capacity, &mut meter)
        .map_err(|stop| refusal(contract, stop))
}

/// Apply the commit's moves as one closure edit: deletions, insertions,
/// then the capacity judged on the final closure.
fn apply(
    index: &mut RelationReachabilityIndex,
    moves: &[RelationMove],
    contract: Contract,
    mut rows: Option<&mut Vec<RelationalDescriptiveTouch>>,
    work: &mut MaintenanceWork,
) -> Result<bool, Denial> {
    let mut meter = |charge: ClosureWork| {
        charge_closure(work, charge)?;
        if let (Some(rows), Some((from, to))) = (rows.as_deref_mut(), charge.edited) {
            for (root, direction) in [
                (from, ReachabilityDirection::Descendants),
                (to, ReachabilityDirection::Ancestors),
            ] {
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
        .apply_relations(moves, contract.capacity, &mut meter, None)
        .map_err(|stop| refusal(contract, stop))
}

/// The relation's closure edge at `view`: live, of the declared kind, with
/// both endpoints live entities of the declared kind.
fn closure_edge(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    relation: RelationId,
    contract: Contract,
    work: &mut MaintenanceWork,
) -> Result<Option<(EntityId, EntityId)>, Denial> {
    let Some(edge) = record_metadata::relation(execution, Some(view), relation, work)?
        .filter(|edge| edge.live && edge.kind == contract.relation_kind)
    else {
        return Ok(None);
    };
    for endpoint in [edge.source, edge.target] {
        if record_metadata::entity_kind(execution, Some(view), endpoint, work)?
            != Some(contract.entity_kind)
        {
            return Ok(None);
        }
    }
    Ok(Some((edge.source, edge.target)))
}

/// Closure steps are adjacency work. Each pair edit writes one entry in each
/// order; its persistent path copies are reserved as handle-copy units, as
/// the other maintained kinds reserve theirs.
fn charge_closure(work: &mut MaintenanceWork, charge: ClosureWork) -> Result<(), Denial> {
    let steps = usize::try_from(charge.steps).map_err(|_| Denial::WorkBudgetExceeded)?;
    work.charge(steps)?;
    work.note_adjacency_work_units(steps);
    if charge.pair_edits != 0 {
        let edits = usize::try_from(charge.pair_edits).map_err(|_| Denial::WorkBudgetExceeded)?;
        let entry = std::mem::size_of::<(EntityId, u32)>() + 2 * std::mem::size_of::<usize>();
        let bytes = (entry as u64)
            .checked_mul(charge.pair_edits)
            .and_then(|bytes| bytes.checked_mul(2))
            .ok_or(Denial::WorkBudgetExceeded)?;
        work.prepare(charge.pair_edits.saturating_mul(2), bytes)?;
        work.note_entry_edits(edits);
        work.note_path_copy_units_reserved(edits.saturating_mul(2));
    }
    Ok(())
}

fn refusal(contract: Contract, stop: ReachabilityClosureStop<Denial>) -> Denial {
    match stop {
        ReachabilityClosureStop::Metered(denial) => denial,
        ReachabilityClosureStop::DepthExceeded { maximum_depth } => {
            Denial::ReachabilityCapacityExceeded {
                index: contract.index,
                limit: ReachabilityCapacityLimit::Depth {
                    maximum: maximum_depth,
                },
            }
        }
        ReachabilityClosureStop::PairsExceeded { maximum_pairs } => {
            Denial::ReachabilityCapacityExceeded {
                index: contract.index,
                limit: ReachabilityCapacityLimit::Pairs {
                    maximum: maximum_pairs,
                },
            }
        }
    }
}
