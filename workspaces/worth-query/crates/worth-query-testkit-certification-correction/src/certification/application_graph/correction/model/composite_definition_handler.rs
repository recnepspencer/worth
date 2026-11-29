//! The declared correction uses the same handler as the authored definition edit.
use super::{
    composite_definition_contract::ReadyNode,
    composite_definition_model::*,
    composite_definition_runtime::{Clock, Conditional, Predicate},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::*;
pub struct Handler;
impl OperationHandler<NumericSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Change,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<Decision, HandlerFailure<Missing>> {
        let result = (|| {
            let root = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
                input.key.clone(),
            )?;
            reader.field(
                &root,
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
            )?;
            reader
                .reader()
                .require_decision_field(&root, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::DefinitionRevisionFacts, "DefinitionRevision"))
                .map_err(HandlerExecutionDenial::new)?;
            let target = reader.mutation_target(&root)?;
            let definition = reader
                .prepare_conditional_definition::<Conditional, ReadyNode, Clock, Predicate>(
                    std::sync::Arc::new(Predicate(input.value)),
                )?;
            Ok::<_, HandlerExecutionDenial>(Decision { target, definition })
        })();
        match result {
            Ok(decision) => Ok(decision),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Change,
        decision: Decision,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Changed, HandlerFailure<Missing>> {
        let result = (|| {
            let target = writer.projected_entity(&decision.target)?;
            writer.write_field(
                &target,
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
                Counter(input.value),
            )?;
            writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::DefinitionRevisionFacts, "DefinitionRevision"),
                input.revision,
            )?;
            writer.advance_conditional_definition(decision.definition)
        })();
        match result {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

impl worth_query_decl::facade::application_schema::OperationWrites<ChangeDefinition> for Primary {}
impl worth_query_decl::facade::application_schema::OperationWrites<ChangeDefinition>
    for DefinitionRevision
{
}
