use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

pub(crate) fn declare_prior_cycle_adjustment<Schema: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let operation = AdjustPriorCycle::reference::<Schema>();
    schema
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 16)
        .operation_read_entity(operation, Body::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::PlanarPosition,
                "BodyKey",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::PlanarPosition,
                "PositionY",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::PlanarPosition,
                "PositionY",
            ),
        )
        .application_mutation_binding::<PriorCycleAdjustmentBinding<Schema>>()
}
