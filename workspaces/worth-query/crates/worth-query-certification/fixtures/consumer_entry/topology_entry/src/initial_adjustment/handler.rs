use super::*;
use worth_query_consumer_values::{PlanarAdjustmentResult, PlanarMutationDenial};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

pub struct PlanarInitialAdjustmentHandler;

impl<Schema: TopologySchemaBinding> OperationHandler<Schema, PlanarInitialAdjustmentBinding<Schema>>
    for PlanarInitialAdjustmentHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &PlanarInitialAdjustment,
        reader: &mut DecisionReader<'_, '_, '_, Schema, PlanarInitialAdjustmentBinding<Schema>>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Body>, HandlerFailure<PlanarMutationDenial>>
    {
        super::super::source_adjustment::contacts::decision(&observed_input(input));
        let entity = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            input.scope_key.clone(),
        ) {
            Ok(entity) => entity,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &entity,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return Err(HandlerFailure::Domain(
                    PlanarMutationDenial::MissingCoordinate,
                ))
            }
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&entity) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &PlanarInitialAdjustment,
        target: WorthQueryInvariantMutationTarget<Schema, Body>,
        writer: &mut CandidateWriter<'_, Schema, PlanarInitialAdjustmentBinding<Schema>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        super::super::source_adjustment::contacts::candidate(&observed_input(input));
        let entity = match writer.projected_entity(&target) {
            Ok(entity) => entity,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        match writer.write_field(
            &entity,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
            input.replacement_y,
        ) {
            Ok(()) => Ok(PlanarAdjustmentResult {
                changed_vertices: 1,
            }),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}

fn observed_input(input: &PlanarInitialAdjustment) -> PlanarSourceAdjustment {
    PlanarSourceAdjustment {
        scope_key: input.scope_key.clone(),
        replacement_y: input.replacement_y,
    }
}
