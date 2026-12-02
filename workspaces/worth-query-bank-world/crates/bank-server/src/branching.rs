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
use worth_query_host::facade::branches::{BranchAuthorization, DisclosureScope, MergePolicies};
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;
use worth_query_host::InstallableProgram;

use crate::BankApplication;

mod session;
pub use session::BankBranchingUnavailable;

/// The institution whose employees govern the Home's branches.
///
/// A program names its branch abilities once, without its installation, so the
/// scope they are asked on is fixed here rather than read from the world seed.
pub const LEDGER_INSTITUTION: InstitutionId = match InstitutionId::new(1) {
    Some(institution) => institution,
    None => panic!("the ledger institution identity is nonzero"),
};

impl InstallableProgram for BankApplication {
    type Schema = BankSchema;

    fn branch_authorization() -> Option<BranchAuthorization<BankSchema>> {
        Some(
            BranchAuthorization::reading(institution(ServiceInstitutionAccount::reference()))
                .creating(institution(ServiceInstitutionAccount::reference()))
                .deleting(institution(AuditInstitution::reference()))
                .tagging(institution(AuditInstitution::reference()))
                .merging(institution(AuditInstitution::reference()))
                .administering(institution(AuditInstitution::reference()))
                .disclosing(
                    disclosed_accounts(),
                    institution(AuditInstitution::reference()),
                )
                .reaching(account_identity(), viewing),
        )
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

fn institution<Ability>(
    ability: ApplicationAbilityRef<BankSchema, Ability, Institution>,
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
        LEDGER_INSTITUTION,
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
