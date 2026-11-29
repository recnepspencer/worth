//! The region producer's optional generated ring for republication evidence.

use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

pub(super) fn keys(scope: &str, total: u64) -> [String; 3] {
    [
        format!("region:{scope}:{total}:a"),
        format!("region:{scope}:{total}:b"),
        format!("region:{scope}:{total}:c"),
    ]
}

pub(super) fn create<Schema: TopologyModelBinding>(
    writer: &mut CandidateWriter<'_, Schema, RegionOutputBinding<Schema>>,
    scope: &str,
    total: u64,
    value: PositiveLength,
) -> Result<(), HandlerExecutionDenial> {
    let keys = keys(scope, total);
    let coordinates = [(1, 1), (2, 1), (1, 2)];
    let mut entities = Vec::with_capacity(3);
    for (key, (x, y)) in keys.iter().zip(coordinates) {
        let entity = writer
            .create_entity(
                Body::reference(),
                primary_graph::WorthQueryApplicationEntityKey::new(key.clone())
                    .map_err(HandlerExecutionDenial::new)?,
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &entity,
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                key.clone(),
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &entity,
                select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "PositionX",
                ),
                PositiveLength::new(x).unwrap(),
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &entity,
                select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "PositionY",
                ),
                PositiveLength::new(y).unwrap(),
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .initialize_field(
                &entity,
                select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    Geometry,
                    "Length",
                ),
                value,
            )
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .create_member::<PlanarCreatedOutputs<Schema>>(key, &entity)
            .map_err(HandlerExecutionDenial::new)?;
        entities.push(entity);
    }
    for index in 0..3 {
        writer
            .link(
                PlanarSuccessor::reference(),
                format!("region-successor:{}", keys[index]),
                &entities[index],
                &entities[(index + 1) % 3],
            )
            .map_err(HandlerExecutionDenial::new)?;
    }
    Ok(())
}
