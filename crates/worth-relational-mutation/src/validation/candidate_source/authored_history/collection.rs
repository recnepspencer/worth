//! Authored lifecycle/field commands and actual physical incidence, including no-ops.
use super::{admission, AuthoredSourceIncidence, AuthoredSourceRecordUse as Use};
use crate::authority::mutation::MutationEffect;
use crate::authority::mutation::{AdjacencyDelta, AdjacencyDeltaKind};
use crate::contracts::derived_relation::read_denial::DerivedRelationReadDenial;
use crate::contracts::history::data::canonical_record_allocation::CanonicalRecordAllocation;
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::RelationId;
use crate::contracts::transactions::data::intents::mutation_intent::{
    EntityMutationIntent as Entity, MutationIntent, RelationMutationIntent as Relation,
};
use crate::contracts::transactions::data::outcomes::plan_artifacts::MergedCommitPlan;
use crate::contracts::transactions::data::primitives::RecordRef;
use crate::contracts::validation::candidate_source::denial::ManagedIndexSourcePreparationDenial as Denial;
use crate::validation::custom_rule::CustomPreparationBudget;
use crate::validation::engine::state_view::InvariantStateView;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};

pub mod allocations;
pub mod incidence;
pub mod physical;

pub(super) struct AuthoredSourceInputs {
    pub(super) records: ExecutionOrderedMap<RecordRef, Use>,
    pub(super) incidence: ExecutionOrderedMap<RelationId, AuthoredSourceIncidence>,
}
impl AuthoredSourceInputs {
    pub(super) fn collect(
        execution: ExecutionRequest<'_, '_>,
        budget: &CustomPreparationBudget,
        allocations: &[CanonicalRecordAllocation],
        effect: &MutationEffect,
        plan: &MergedCommitPlan,
        before: &InvariantStateView<'_>,
        after: &InvariantStateView<'_>,
    ) -> Result<Option<Self>, Denial> {
        let mut result = Self::allocations(execution, budget, allocations, before, after)?;
        for intent in &plan.merged_intents {
            admission::work(budget, 1)?;
            match intent {
                MutationIntent::Entity(Entity::UpdateFields(value)) => {
                    if !value.fields.field_sets.is_empty() {
                        result.record(
                            execution,
                            budget,
                            &RecordRef::Entity(value.entity_id),
                            Use::FIELDS,
                        )?;
                    }
                }
                MutationIntent::Entity(Entity::ApplyAspectPatch(value)) => {
                    if !value.aspect_patch.operations().is_empty() {
                        result.record(
                            execution,
                            budget,
                            &RecordRef::Entity(value.entity_id),
                            Use::FIELDS,
                        )?;
                    }
                }
                MutationIntent::Entity(Entity::Replace(value)) => result.record(
                    execution,
                    budget,
                    &RecordRef::Entity(value.entity_id),
                    Use::LIFECYCLE,
                )?,
                MutationIntent::Entity(Entity::Delete(value)) => result.record(
                    execution,
                    budget,
                    &RecordRef::Entity(value.entity_id),
                    Use::LIFECYCLE,
                )?,
                MutationIntent::Relation(Relation::UpdateEndpoints(value)) => {
                    result.relation(execution, budget, value.relation_id, before, after)?
                }
                MutationIntent::Relation(Relation::Delete(value)) => {
                    result.relation(execution, budget, value.relation_id, before, after)?
                }
                // No first-slice materialization/history correspondence is claimed.
                MutationIntent::Materialization(_) => return Ok(None),
                MutationIntent::Create(_)
                | MutationIntent::Entity(_)
                | MutationIntent::Relation(_) => {}
            }
        }
        if !result.physical(execution, budget, effect, before, after)? {
            return Ok(None);
        }
        Ok(Some(result))
    }
    fn record(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        budget: &CustomPreparationBudget,
        record: &RecordRef,
        usage: Use,
    ) -> Result<(), Denial> {
        admission::ordered(budget, self.records.len(), size_of::<RecordRef>())?;
        let previous = self.records.get(record).copied();
        let usage = previous.unwrap_or_default().union(usage);
        if previous == Some(usage) {
            return admission::work(budget, 0);
        }
        admission::ordered(budget, self.records.len(), size_of::<RecordRef>())?;
        self.records
            .insert_cloned_native_for_request(record, &usage, execution)
            .map_err(admission::map)
    }
    fn relation(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        budget: &CustomPreparationBudget,
        id: RelationId,
        before: &InvariantStateView<'_>,
        after: &InvariantStateView<'_>,
    ) -> Result<(), Denial> {
        admission::ordered(budget, self.incidence.len(), size_of::<RelationId>())?;
        if self.incidence.contains_key(&id) {
            return Ok(());
        }
        let incidence = incidence::observe(id, before, after, budget)?;
        admission::ordered(
            budget,
            self.incidence.len(),
            size_of::<AuthoredSourceIncidence>(),
        )?;
        self.incidence
            .insert_cloned_native_for_request(&id, &incidence, execution)
            .map_err(admission::map)
    }
    pub(super) fn deltas(
        &self,
        budget: &CustomPreparationBudget,
    ) -> Result<Vec<AdjacencyDelta>, Denial> {
        let count = self.incidence.len().checked_mul(2).ok_or_else(|| {
            admission::storage(
                crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::ChargedBytesOverflow,
            )
        })?;
        // Scratch-only authored incidence interpreted by the existing pullback;
        // these are never installed into MutationEffect or canonical semantics.
        if !budget.try_plan_item(
            (count as u64)
                .checked_mul(size_of::<AdjacencyDelta>() as u64)
                .ok_or_else(|| {
                    admission::storage(
                        crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::ChargedBytesOverflow,
                    )
                })?,
        ) {
            return Err(DerivedRelationReadDenial::Definition(
                crate::contracts::derived_relation::definition::DerivedRelationDenial::WorkBudgetExceeded,
            )
            .into());
        }
        let mut deltas = Vec::new();
        deltas.try_reserve_exact(count).map_err(|_| {
            admission::storage(
                crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::AllocationFailed,
            )
        })?;
        for (_, value) in self.incidence.iter() {
            admission::work(budget, 2)?;
            if let Some((source, target)) = value.before {
                deltas.push(AdjacencyDelta {
                    relation_id: value.relation,
                    kind_id: value.kind,
                    kind: AdjacencyDeltaKind::Deleted { source, target },
                });
            }
            if let Some((source, target)) = value.after {
                deltas.push(AdjacencyDelta {
                    relation_id: value.relation,
                    kind_id: value.kind,
                    kind: AdjacencyDeltaKind::Created { source, target },
                });
            }
        }
        Ok(deltas)
    }
    pub(super) fn entity_kinds<'a>(
        &'a self,
        before: &'a InvariantStateView<'a>,
        after: &'a InvariantStateView<'a>,
    ) -> impl Iterator<Item = KindId> + 'a {
        self.records.iter().flat_map(move |(record, _)| {
            let RecordRef::Entity(id) = record else {
                return [None, None].into_iter().flatten();
            };
            [
                before.entity_metadata(*id).map(|v| v.kind_id),
                after.entity_metadata(*id).map(|v| v.kind_id),
            ]
            .into_iter()
            .flatten()
        })
    }
    pub(super) fn relation_kinds(&self) -> impl Iterator<Item = KindId> + '_ {
        self.incidence.iter().map(|(_, value)| value.kind)
    }
}
