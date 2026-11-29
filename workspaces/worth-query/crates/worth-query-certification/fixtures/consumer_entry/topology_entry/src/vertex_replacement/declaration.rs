use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

pub(crate) fn declare_vertex_replacement<Schema: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let operation = ReplacePlanarVertex::reference::<Schema>();
    schema
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        // Indexed identity predicates, coordinates and both complete successor
        // adjacencies are retained before the three mutation targets are admitted.
        .operation_projection_work_budget(operation, 128)
        .operation_read_entity(operation, Body::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                crate::PrincipalRecords,
                crate::Principal,
                crate::PrincipalFacts,
                "PrincipalIdentity",
            ),
        )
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
            select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::PlanarPosition,
                "PositionX",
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
        .operation_read_relation(operation, PlanarSuccessor::reference())
        .operation_create(operation, Body::reference())
        .operation_delete(operation, Body::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, String, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::PlanarPosition,
                "BodyKey",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::PlanarPosition,
                "PositionX",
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
        .operation_write(
            operation,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                crate::storage_model::TopologyRecords,
                Body,
                crate::storage_model::Geometry,
                "Length",
            ),
        )
        .operation_link(operation, PlanarSuccessor::reference())
        .operation_link(operation, crate::BodyEditor::reference())
        .operation_unlink(operation, PlanarSuccessor::reference())
        .application_mutation_binding::<VertexReplacementBinding<Schema>>()
}
