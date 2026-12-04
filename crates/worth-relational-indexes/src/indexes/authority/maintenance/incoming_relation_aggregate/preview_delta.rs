//! Reduce one target directly from the retained index and the candidate's changed sources.
use super::super::change_routing::ChangeRouting;
use super::*;
use crate::branch::indexes::data::{
    incoming_relation_aggregate::IncomingRelationAggregateIndex,
    join_leg_state::{JoinLegState, RelationMembershipCardinality},
};
use crate::contracts::identity::data::RelationId;
use std::collections::{BTreeMap, BTreeSet};
use worth_relational_branch::internal_port::branch::structural_state::StructuralStateView;

#[allow(clippy::too_many_arguments)]
pub(super) fn reduce(
    execution: &ExecutionRequest<'_, '_>,
    index: &IncomingRelationAggregateIndex,
    mut total: State,
    target: EntityId,
    contract: Contract<'_>,
    changes: &ChangeRouting,
    before: Option<&IndexRootView>,
    after: &StructuralStateView<'_>,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<State, Denial> {
    let edits = ChangedSources::collect(&index.outgoing, target, contract, changes, after, work)?;
    for (source, change) in edits.0 {
        let prior = prior_contribution(
            execution,
            &index.outgoing,
            before,
            source,
            target,
            contract.source_field,
            work,
        )?;
        let next = change.contribution(
            &index.outgoing,
            after,
            source,
            target,
            contract.source_field,
            work,
        )?;
        total = combine(total, prior, false)
            .and_then(|remaining| combine(remaining, next, true))
            .ok_or(Denial::PriorEntryMismatch)?;
    }
    Ok(total)
}

#[derive(Default)]
struct SourceEdit {
    removed: BTreeSet<RelationId>,
    target_removals: usize,
    additions: usize,
    target_additions: usize,
}

struct ChangedSources(BTreeMap<EntityId, SourceEdit>);

impl ChangedSources {
    fn collect(
        prior: &JoinLegState,
        target: EntityId,
        contract: Contract<'_>,
        changes: &ChangeRouting,
        after: &StructuralStateView<'_>,
        work: &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<Self, Denial> {
        let mut result = Self(BTreeMap::new());
        for change in changes.entity_changes() {
            result.entry(change.id, work)?;
        }
        for relation in changes.relations(contract.relation_kind, work)? {
            work.read()?;
            let old = prior.coordinate(relation.id);
            let new = after
                .relation_metadata(relation.id)
                .filter(|edge| edge.kind_id == contract.relation_kind)
                .map(|edge| (edge.source, edge.target));
            if old == new {
                continue;
            }
            if let Some((source, destination)) = old {
                let change = result.entry(source, work)?;
                work.ordered::<RelationId, ()>(change.removed.len(), 1, 0)?;
                if change.removed.insert(relation.id) {
                    change.target_removals += usize::from(destination == target);
                }
            }
            if let Some((source, destination)) = new {
                let change = result.entry(source, work)?;
                change.additions += 1;
                change.target_additions += usize::from(destination == target);
            }
        }
        Ok(result)
    }

    fn entry(
        &mut self,
        source: EntityId,
        work: &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<&mut SourceEdit, Denial> {
        work.ordered::<EntityId, SourceEdit>(self.0.len(), 1, 0)?;
        Ok(self.0.entry(source).or_default())
    }
}

impl SourceEdit {
    fn contribution(
        &self,
        index: &JoinLegState,
        after: &StructuralStateView<'_>,
        source: EntityId,
        target: EntityId,
        field: &AspectFieldLocator,
        work: &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<State, Denial> {
        let count = index
            .count_between(source, target)
            .checked_sub(self.target_removals)
            .and_then(|remaining| remaining.checked_add(self.target_additions))
            .ok_or(Denial::PriorEntryMismatch)?;
        if count == 0 {
            return Ok(State::default());
        }
        if count > 1 || self.additions > 1 {
            return Ok(ambiguous(count));
        }
        // Two survivors suffice. Every non-survivor visited is a touched edge.
        let mut outgoing = self.additions;
        for (relation, _) in index.outgoing_edges(source) {
            work.charge(1)?;
            if !self.removed.contains(&relation) {
                outgoing += 1;
                if outgoing > 1 {
                    return Ok(ambiguous(count));
                }
            }
        }
        work.read()?;
        Ok(signed_contribution(
            after
                .entity_aspect_state(source)
                .and_then(|state| authoritative_state_query_locus_value(Some(state), field)),
        ))
    }
}

fn prior_contribution(
    execution: &ExecutionRequest<'_, '_>,
    index: &JoinLegState,
    before: Option<&IndexRootView>,
    source: EntityId,
    target: EntityId,
    field: &AspectFieldLocator,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<State, Denial> {
    let count = index.count_between(source, target);
    if count == 0 {
        return Ok(State::default());
    }
    work.read()?;
    match index.cardinality(source) {
        RelationMembershipCardinality::One(..) => {
            let before = before.ok_or(Denial::PriorEntryMismatch)?;
            let kind =
                super::super::record_metadata::entity_kind(execution, Some(before), source, work)?
                    .ok_or(Denial::PriorEntryMismatch)?;
            source_value(execution, before, source, kind, field, work)
        }
        RelationMembershipCardinality::Multiple => Ok(ambiguous(count)),
        RelationMembershipCardinality::Empty => Err(Denial::PriorEntryMismatch),
    }
}

fn ambiguous(count: usize) -> State {
    State {
        ambiguous: count as u64,
        ..State::default()
    }
}
