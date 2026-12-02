use crate::schema::AccountRecords;
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::*;

use super::entities::{ExternalPrincipalMapping, Principal};
use super::relations::ExternalPrincipal;
use super::BankSchema;

pub struct BankPrincipalBinding;
impl BankPrincipalBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        BankSchema,
        Self,
        ExternalPrincipalMapping,
        Principal,
        <PrincipalIdentityField as RecordSelection>::Value,
        <PrincipalIdentityField as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "BankPrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    select_field::<_, _, _, <ExternalIdentityKey as RecordSelection>::Value, _, _>(
                        AccountRecords,
                        ExternalPrincipalMapping,
                        ExternalPrincipalIdentity,
                        "ExternalIdentityKey",
                    ),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <ExternalMappingStatus as RecordSelection>::Value, _, _>(
                        AccountRecords,
                        ExternalPrincipalMapping,
                        ExternalPrincipalIdentity,
                        "ExternalMappingStatus",
                    ),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    ExternalPrincipal::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                        AccountRecords,
                        Principal,
                        PrincipalIdentity,
                        "PrincipalIdentityField",
                    ),
                ),
            },
        )
    }
}

/// The principal, idempotency and default denial every Bank binding macro shares.
///
/// The denial default is the money-movement denial; every other mutation
/// binding states its own `denial`.
#[derive(worth_query_decl::facade::WorthQueryContext)]
#[worth_query(
    schema = BankSchema,
    principal_binding = BankPrincipalBinding,
    mapping = ExternalPrincipalMapping,
    principal = Principal,
    principal_identity = crate::model::BankPrincipalId,
    principal_identity_binding = super::BankPrincipalIdBinding,
    idempotency_key = crate::proposals::BankIdempotencyKey,
    idempotency_identity = "bank.application-mutation-client-key.v1",
    denial = Denial,
)]
pub struct BankBindingContext<
    Denial: ApplicationStructuredValueBinding = super::MoneyMovementDenialBinding,
>(std::marker::PhantomData<fn() -> Denial>);

impl BankBindingContext {
    /// The context an eligibility question about a Bank principal is asked through.
    pub const fn principal() -> Self {
        Self(std::marker::PhantomData)
    }
}

pub use crate::schema::entities::storage_model::{
    ExternalIdentityKey, ExternalMappingStatus, ExternalPrincipalIdentity, PrincipalIdentity,
    PrincipalIdentityField,
};
