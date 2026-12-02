//! Bank's branches: which institution roles read, cut, merge and protect them,
//! what an account's reader is shown of a diff, and how the ledger merges.
//!
//! Tellers service every account of the ledger institution, so they read the
//! whole product, cut branches and propose merges. Auditors hold the merge
//! ability: a proposal lands only once an auditor approves it, and only an
//! auditor changes a branch's protection, deletes a branch or tags a frontier.
//! An auditor that may not read branches is shown, of a scoped diff, only the
//! accounts it may view, and nothing of any other account.
use bank_domain::authorization::{AuditInstitution, ServiceInstitutionAccount, ViewAccount};
use bank_domain::model::{AccountId, InstitutionId};
use bank_domain::schema::{
    Account, AccountIdentity, AccountRecords, AccountState, AccountingRevision, BankBindingContext,
    BankSchema, Identity, Institution, InstitutionIdentity, InstitutionIdentityField, Status,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::application_schema::ApplicationAbilityRef;
use worth_query_host::facade::branches::{
    BranchAuthorization, BranchProtection, DisclosureScope, MergePolicies,
};
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;
use worth_query_host::facade::forks::ForkAuthorization;
use worth_query_host::InstallableProgram;

use crate::BankApplication;

mod session;
pub use session::BankBranchingUnavailable;

/// The default ledger institution when a Home is opened without an installed
/// branch-authorization override.
///
/// Bank Homes built from a seeded world install [`branch_authorization_for`]
/// for their own institution via `with_branch_authorization`, so non-default
/// institutions are governed by their own employees.
pub const LEDGER_INSTITUTION: InstitutionId = match InstitutionId::new(1) {
    Some(institution) => institution,
    None => panic!("the ledger institution identity is nonzero"),
};

/// Branch authority bound to `institution`: tellers read, cut and propose
/// merges; auditors merge, approve, protect, delete, tag and are disclosed
/// account rows; per-account reach checks `ViewAccount`.
pub fn branch_authorization_for(institution_id: InstitutionId) -> BranchAuthorization<BankSchema> {
    BranchAuthorization::reading(institution_for(
        ServiceInstitutionAccount::reference(),
        institution_id,
    ))
    .creating(institution_for(
        ServiceInstitutionAccount::reference(),
        institution_id,
    ))
    .deleting(institution_for(
        AuditInstitution::reference(),
        institution_id,
    ))
    .tagging(institution_for(
        AuditInstitution::reference(),
        institution_id,
    ))
    .merging(institution_for(
        AuditInstitution::reference(),
        institution_id,
    ))
    .administering(institution_for(
        AuditInstitution::reference(),
        institution_id,
    ))
    .disclosing(
        disclosed_accounts(),
        institution_for(AuditInstitution::reference(), institution_id),
    )
    .reaching(account_identity(), viewing)
}

/// Fork authority bound to `institution`: only auditors may create sandboxed
/// environment forks. Live outbound overrides and impersonation stay undeclared
/// (fail-closed).
pub fn fork_authorization_for(institution_id: InstitutionId) -> ForkAuthorization<BankSchema> {
    ForkAuthorization::forking(institution_for(
        AuditInstitution::reference(),
        institution_id,
    ))
}

/// Dual-control protection for a serving ledger: no direct writes, merge
/// ability required, bound review packet required, and distinct approver
/// required (neither the proposer nor any review author may approve).
pub const fn serving_ledger_protection() -> BranchProtection {
    BranchProtection::protected()
        .forbid_direct_writes()
        .require_merge_ability()
        .require_bound_review_packet()
        .require_distinct_approver()
}

impl InstallableProgram for BankApplication {
    type Schema = BankSchema;

    /// Branch authority is bound per Home to its governing institution via
    /// `with_branch_authorization`. Without a single-institution binding (such
    /// as a multi-institution Home or an unbound reopen), branch abilities stay
    /// undeclared (fail-closed) so no institution can silently govern another.
    fn branch_authorization() -> Option<BranchAuthorization<BankSchema>> {
        None
    }

    /// Fork authority is bound per Home to its governing institution via
    /// `with_fork_authorization`. Without a single-institution binding, fork
    /// abilities stay undeclared (fail-closed).
    fn fork_authorization() -> Option<ForkAuthorization<BankSchema>> {
        None
    }

    /// Each posting raises its account's revision by one on whichever branch it
    /// lands, so concurrent postings to one account add up rather than conflict.
    fn merge_policies() -> MergePolicies<BankSchema> {
        MergePolicies::new().monotonic_counter(accounting_revision())
    }
}

/// Which accounts exist, their state and how many postings each carries.
pub fn disclosed_accounts() -> DisclosureScope<BankSchema> {
    DisclosureScope::new()
        .entity(Account::reference())
        .column(account_identity())
        .column(accounting_revision())
        .column(select_field::<
            _,
            _,
            _,
            <Status as RecordSelection>::Value,
            _,
            _,
        >(AccountRecords, Account, AccountState, "Status"))
}

/// Whether the principal may view `account`, as its owner or authorized user.
fn viewing(
    account: AccountId,
) -> WorthQueryEligibilityQuestion<BankSchema, BankBindingContext, ViewAccount, AccountIdentity> {
    WorthQueryEligibilityQuestion::new(
        BankBindingContext::principal(),
        ViewAccount::reference(),
        account_identity(),
        account,
    )
}

fn institution_for<Ability>(
    ability: ApplicationAbilityRef<BankSchema, Ability, Institution>,
    institution_id: InstitutionId,
) -> WorthQueryEligibilityQuestion<BankSchema, BankBindingContext, Ability, InstitutionIdentityField>
{
    WorthQueryEligibilityQuestion::new(
        BankBindingContext::principal(),
        ability,
        select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
            AccountRecords,
            Institution,
            InstitutionIdentity,
            "InstitutionIdentityField",
        ),
        institution_id,
    )
}

fn account_identity() -> AccountIdentity {
    select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
        AccountRecords,
        Account,
        Identity,
        "AccountIdentity",
    )
}

fn accounting_revision() -> AccountingRevision {
    select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
        AccountRecords,
        Account,
        AccountState,
        "AccountingRevision",
    )
}
