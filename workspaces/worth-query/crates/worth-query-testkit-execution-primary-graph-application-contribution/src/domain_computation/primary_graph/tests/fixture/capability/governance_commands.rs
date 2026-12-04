//! Capability commands for the existing account authorization world.
use worth_query_declaration::facade::{
    application_capability::*,
    application_schema::{fragment::*, *},
};
use worth_query_declaration::{worth_query_capability, worth_query_operation};

use super::contract::{
    capability_composition, capability_constraints, capability_delegation, capability_target,
};
use super::declaration::CapabilityTouchOperationInputBinding;
use crate::domain_computation::primary_graph::tests::fixture::*;

worth_query_capability!(pub DelegateAccountCapability in IdentityExecutionSchema,
    identity "worth.query.test.delegate-account");
worth_query_capability!(pub RevokeAccountCapability in IdentityExecutionSchema,
    identity "worth.query.test.revoke-account");
worth_query_operation!(pub DelegateAccountGrant for IdentityExecutionSchema, input CapabilityTouchOperationInputBinding);
worth_query_operation!(pub RevokeAccountGrant for IdentityExecutionSchema, input CapabilityTouchOperationInputBinding);

impl OperationReads<RevokeAccountGrant> for CapabilityResource {}
impl OperationCreates<DelegateAccountGrant> for CapabilityGrant {}
impl OperationLinks<DelegateAccountGrant> for CapabilityParent {}
impl OperationLinks<DelegateAccountGrant> for CapabilityGrantor {}
impl OperationLinks<DelegateAccountGrant> for CapabilityGrantee {}
impl OperationLinks<DelegateAccountGrant> for CapabilityResource {}
impl OperationLinks<DelegateAccountGrant> for CapabilityRelated {}

pub(super) fn activation_delegation() -> ApplicationCapabilityDelegationDefinition {
    capability_delegation().with_activation(
        ApplicationCapabilityDelegationActivationDefinition::new(
            DelegateAccountGrant::reference(),
            identity_binding(),
        ),
    )
}

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema>,
) -> ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema> {
    let delegate = DelegateAccountGrant::reference();
    let revoke = RevokeAccountGrant::reference();
    schema
        .operation(
            delegate
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(delegate, 64)
        .operation_read_field(
            delegate,
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountIdentity",
            ),
        )
        .operation_read_field(delegate, grant_identity())
        .operation_read_field(delegate, principal_identity())
        .operation(
            revoke
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(revoke, 64)
        .capability(
            ApplicationCapabilityContractBuilder::new(
                DelegateAccountCapability::reference(),
                delegate,
                CapabilityGrant::reference(),
            )
            .target(capability_target())
            .constraints(capability_constraints())
            .delegation(capability_delegation())
            .composition(capability_composition())
            .elevation(ApplicationCapabilityElevationRule::not_applicable())
            .build(),
        )
        .capability(
            ApplicationCapabilityContractBuilder::new(
                RevokeAccountCapability::reference(),
                revoke,
                CapabilityGrant::reference(),
            )
            .target(capability_target())
            .constraints(capability_constraints())
            .delegation(
                capability_delegation().with_revocation(
                    ApplicationCapabilityRevocationDefinition::new(
                        revoke,
                        identity_binding(),
                        application_capability_grant_value(
                            grant_status(),
                            CapabilityStatus::Revoked,
                        )
                        .unwrap(),
                    ),
                ),
            )
            .composition(capability_composition())
            .elevation(ApplicationCapabilityElevationRule::not_applicable())
            .build(),
        )
}

macro_rules! command_request {
    ($capability:ty) => {
        impl ApplicationCapabilityRequest<IdentityExecutionSchema, $capability>
            for CapabilityTouchInput
        {
            type Scope = Account;
            type Context = CapabilityRequestContext;

            fn capability_request(
                &self,
            ) -> Result<
                ApplicationCapabilityRequestProjection<
                    IdentityExecutionSchema,
                    Account,
                    CapabilityRequestContext,
                >,
                ApplicationCapabilityRequestProjectionDenial,
            > {
                <Self as ApplicationCapabilityRequest<
                    IdentityExecutionSchema,
                    TouchAccountCapability,
                >>::capability_request(self)
            }
        }
    };
}

command_request!(DelegateAccountCapability);
command_request!(RevokeAccountCapability);

pub const TARGET_GRANT: &str = "capability-parent";

impl ApplicationCapabilityRevocationRequest<IdentityExecutionSchema, RevokeAccountCapability>
    for CapabilityTouchInput
{
    fn capability_revocation_target(
        &self,
    ) -> Result<
        ApplicationCapabilityRevocationRequestProjection<IdentityExecutionSchema>,
        ApplicationCapabilityRevocationRequestProjectionDenial,
    > {
        application_capability_selector(grant_identity(), GrantKey::from(TARGET_GRANT))
            .map(ApplicationCapabilityRevocationRequestProjection::new)
            .map_err(|_| {
                ApplicationCapabilityRevocationRequestProjectionDenial::input_variant(TARGET_GRANT)
            })
    }
}

impl ApplicationCapabilityDelegationRequest<IdentityExecutionSchema, TouchAccountCapability>
    for CapabilityTouchInput
{
    type Scope = Account;
    type Context = CapabilityRequestContext;

    fn delegation_request(
        &self,
    ) -> Result<
        ApplicationCapabilityDelegationRequestProjection<
            IdentityExecutionSchema,
            Account,
            CapabilityRequestContext,
        >,
        ApplicationCapabilityDelegationRequestProjectionDenial,
    > {
        let invalid = || {
            ApplicationCapabilityDelegationRequestProjectionDenial::input_variant(
                "account delegation",
            )
        };
        let target = <Self as ApplicationCapabilityRequest<
            IdentityExecutionSchema,
            TouchAccountCapability,
        >>::capability_request(self)
        .map_err(|_| invalid())?;
        ApplicationCapabilityDelegationRequestProjection::new(
            target,
            application_capability_selector(grant_identity(), GrantKey::from(TARGET_GRANT))
                .map_err(|_| invalid())?,
            application_capability_selector(principal_identity(), 1_u64).map_err(|_| invalid())?,
            "new-capability-child",
            application_capability_grant_value(
                grant_identity(),
                GrantKey::from("new-capability-child"),
            )
            .map_err(|_| invalid())?,
            application_capability_grant_value(
                select_field::<_, _, _, String, _, _>(
                    GrantRecords,
                    CapabilityGrant,
                    CapabilityFacts,
                    "CapabilityWorkflowField",
                ),
                "open".to_owned(),
            )
            .map_err(|_| invalid())?,
            application_capability_grant_value(
                select_field::<_, _, _, u64, _, _>(
                    GrantRecords,
                    CapabilityGrant,
                    CapabilityFacts,
                    "CapabilityNotBeforeField",
                ),
                98_u64,
            )
            .map_err(|_| invalid())?,
            application_capability_grant_value(
                select_field::<_, _, _, u64, _, _>(
                    GrantRecords,
                    CapabilityGrant,
                    CapabilityFacts,
                    "CapabilityNotAfterField",
                ),
                104_u64,
            )
            .map_err(|_| invalid())?,
            application_capability_grant_value(
                select_field::<_, _, _, u64, _, _>(
                    GrantRecords,
                    CapabilityGrant,
                    CapabilityFacts,
                    "CapabilityDelegationLimitField",
                ),
                1_u64,
            )
            .map_err(|_| invalid())?,
            [],
        )
    }
}

pub fn grant_identity(
) -> impl RecordSelection<Entity = CapabilityGrant, Value = GrantKey, Binding = GrantKeyBinding> {
    select_field::<_, _, _, GrantKey, _, _>(
        GrantRecords,
        CapabilityGrant,
        CapabilityFacts,
        "CapabilityIdentity",
    )
}

pub fn grant_status() -> impl RecordSelection<
    Entity = CapabilityGrant,
    Value = CapabilityStatus,
    Binding = CapabilityStatusBinding,
> {
    select_field::<_, _, _, CapabilityStatus, _, _>(
        GrantRecords,
        CapabilityGrant,
        CapabilityFacts,
        "CapabilityStatusField",
    )
}

fn principal_identity() -> impl RecordSelection<Entity = Principal, Value = u64> {
    select_field::<_, _, _, u64, _, _>(
        PrincipalRecords,
        Principal,
        PrincipalIdentity,
        "PrincipalIdentityField",
    )
}

fn identity_binding() -> ApplicationCapabilityFieldBinding {
    ApplicationCapabilityFieldBinding::from_reference(grant_identity()).unwrap()
}
