use super::super::{creation::CreateNode, feeding::EditFeeds, operation::EditEdges};
use super::*;
use worth_query_decl::facade::worth_query_operation_requires;

struct GraphAccess;
struct EditGraph;

worth_query_operation_requires!(EditEdges => [EditGraph]);
worth_query_operation_requires!(CreateNode => [EditGraph]);
worth_query_operation_requires!(EditFeeds => [EditGraph]);
worth_query_operation_requires!(derived::CountTwoSteps => [EditGraph]);
worth_query_operation_requires!(operation::CheckUses => [EditGraph]);

pub(super) fn declare<L: LawPolicy>(
    schema: ApplicationSchemaDeclarationBuilder<GraphSchema<L>>,
) -> ApplicationSchemaDeclarationBuilder<GraphSchema<L>> {
    let policy =
        ApplicationPolicyRef::<GraphSchema<L>, GraphAccess>::from_schema_identifier("GraphAccess");
    let scope = node::<GraphSchema<L>>();
    let edit = ApplicationAbilityRef::<GraphSchema<L>, EditGraph, GraphNode<GraphSchema<L>>>::from_schema_identifiers("EditGraph", scope.name());
    let principal = ApplicationEntityRef::from_schema_identifier(Principal::NAME);
    let access = ApplicationAuthorizationPathBuilder::from_principal(principal)
        .reverse(GraphEditor::reference::<L>())
        .allow(scope);
    schema
        .policy(policy)
        .ability(edit)
        .ability_policy(edit, policy, [access])
        .operation_requires_ability(EditEdges::reference(), edit)
        .operation_requires_ability(CreateNode::reference(), edit)
        .operation_requires_ability(EditFeeds::reference(), edit)
        .operation_requires_ability(derived::CountTwoSteps::reference(), edit)
        .operation_requires_ability(operation::CheckUses::reference(), edit)
}
