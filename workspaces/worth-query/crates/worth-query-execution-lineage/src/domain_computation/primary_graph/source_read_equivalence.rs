//! Full immutable body equality, shared only within one row/set interning pass.
use super::{
    aggregate_observation::AggregateObservation, source_read_memo::SourceReadMemoBudget,
    structural_walk::StructuralWalkObservation,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_execution::MapKernelContext;
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

pub mod components;
pub mod derived;
type WalkPair = (
    Arc<StructuralWalkObservation>,
    Arc<StructuralWalkObservation>,
    bool,
);
#[derive(Default)]
pub struct SourceReadEquivalence {
    completed: BTreeMap<(usize, usize), WalkPair>,
    derived: BTreeMap<(usize, usize), derived::Pair>,
    aggregates:
        BTreeMap<(usize, usize), (Arc<AggregateObservation>, Arc<AggregateObservation>, bool)>,
    components: BTreeMap<
        (usize, usize),
        (
            Arc<super::component_selection::ComponentSelection>,
            Arc<super::component_selection::ComponentSelection>,
            bool,
        ),
    >,
    memo_budget: SourceReadMemoBudget,
}
impl SourceReadEquivalence {
    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    pub fn equal_walk(
        &mut self,
        left: &Arc<StructuralWalkObservation>,
        right: &Arc<StructuralWalkObservation>,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: &dyn Fn() -> Result<(), Cause>,
    ) -> Result<bool, Cause> {
        StructuralWalkObservation::checkpoint(context)?;
        control()?;
        if Arc::ptr_eq(left, right) {
            return Ok(true);
        }
        // A negative descriptor comparison cannot certify equality.
        if left.commitment() != right.commitment() {
            return Ok(false);
        }
        let key = (Arc::as_ptr(left) as usize, Arc::as_ptr(right) as usize);
        // Membership only: addresses never establish semantic order or iteration.
        let equal = if let Some((a, b, equal)) = self
            .completed
            .get(&key)
            .or_else(|| self.completed.get(&(key.1, key.0)))
        {
            if !(Arc::ptr_eq(a, left) && Arc::ptr_eq(b, right)
                || Arc::ptr_eq(a, right) && Arc::ptr_eq(b, left))
            {
                return Err(Cause::ExpectedIdentitiesNotCanonical);
            }
            *equal
        } else {
            let equal = left.same_truth_with_poll(right, || {
                StructuralWalkObservation::checkpoint(context)?;
                control()
            })?;
            self.memo_budget.insert(
                &mut self.completed,
                key,
                (Arc::clone(left), Arc::clone(right), equal),
                execution,
                context.has_accounting(),
            )?;
            equal
        };
        StructuralWalkObservation::checkpoint(context)?;
        control()?;
        Ok(equal)
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    pub fn equal_aggregate(
        &mut self,
        left: &Arc<AggregateObservation>,
        right: &Arc<AggregateObservation>,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: &dyn Fn() -> Result<(), Cause>,
    ) -> Result<bool, Cause> {
        AggregateObservation::checkpoint(context)?;
        control()?;
        if Arc::ptr_eq(left, right) {
            return Ok(true);
        }
        let key = (Arc::as_ptr(left) as usize, Arc::as_ptr(right) as usize);
        // Membership only: addresses never establish semantic order or iteration.
        let equal = if let Some((a, b, equal)) = self
            .aggregates
            .get(&key)
            .or_else(|| self.aggregates.get(&(key.1, key.0)))
        {
            if !(Arc::ptr_eq(a, left) && Arc::ptr_eq(b, right)
                || Arc::ptr_eq(a, right) && Arc::ptr_eq(b, left))
            {
                return Err(Cause::ExpectedIdentitiesNotCanonical);
            }
            *equal
        } else {
            let equal = left.same_truth_with_poll(right, || {
                AggregateObservation::checkpoint(context)?;
                control()
            })?;

            self.memo_budget.insert(
                &mut self.aggregates,
                key,
                (Arc::clone(left), Arc::clone(right), equal),
                execution,
                context.has_accounting(),
            )?;
            equal
        };
        AggregateObservation::checkpoint(context)?;
        control()?;
        Ok(equal)
    }
}
