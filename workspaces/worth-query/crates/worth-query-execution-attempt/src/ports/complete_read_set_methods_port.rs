//! Internal fact accumulation and body projection of a completed read set.

use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};

use crate::domain_computation::primary_graph::application_attempt::{
    WorthQueryApplicationObservedFact, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::primary_graph::invariant_projection::BorrowedOperationProjection;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

pub trait CompleteReadSetFactAppendInternalPort {
    fn append_completed_facts<Facts>(
        &mut self,
        additional: Facts,
        policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Facts: IntoIterator<Item = WorthQueryApplicationObservedFact>,
        Facts::IntoIter: ExactSizeIterator;
}

impl<Schema, Operation, Input, Scope, Phase> CompleteReadSetFactAppendInternalPort
    for WorthQueryCompleteApplicationReadSet<Schema, Operation, Input, Scope, Phase>
{
    fn append_completed_facts<Facts>(
        &mut self,
        additional: Facts,
        policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Facts: IntoIterator<Item = WorthQueryApplicationObservedFact>,
        Facts::IntoIter: ExactSizeIterator,
    {
        Self::append_completed_facts(self, additional, policy)
    }
}

pub trait CompleteReadSetProjectedInternalPort<Schema, Operation> {
    fn captured_inputs_remain_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        current: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<bool, WorthQueryApplicationAttemptDenial>;

    fn complete_compiled_body_projection(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        projection: BorrowedOperationProjection<Schema, Operation>,
        allocation: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>;
}

impl<Schema, Operation, Input, Scope> CompleteReadSetProjectedInternalPort<Schema, Operation>
    for WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
{
    fn captured_inputs_remain_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        current: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<bool, WorthQueryApplicationAttemptDenial> {
        Self::captured_inputs_remain_equal(self, execution, current)
    }

    fn complete_compiled_body_projection(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        projection: BorrowedOperationProjection<Schema, Operation>,
        allocation: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        Self::complete_compiled_body_projection(self, execution, projection, allocation)
    }
}
