use super::*;

pub(super) fn author<Schema: TopologySchemaBinding, Binding: PlanarHandlerBinding<Schema>>(
    input: &PlanarMutation,
    writer: &mut CandidateWriter<'_, Schema, Binding>,
) -> Result<usize, HandlerExecutionDenial>
where
    Body: OperationReads<Binding::Operation> + OperationCreates<Binding::Operation>,
    PositionY: OperationWrites<Binding::Operation>,
    Length: OperationWrites<Binding::Operation>,

    PlanarSuccessor: OperationReads<Binding::Operation>
        + OperationLinks<Binding::Operation>
        + OperationUnlinks<Binding::Operation>,
{
    let anchor = writer
        .resolve_entity(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            input.scope_key.clone(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .preserve_output::<PlanarAnchorOutput<Schema>>(&anchor)
        .map_err(HandlerExecutionDenial::new)?;
    match &input.operation {
        PlanarOperation::CreateCycle(vertices) => {
            let mut allocated = Vec::with_capacity(vertices.len());
            for vertex in vertices {
                let key = WorthQueryApplicationEntityKey::new(&vertex.body_key)
                    .map_err(HandlerExecutionDenial::new)?;
                let entity = writer
                    .create_entity(Body::reference(), key)
                    .map_err(HandlerExecutionDenial::new)?;
                super::planar_vertex::initialize_planar_vertex(writer, &entity, vertex)?;
                writer
                    .create_member::<PlanarCreatedOutputs<Schema>>(&vertex.body_key, &entity)
                    .map_err(HandlerExecutionDenial::new)?;
                allocated.push(entity);
            }
            for index in 0..allocated.len() {
                writer
                    .link(
                        PlanarSuccessor::reference(),
                        format!("successor:{}", vertices[index].body_key),
                        &allocated[index],
                        &allocated[(index + 1) % allocated.len()],
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            Ok(allocated.len())
        }
        PlanarOperation::Adjust(adjustments) => {
            for adjustment in adjustments {
                let entity = writer
                    .resolve_entity(
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                        adjustment.body_key.clone(),
                    )
                    .map_err(HandlerExecutionDenial::new)?;
                writer
                    .write_field(
                        &entity,
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                        adjustment.replacement_y,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            Ok(adjustments.len())
        }
        PlanarOperation::PublishDerivedOutput(output) => {
            let entity = writer
                .resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    output.body_key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &entity,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                    output.value,
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok(1)
        }
        PlanarOperation::RetargetSuccessor {
            source_key,
            previous_target_key,
            replacement_target_key,
        } => {
            let source = writer
                .resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    source_key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            let previous = writer
                .resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    previous_target_key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            let replacement = writer
                .resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    replacement_target_key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .unlink(PlanarSuccessor::reference(), &source, &previous)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    PlanarSuccessor::reference(),
                    format!("retarget:{source_key}:{replacement_target_key}"),
                    &source,
                    &replacement,
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok(0)
        }
        PlanarOperation::VerifyCurrentOutputs(_)
        | PlanarOperation::VerifyFinalCurrentOutputs(_) => Ok(0),
    }
}
