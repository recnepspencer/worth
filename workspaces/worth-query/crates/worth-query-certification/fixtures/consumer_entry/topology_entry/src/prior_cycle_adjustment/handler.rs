use super::*;

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerFailure, OperationHandler,
};

mod candidate;
pub(super) mod decision;

pub struct PriorCycleAdjustmentHandler;

impl<Schema: TopologySchemaBinding> OperationHandler<Schema, PriorCycleAdjustmentBinding<Schema>>
    for PriorCycleAdjustmentHandler
{
    fn declared_durable_capabilities() -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> { Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation]) }
    fn decide(
        &self,
        input: &PriorCycleAdjustment,
        reader: &mut DecisionReader<'_, '_, '_, Schema, PriorCycleAdjustmentBinding<Schema>>,
    ) -> Result<decision::PriorCycleDecision<Schema>, HandlerFailure<PriorCycleAdjustmentDenial>> {
        decision::observe_prior_cycle(input, reader).into_result()
    }

    fn build_candidate(
        &self,
        input: &PriorCycleAdjustment,
        decision: decision::PriorCycleDecision<Schema>,
        writer: &mut CandidateWriter<'_, Schema, PriorCycleAdjustmentBinding<Schema>>,
    ) -> Result<PriorCycleAdjustmentResult, HandlerFailure<PriorCycleAdjustmentDenial>> {
        match candidate::adjust_prior_cycle(input, decision, writer) {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}
