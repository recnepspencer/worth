//! One initial field contract for a caller-allocated actual planar Body.
use super::*;
use worth_query_consumer_values::PlanarVertex;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding, application_schema::OperationCreates,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, HandlerExecutionDenial, WorthQueryApplicationEffectEntity,
};

pub(crate) fn initialize_planar_vertex<S: TopologySchemaBinding, B: ApplicationMutationBinding<S>>(
    writer: &mut CandidateWriter<'_, S, B>,
    entity: &WorthQueryApplicationEffectEntity<S, Body>,
    vertex: &PlanarVertex,
) -> Result<(), HandlerExecutionDenial>
where
    Body: OperationCreates<B::Operation>,
{
    writer
        .initialize_field(
            entity,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            vertex.body_key.clone(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            entity,
            select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionX",
            ),
            vertex.x,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            entity,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
            vertex.y,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            entity,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
            PositiveLength::new(1).expect("positive initial length"),
        )
        .map_err(HandlerExecutionDenial::new)
}
