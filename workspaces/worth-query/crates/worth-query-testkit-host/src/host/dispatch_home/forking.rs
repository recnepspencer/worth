//! The account's owner forks this Home, may send a fork's own effects, and
//! governs its branches.
//!
//! A scoped fork sends notices while its forker operates the account at its
//! seeded balance. Moving that balance in production revokes both grants.
use super::{
    audit::AuditNoticeEffect,
    authorization::operate_account,
    notify::{BalanceDenialBinding, BalanceNoticeEffect},
    schema::{
        Account, AccountIdentity, DispatchHomeSchema, DispatchIdentityBinding, ExternalMapping,
        HomeRecords, Principal,
    },
    DispatchHomeProgram,
};
use worth_query_decl::facade::application_schema::{fragment::select_field, *};
use worth_query_host::facade::{
    branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
    forks::ForkAuthorization,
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
        Some(
            ForkAuthorization::forking(operates())
                .sending(operates())
                .scoped_sending(
                    BalanceNoticeEffect::reference(),
                    operates_at_seeded_balance(),
                )
                .scoped_sending(AuditNoticeEffect::reference(), operates_at_seeded_balance()),
        )
    }

    fn branch_authorization() -> Option<BranchAuthorization<DispatchHomeSchema>> {
        Some(
            BranchAuthorization::reading(operates())
                .creating(operates())
                .deleting(operates())
                .merging(operates()),
        )
    }
}

/// The seeded balance the scoped grants cover.
const SEEDED_BALANCE: u64 = 7;

/// "May this principal operate the account that holds the seeded balance?"
fn operates_at_seeded_balance() -> WorthQueryEligibilityQuestion<
    DispatchHomeSchema,
    DispatchContext,
    super::authorization::OperateAccount,
    impl worth_query_decl::facade::application_schema::fragment::RecordSelection<Value = u64>,
> {
    WorthQueryEligibilityQuestion::new(
        DispatchContext,
        operate_account(),
        select_field::<_, _, _, u64, _, _>(HomeRecords, Account, AccountIdentity, "Balance"),
        SEEDED_BALANCE,
    )
}

/// "May this principal operate the seeded account?"
fn operates() -> WorthQueryEligibilityQuestion<
    DispatchHomeSchema,
    DispatchContext,
    super::authorization::OperateAccount,
    impl worth_query_decl::facade::application_schema::fragment::RecordSelection<Value = String>,
> {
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
}
