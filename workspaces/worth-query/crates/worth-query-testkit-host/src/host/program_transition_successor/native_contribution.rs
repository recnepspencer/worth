//! Successor-owned native contribution for the additive B application.
use super::schema::{
    Account, AccountIdentity, AccountOwner, HomeRecords, IdentityBinding, LaterRecords, Principal,
    SuccessorSchema,
};
use super::{balance_query, native_mutation::*};
use worth_query_decl::facade::application_schema::{
    fragment::{FieldSelection, Registration},
    *,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationContribution, WorthQueryApplicationContributionSetup,
    },
    primary_graph::WorthQueryPrimaryGraphInstallationDenial,
};
pub struct ExtendedSurface;
impl ApplicationSchemaContribution<SuccessorSchema> for ExtendedSurface {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("worth.query.host.home.native-surface.v1");
    type Members = (
        HomeRecords,
        LaterRecords,
        IdentityBinding,
        SetBalance,
        SetBalanceBinding,
        balance_query::AccountQuery,
        balance_query::AccountReadBinding,
    );
}
impl OperationRequiresAbility<SetBalance> for SetBalance {}

impl Registration<SuccessorSchema> for SetBalance {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let principal: ApplicationEntityRef<SuccessorSchema, Principal> =
            fragment::entity(HomeRecords, Principal);
        let account: ApplicationEntityRef<SuccessorSchema, Account> =
            fragment::entity(HomeRecords, Account);
        let ability =
            ApplicationAbilityRef::<SuccessorSchema, SetBalance, Account>::from_schema_identifiers(
                "EditFixtureAccount",
                account.name(),
            );
        let policy = ApplicationPolicyRef::<SuccessorSchema, SetBalance>::from_schema_identifier(
            "FixtureAccountOwner",
        );
        Ok(builder
            .ability(ability)
            .policy(policy)
            .ability_policy(
                ability,
                policy,
                [
                    ApplicationAuthorizationPathBuilder::from_principal(principal)
                        .forward(fragment::relation(HomeRecords, Principal, AccountOwner))
                        .allow(account),
                ],
            )
            .operation(
                SetBalance::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(SetBalance::reference(), 4)
            .operation_requires_ability(SetBalance::reference(), ability)
            .operation_read_field(
                SetBalance::reference(),
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
            )
            .operation_read_field(
                SetBalance::reference(),
                FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
            )
            .operation_write(
                SetBalance::reference(),
                FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
            ))
    }
}
impl Registration<SuccessorSchema> for SetBalanceBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.application_mutation_binding::<Self>())
    }
}
impl Registration<SuccessorSchema> for balance_query::AccountQuery {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.application_query(balance_query::definition()))
    }
}
impl Registration<SuccessorSchema> for balance_query::AccountReadBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SuccessorSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.application_query_binding::<Self>())
    }
}
impl WorthQueryApplicationContribution<SuccessorSchema> for ExtendedSurface {
    type Configuration = std::sync::Arc<std::sync::atomic::AtomicUsize>;
    fn configure(
        configuration: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, SuccessorSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<SetBalanceBinding, _>(BalanceHandler(configuration))?;
        Ok(())
    }
}
