//! The account's owner forks this Home, and may send a fork's own effects.
use super::{
    authorization::operate_account,
    notify::BalanceDenialBinding,
    schema::{
        Account, AccountIdentity, DispatchHomeSchema, DispatchIdentityBinding, ExternalMapping,
        HomeRecords, Principal,
    },
    DispatchHomeProgram,
};
use worth_query_decl::facade::application_schema::{fragment::select_field, *};
use worth_query_host::facade::{
    eligibility::WorthQueryEligibilityQuestion, forks::ForkAuthorization,
};

pub struct DispatchContext;
impl ApplicationBindingContext<DispatchHomeSchema> for DispatchContext {
    type PrincipalBinding = DispatchIdentityBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = BalanceDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.host.dispatch-home.context.v1";
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DispatchHomeSchema,
        DispatchIdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DispatchIdentityBinding::reference()
    }
}

impl worth_query_host::InstallableProgram for DispatchHomeProgram {
    type Schema = DispatchHomeSchema;

    fn fork_authorization() -> Option<ForkAuthorization<DispatchHomeSchema>> {
        let operates = || {
            WorthQueryEligibilityQuestion::new(
                DispatchContext,
                operate_account(),
                select_field::<_, _, _, String, _, _>(
                    HomeRecords,
                    Account,
                    AccountIdentity,
                    "AccountNumber",
                ),
                "account-001".to_owned(),
            )
        };
        Some(ForkAuthorization::forking(operates()).sending(operates()))
    }
}
