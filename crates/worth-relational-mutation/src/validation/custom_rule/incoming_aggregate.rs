//! Phase-scoped invariant access to the installed incoming index owner.
use super::structural_views::StructuralRelationView;
use crate::contracts::identity::data::{EntityId, KindId};
use crate::contracts::indexes::data::incoming_relation_aggregate::{
    IncomingRelationAggregate, IncomingRelationAggregateDenial as Denial,
};
use crate::contracts::validation::data::descriptor::CustomInvariantAccessContractOwnerPort as _;
use crate::validation::engine::InvariantRuntimeView;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectFieldLocator;
use worth_relational_branch::internal_port::branch::{
    selected_read::SelectedRelationalBranchRead, structural_state::StructuralStateView,
};
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

#[derive(Clone, Copy)]
pub(crate) struct IncomingAggregateCandidate<'a> {
    pub(crate) basis: &'a SelectedRelationalBranchRead<'a>,
    pub(crate) working: &'a WorkingState,
}

pub trait IncomingAggregateIndexes: Send + Sync {
    fn read(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &SelectedRelationalBranchRead<'_>,
        candidate: Option<&WorkingState>,
        image: &StructuralStateView<'_>,
        contract: (KindId, KindId, &AspectFieldLocator),
        target: EntityId,
        debit: &dyn Fn(
            u64,
        ) -> Result<
            (),
            crate::contracts::execution::denial_cause::RelationalExecutionDenialCause,
        >,
    ) -> Result<IncomingRelationAggregate, Denial>;
}

impl<'runtime> StructuralRelationView<'runtime> {
    pub(crate) fn with_incoming_aggregate(
        mut self,
        runtime: &InvariantRuntimeView<'runtime>,
        committed: bool,
    ) -> Self {
        self.incoming_aggregate = runtime
            .incoming_aggregate()
            .map(|(indexes, candidate)| (indexes, candidate, committed));
        self
    }

    pub fn incoming_signed_sum(
        &self,
        relation_kind: KindId,
        target_kind: KindId,
        source_kind: KindId,
        field: &AspectFieldLocator,
        target: EntityId,
    ) -> Result<(IncomingRelationAggregate, u64), Denial> {
        self.require_relation_kind(relation_kind)
            .map_err(|cause| match cause {
                super::structural_views::StructuralReadError::WorkBudgetExceeded => {
                    Denial::ProjectionWorkLimit
                }
                _ => Denial::IndexUnavailable,
            })?;
        if !self.access.reads_entity(source_kind)
            || self.entity_kind(target).ok() != Some(target_kind)
        {
            return Err(Denial::IndexUnavailable);
        }
        let (indexes, candidate, committed) =
            self.incoming_aggregate.ok_or(Denial::IndexUnavailable)?;
        let (state, execution, _) = self.aggregate_read_parts();
        let steps = std::cell::Cell::new(0u64);
        let aggregate = indexes.read(
            &execution,
            candidate.basis,
            (!committed).then_some(candidate.working),
            state.structural_state(),
            (relation_kind, target_kind, field),
            target,
            &|units| {
                self.read_budget().debit_native_rule_work(units)?;
                steps.set(steps.get().saturating_add(units));
                Ok(())
            },
        )?;
        Ok((aggregate, steps.get()))
    }
}
