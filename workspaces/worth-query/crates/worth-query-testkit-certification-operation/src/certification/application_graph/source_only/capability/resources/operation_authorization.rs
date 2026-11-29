//! Authorization for the fixture operations that change resource scope and grants.
use super::super::{
    grants::{Grant, GrantGrantee, GrantGrantor},
    schema::{CapabilitySchema, Principal},
};
use super::{grant_status::SetGrantStatus, lifecycle::Lifecycle};
use worth_query_decl::facade::{
    application_schema::{
        ApplicationAuthorizationPathBuilder, ApplicationSchemaDeclarationBuilder,
    },
    worth_query_ability, worth_query_policy,
};

worth_query_policy!(ResourceFixtureChanges in CapabilitySchema);
worth_query_ability!(ReplaceResourceScope scoped_to Principal, in CapabilitySchema);
worth_query_ability!(ChangeGrantStatus scoped_to Grant, in CapabilitySchema);
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<Lifecycle>
    for ReplaceResourceScope
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<SetGrantStatus>
    for ChangeGrantStatus
{
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<CapabilitySchema>,
) -> ApplicationSchemaDeclarationBuilder<CapabilitySchema> {
    let policy = ResourceFixtureChanges::reference();
    let scope_change = ReplaceResourceScope::reference();
    let grant_change = ChangeGrantStatus::reference();
    schema
        .policy(policy)
        .ability(scope_change)
        .ability(grant_change)
        .ability_policy(
            scope_change,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .allow(Principal::reference()),
            ],
        )
        .ability_policy(
            grant_change,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .forward(GrantGrantor::reference())
                    .allow(Grant::reference()),
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .forward(GrantGrantee::reference())
                    .allow(Grant::reference()),
            ],
        )
        .operation_requires_ability(Lifecycle::reference(), scope_change)
        .operation_requires_ability(SetGrantStatus::reference(), grant_change)
}
