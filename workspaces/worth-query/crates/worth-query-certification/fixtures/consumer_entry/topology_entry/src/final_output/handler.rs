use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
};

pub struct FinalPlanarMutationHandler;

pub struct FinalPublicationTargets<Schema: TopologySchemaBinding> {
    source: WorthQueryInvariantMutationTarget<Schema, Body>,
    editor: WorthQueryInvariantMutationTarget<Schema, Principal>,
}

impl<Schema: TopologySchemaBinding> OperationHandler<Schema, FinalPlanarMutationBinding<Schema>>
    for FinalPlanarMutationHandler
{
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &FinalPlanarMutation,
        reader: &mut DecisionReader<'_, '_, '_, Schema, FinalPlanarMutationBinding<Schema>>,
    ) -> Result<
        FinalPublicationTargets<Schema>,
        HandlerFailure<worth_query_consumer_values::PlanarMutationDenial>,
    > {
        (|| {
            let source = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    crate::storage_model::TopologyRecords,
                    Body,
                    crate::storage_model::PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;
            let editor = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(
                    crate::PrincipalRecords,
                    crate::Principal,
                    crate::PrincipalFacts,
                    "PrincipalIdentity",
                ),
                crate::operation_authorization::MODEL_OWNER_IDENTITY,
            )?;
            Ok(FinalPublicationTargets {
                source: reader.mutation_target(&source)?,
                editor: reader.mutation_target(&editor)?,
            })
        })()
    }

    fn build_candidate(
        &self,
        input: &FinalPlanarMutation,
        targets: FinalPublicationTargets<Schema>,
        writer: &mut CandidateWriter<'_, Schema, FinalPlanarMutationBinding<Schema>>,
    ) -> Result<
        worth_query_consumer_values::PlanarAdjustmentResult,
        HandlerFailure<worth_query_consumer_values::PlanarMutationDenial>,
    > {
        let retained = match writer.projected_entity(&targets.source) {
            Ok(entity) => entity,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        for bound in [
            writer.preserve_output::<FinalRetainedSourceOutput<Schema>>(&retained),
            writer.preserve_member::<FinalRetainedSources<Schema>>(&input.scope_key, &retained),
        ] {
            if let Err(error) = bound {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )));
            }
        }
        let editor = match writer.projected_entity(&targets.editor) {
            Ok(entity) => entity,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )));
            }
        };
        let keys = [
            input.output_key.clone(),
            format!("{}:b", input.output_key),
            format!("{}:c", input.output_key),
        ];
        let base_y = worth_query_consumer_values::PositiveLength::get(&input.value);
        let Some(next_y) = base_y.checked_add(1) else {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                std::io::Error::other("final output ordinate exceeds its value binding"),
            )));
        };
        let coordinates = [(1, base_y), (2, base_y), (1, next_y)];
        let mut entities = Vec::with_capacity(3);
        for (key, (x, y)) in keys.iter().zip(coordinates) {
            let entity_key =
                match worth_query_host::facade::primary_graph::WorthQueryApplicationEntityKey::new(
                    key,
                ) {
                    Ok(key) => key,
                    Err(error) => {
                        return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                            error,
                        )))
                    }
                };
            let entity = match writer.create_entity(Body::reference(), entity_key) {
                Ok(entity) => entity,
                Err(error) => {
                    return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                        error,
                    )))
                }
            };
            for result in [
                writer.initialize_field(
                    &entity,
                    select_field::<_, _, _, String, _, _>(
                        crate::storage_model::TopologyRecords,
                        Body,
                        crate::storage_model::PlanarPosition,
                        "BodyKey",
                    ),
                    key.clone(),
                ),
                writer.initialize_field(
                    &entity,
                    select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                        crate::storage_model::TopologyRecords,
                        Body,
                        crate::storage_model::PlanarPosition,
                        "PositionX",
                    ),
                    worth_query_consumer_values::PositiveLength::new(x).unwrap(),
                ),
                writer.initialize_field(
                    &entity,
                    select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                        crate::storage_model::TopologyRecords,
                        Body,
                        crate::storage_model::PlanarPosition,
                        "PositionY",
                    ),
                    worth_query_consumer_values::PositiveLength::new(y).unwrap(),
                ),
                writer.initialize_field(
                    &entity,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        crate::storage_model::TopologyRecords,
                        Body,
                        crate::storage_model::Geometry,
                        "Length",
                    ),
                    input.value,
                ),
            ] {
                if let Err(error) = result {
                    return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                        error,
                    )));
                }
            }
            if let Err(error) = writer.link(
                crate::BodyEditor::reference(),
                format!("{key}-editor"),
                &entity,
                &editor,
            ) {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )));
            }
            entities.push(entity);
        }
        for index in 0..entities.len() {
            if let Err(error) = writer.link(
                PlanarSuccessor::reference(),
                format!("final-successor:{}", keys[index]),
                &entities[index],
                &entities[(index + 1) % entities.len()],
            ) {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )));
            }
        }
        let entity = &entities[0];
        for bound in [
            writer.create_output::<FinalAnchorOutput<Schema>>(entity),
            writer.create_member::<FinalCreatedOutputs<Schema>>(&keys[1], &entities[1]),
            writer.create_output::<FinalClosingOutput<Schema>>(&entities[2]),
        ] {
            if let Err(error) = bound {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )));
            }
        }
        Ok(worth_query_consumer_values::PlanarAdjustmentResult {
            changed_vertices: 1,
        })
    }
}
