//! Genuine CRUD grants for observing a proposal's new and removed identities.
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_walks::schema::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::*;
use worth_query_declaration::*;

worth_query_operation!(pub ChangeNode for WalkSchema, input ReplaceNextInputBinding);
impl worth_query_declaration::facade::application_schema::OperationRequiresAbility<ChangeNode>
    for EditNode
{
}
worth_query_operation_reads!(ChangeNode => [Node, GroupRoot]);

worth_query_operation_creates!(ChangeNode => [Node]);
worth_query_operation_deletes!(ChangeNode => [Node]);

worth_query_operation_links!(ChangeNode => [GroupRoot]);
worth_query_operation_unlinks!(ChangeNode => [GroupRoot]);

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<WalkSchema>,
) -> ApplicationSchemaDeclarationBuilder<WalkSchema> {
    schema
        .operation(
            ChangeNode::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_requires_ability(ChangeNode::reference(), EditNode::reference())
        .operation_read_entity(ChangeNode::reference(), Node::reference())
        .operation_read_field(
            ChangeNode::reference(),
            select_field::<_, _, _, u64, _, _>(WalkSchemaRecords, Node, NodeData, "NodeKey"),
        )
        .operation_expected_fact(
            ChangeNode::reference(),
            select_field::<_, _, _, u64, _, _>(WalkSchemaRecords, Node, NodeData, "NodeKey"),
        )
        .operation_read_relation(ChangeNode::reference(), GroupRoot::reference())
        .operation_create(ChangeNode::reference(), Node::reference())
        .operation_delete(ChangeNode::reference(), Node::reference())
        .operation_write(
            ChangeNode::reference(),
            select_field::<_, _, _, u64, _, _>(WalkSchemaRecords, Node, NodeData, "NodeKey"),
        )
        .operation_write(
            ChangeNode::reference(),
            select_field::<_, _, _, bool, _, _>(WalkSchemaRecords, Node, NodeData, "Active"),
        )
        .operation_write(
            ChangeNode::reference(),
            select_field::<_, _, _, bool, _, _>(WalkSchemaRecords, Node, NodeData, "Blocked"),
        )
        .operation_link(ChangeNode::reference(), GroupRoot::reference())
        .operation_unlink(ChangeNode::reference(), GroupRoot::reference())
}
