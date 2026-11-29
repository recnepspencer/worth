use super::*;

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerFailure, OperationHandler,
};

mod candidate;
pub(super) mod decision;

pub struct VertexReplacementHandler;
impl<Schema: TopologySchemaBinding> OperationHandler<Schema, VertexReplacementBinding<Schema>>
    for VertexReplacementHandler
{
    fn declared_durable_capabilities() -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> { Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation]) }
    fn decide(
        &self,
        input: &VertexReplacement,
        reader: &mut DecisionReader<'_, '_, '_, Schema, VertexReplacementBinding<Schema>>,
    ) -> Result<decision::ReplacementDecision<Schema>, HandlerFailure<PlanarReplacementDenial>> {
        decision::observe_replacement(input, reader).into_result()
    }

    fn build_candidate(
        &self,
        input: &VertexReplacement,
        decision: decision::ReplacementDecision<Schema>,
        writer: &mut CandidateWriter<'_, Schema, VertexReplacementBinding<Schema>>,
    ) -> Result<PlanarVertexReplacementResult, HandlerFailure<PlanarReplacementDenial>> {
        match candidate::replace_vertex(input, decision, writer) {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}
