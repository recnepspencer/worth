//! The genuine preserve handler records the computation in its normal decision plan.
use super::*;
use producers::parent::preserve;
use worth_query_declaration::facade::application_schema::fragment::select_field;
pub struct Handler {
    pub original: preserve::Handler,
    pub computation: model::Installed,
}
impl OperationHandler<Schema, preserve::Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &preserve::Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, preserve::Binding>,
    ) -> Result<realization::PublicationDecision, HandlerFailure<Denial>> {
        self.original.decide(input, reader)
    }
    fn prepare_decision(
        &self,
        input: &preserve::Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, preserve::Binding>,
    ) -> WorthQueryDecisionPlan<realization::PublicationDecision, Denial> {
        let root = match reader.resolve_entity(
            super::super::schema::storage_model::select_key(),
            input.0.key.clone(),
        ) {
            Ok(root) => root,
            Err(cause) => {
                return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(cause));
            }
        };
        let prepared = self.computation.prepare(reader, &root);
        let decision = self.original.decide(input, reader);
        match prepared {
            Ok(prepared) => prepared.into_decision_plan(move |completed| match completed {
                Ok(completed) => {
                    completed.complete().unwrap();
                    HandlerResult::from_result(decision)
                }
                Err(cause) => HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(cause)),
            }),
            Err(cause) => WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(
                HandlerExecutionDenial::new(cause),
            )),
        }
    }
    fn build_candidate(
        &self,
        input: &preserve::Input,
        decision: realization::PublicationDecision,
        writer: &mut CandidateWriter<'_, Schema, preserve::Binding>,
    ) -> Result<(), HandlerFailure<Denial>> {
        self.original.build_candidate(input, decision, writer)
    }
}
