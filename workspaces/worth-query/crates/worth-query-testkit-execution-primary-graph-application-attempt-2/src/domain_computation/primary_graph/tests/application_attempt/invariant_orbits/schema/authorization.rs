//! The orbit fixture operator can act only on nodes that grant it access.
use super::super::decision::{binding::CheckOrbit, components::binding::CheckComponents};
use super::*;

pub struct OrbitEditor;
impl fragment::Relation for OrbitEditor {
    const NAME: &'static str = "OrbitEditor";
    type To = Principal;
}
impl OrbitEditor {
    pub fn reference<S: OrbitModel>() -> ApplicationRelationRef<S, Self, Node, Principal> {
        fragment::relation(OrbitRecords::<true>, Node::<true>, Self)
    }
}

struct OrbitPolicy;
struct EditOrbit;
impl worth_query_declaration::facade::application_schema::OperationRequiresAbility<CheckOrbit>
    for EditOrbit
{
}
impl worth_query_declaration::facade::application_schema::OperationRequiresAbility<CheckComponents>
    for EditOrbit
{
}
impl worth_query_declaration::facade::application_schema::OperationRequiresAbility<ReplaceNext>
    for EditOrbit
{
}

pub(super) fn declare<S: OrbitModel>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let node = Node::reference::<S>();
    let policy = ApplicationPolicyRef::<S, OrbitPolicy>::from_schema_identifier("OrbitPolicy");
    let edit = ApplicationAbilityRef::<S, EditOrbit, Node>::from_schema_identifiers(
        "EditOrbit",
        node.name(),
    );
    let editor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference::<S>())
        .reverse(OrbitEditor::reference::<S>())
        .allow(node);
    schema
        .policy(policy)
        .ability(edit)
        .ability_policy(edit, policy, [editor])
        .operation_requires_ability(CheckOrbit::reference(), edit)
        .operation_requires_ability(CheckComponents::reference(), edit)
        .operation_requires_ability(ReplaceNext::reference(), edit)
}
