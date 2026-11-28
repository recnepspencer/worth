//! Authorization for the checkpoint fixture’s independently scoped record models.
use crate::{Principal, TopologySchemaBinding};
use worth_query_decl::facade::application_schema::{fragment, *};

pub struct FixtureScopeOwner;
impl fragment::Relation for FixtureScopeOwner {
    const NAME: &'static str = "FixtureScopeOwner";
    type To = Principal;
}

pub struct EditFixtureScope;
struct FixtureOwnershipPolicy;
impl<Operation> OperationRequiresAbility<Operation> for EditFixtureScope {}

pub(in crate::checkpoint_recovery) fn declare_scope_editor<Schema: TopologySchemaBinding, Scope>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
    scope: ApplicationEntityRef<Schema, Scope>,
    ownership: ApplicationRelationRef<Schema, FixtureScopeOwner, Scope, Principal>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let ability = scope_editor(scope);
    let policy = ApplicationPolicyRef::<Schema, FixtureOwnershipPolicy>::from_schema_identifier(
        "FixtureOwnershipPolicy",
    );
    let owner =
        ApplicationAuthorizationPathBuilder::from_principal(Principal::reference::<Schema>())
            .reverse(ownership)
            .allow(scope);
    schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [owner])
}

pub(in crate::checkpoint_recovery) fn scope_editor<Schema, Scope>(
    scope: ApplicationEntityRef<Schema, Scope>,
) -> ApplicationAbilityRef<Schema, EditFixtureScope, Scope> {
    ApplicationAbilityRef::from_schema_identifiers("EditFixtureScope", scope.name())
}
