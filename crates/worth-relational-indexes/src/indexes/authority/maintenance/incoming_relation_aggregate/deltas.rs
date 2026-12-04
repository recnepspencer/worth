//! Maintain strict outgoing membership and replace only affected contributions.
use super::super::{change_routing::ChangeRouting, join::prepare_leg_edit, record_metadata};
use super::*;
use crate::branch::indexes::data::incoming_relation_aggregate::IncomingRelationAggregateIndex as Index;
use crate::branch::indexes::data::join_leg_state::{
    JoinLegState, RelationMembershipCardinality as Cardinality,
};
use crate::contracts::identity::data::RelationId;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use std::collections::{BTreeMap, BTreeSet};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch;

type SourceEdges = BTreeMap<EntityId, BTreeSet<RelationId>>;
type Coordinate = (EntityId, EntityId);
type Postings<'a> = (DerivedIndexId, &'a mut Vec<RelationalDescriptiveTouch>);

pub(in super::super) fn refresh(
    execution: &ExecutionRequest<'_, '_>,
    index: &mut Index,
    contract: Contract<'_>,
    changes: &ChangeRouting,
    (before, after): (Option<&IndexRootView>, &IndexRootView),
    postings: Option<Postings<'_>>,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<bool, Denial> {
    let mut sources = SourceEdges::new();
    for entity in changes.entity_changes() {
        if entity.old != entity.new || contract.op == Op::SumI64 {
            work.ordered::<EntityId, BTreeSet<RelationId>>(sources.len(), 1, 0)?;
            sources.entry(entity.id).or_default();
        }
    }
    let previous = index.outgoing.clone();
    let mut membership_changed = false;
    for relation in changes.relations(contract.relation_kind, work)? {
        work.lookup(previous.relation_count(), 1)?;
        let prior = previous.coordinate(relation.id);
        let next = live_coordinate(execution, after, relation.id, contract, work)?;
        if prior != next {
            membership_changed = true;
            for (source, _) in prior.into_iter().chain(next) {
                add_changed_edge(&mut sources, source, relation.id, work)?;
            }
            prepare_leg_edit(&index.outgoing, work)?;
            index.outgoing.set(relation.id, next);
        }
    }
    let roots = (
        before.map(|view| (view, &previous)),
        (after, &index.outgoing),
    );
    apply_sources(
        execution,
        &mut index.totals,
        contract,
        sources,
        roots,
        postings,
        work,
    )
    .map(|totals_changed| membership_changed || totals_changed)
}

pub(in super::super) fn rebuild(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    relations: &BTreeSet<RelationId>,
    contract: Contract<'_>,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<Index, Denial> {
    let mut sources = SourceEdges::new();
    let mut index = super::empty(work)?;
    for relation in relations {
        if let Some(coordinate) = live_coordinate(execution, view, *relation, contract, work)? {
            add_changed_edge(&mut sources, coordinate.0, *relation, work)?;
            prepare_leg_edit(&index.outgoing, work)?;
            index.outgoing.set(*relation, Some(coordinate));
        }
    }
    let roots = (None, (view, &index.outgoing));
    apply_sources(
        execution,
        &mut index.totals,
        contract,
        sources,
        roots,
        None,
        work,
    )?;
    Ok(index)
}

fn live_coordinate(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    id: RelationId,
    contract: Contract<'_>,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<Option<Coordinate>, Denial> {
    Ok(record_metadata::relation(execution, Some(view), id, work)?
        .filter(|edge| edge.live && edge.kind == contract.relation_kind)
        .map(|edge| (edge.source, edge.target)))
}

fn add_changed_edge(
    sources: &mut SourceEdges,
    source: EntityId,
    relation: RelationId,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<(), Denial> {
    work.ordered::<EntityId, BTreeSet<RelationId>>(sources.len(), 1, 0)?;
    let edges = sources.entry(source).or_default();
    work.ordered::<RelationId, ()>(edges.len(), 1, 0)?;
    edges.insert(relation);
    Ok(())
}

type SourceBasis<'a> = (&'a IndexRootView, &'a JoinLegState);

fn apply_sources(
    execution: &ExecutionRequest<'_, '_>,
    entries: &mut Entries,
    contract: Contract<'_>,
    sources: SourceEdges,
    (before, after): (Option<SourceBasis<'_>>, SourceBasis<'_>),
    mut postings: Option<Postings<'_>>,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<bool, Denial> {
    let mut allocation = MapAllocation::default();
    let mut changed = false;
    for (source, mut edges) in sources {
        let old = SourceProjection::read(execution, before, source, contract, work)?;
        let new = SourceProjection::read(execution, Some(after), source, contract, work)?;
        // If exclusivity changes, the only unchanged edge whose contribution
        // can change is the sole edge of the exclusive side. Ambiguous-to-
        // ambiguous field updates leave every unchanged edge's refusal intact.
        for only in old.exclusive_edge().into_iter().chain(new.exclusive_edge()) {
            work.ordered::<RelationId, ()>(edges.len(), 1, 0)?;
            edges.insert(only);
        }
        for relation in edges {
            let previous = old.row(execution, relation, contract, work)?;
            let next = new.row(execution, relation, contract, work)?;
            if previous == next {
                continue;
            }
            changed = true;
            if let Some((index, touches)) = postings.as_mut() {
                for target in changed_targets(previous, next) {
                    work.grow_vec(touches)?;
                    touches.push(RelationalDescriptiveTouch::AggregateTarget {
                        index: *index,
                        target,
                    });
                }
            }
            if let Some((target, contribution)) = previous {
                edit(entries, target, contribution, false, &mut allocation, work)?;
            }
            if let Some((target, contribution)) = next {
                edit(entries, target, contribution, true, &mut allocation, work)?;
            }
        }
    }
    Ok(changed)
}

fn changed_targets(
    before: Option<(EntityId, State)>,
    after: Option<(EntityId, State)>,
) -> impl Iterator<Item = EntityId> {
    let before = before.map(|(target, _)| target);
    let after = after
        .map(|(target, _)| target)
        .filter(|target| Some(*target) != before);
    before.into_iter().chain(after)
}

enum SourceProjection<'a> {
    Absent,
    Exclusive {
        relation: RelationId,
        target: EntityId,
        contribution: State,
    },
    Ambiguous {
        basis: SourceBasis<'a>,
        source: EntityId,
    },
}

impl<'a> SourceProjection<'a> {
    fn read(
        execution: &ExecutionRequest<'_, '_>,
        basis: Option<SourceBasis<'a>>,
        source: EntityId,
        contract: Contract<'_>,
        work: &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<Self, Denial> {
        let Some((view, outgoing)) = basis else {
            return Ok(Self::Absent);
        };
        work.lookup(outgoing.relation_count(), 1)?;
        let (relation, target) = match outgoing.cardinality(source) {
            Cardinality::Empty => return Ok(Self::Absent),
            Cardinality::Multiple => {
                return Ok(Self::Ambiguous {
                    basis: (view, outgoing),
                    source,
                })
            }
            Cardinality::One(relation, target) => (relation, target),
        };
        if !qualifies_target(execution, view, target, contract, work)? {
            return Ok(Self::Absent);
        }
        let contribution = match contract.op {
            Op::Count => State {
                sources: 1,
                ..State::default()
            },
            Op::SumI64 => {
                let kind = record_metadata::entity_kind(execution, Some(view), source, work)?
                    .ok_or(Denial::PriorEntryMismatch)?;
                source_value(execution, view, source, kind, contract.source_field, work)?
            }
        };
        Ok(Self::Exclusive {
            relation,
            target,
            contribution,
        })
    }

    fn exclusive_edge(&self) -> Option<RelationId> {
        match self {
            Self::Exclusive { relation, .. } => Some(*relation),
            _ => None,
        }
    }

    fn row(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        id: RelationId,
        contract: Contract<'_>,
        work: &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<Option<(EntityId, State)>, Denial> {
        match self {
            Self::Absent => Ok(None),
            Self::Exclusive {
                relation,
                target,
                contribution,
            } => Ok((*relation == id).then_some((*target, *contribution))),
            Self::Ambiguous {
                basis: (view, outgoing),
                source,
            } => {
                work.lookup(outgoing.relation_count(), 1)?;
                if let Some((from, target)) = outgoing.coordinate(id)
                    && from == *source
                    && qualifies_target(execution, view, target, contract, work)?
                {
                    return Ok(Some((
                        target,
                        State {
                            ambiguous: 1,
                            ..State::default()
                        },
                    )));
                }
                Ok(None)
            }
        }
    }
}

fn qualifies_target(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    target: EntityId,
    contract: Contract<'_>,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<bool, Denial> {
    Ok(
        record_metadata::entity_kind(execution, Some(view), target, work)?
            == Some(contract.target_kind),
    )
}
