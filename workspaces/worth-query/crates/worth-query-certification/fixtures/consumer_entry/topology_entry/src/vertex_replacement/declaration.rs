use super::*;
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
        .operation_read_field(operation, crate::PrincipalIdentity::at("PrincipalIdentity"))
        .operation_read_field(operation, BodyKey::at("BodyKey"))
        .operation_read_field(operation, PositionX::at("PositionX"))
        .operation_read_field(operation, PositionY::at("PositionY"))
        .operation_read_relation(operation, PlanarSuccessor::reference())
        .operation_create(operation, Body::reference())
        .operation_delete(operation, Body::reference())
        .operation_write(operation, BodyKey::at("BodyKey"))
        .operation_write(operation, PositionX::at("PositionX"))
        .operation_write(operation, PositionY::at("PositionY"))
        .operation_write(operation, Length::at("Length"))
        .operation_link(operation, PlanarSuccessor::reference())
        .operation_link(operation, crate::BodyEditor::reference())
        .operation_unlink(operation, PlanarSuccessor::reference())
        .application_mutation_binding::<VertexReplacementBinding<Schema>>()
}
