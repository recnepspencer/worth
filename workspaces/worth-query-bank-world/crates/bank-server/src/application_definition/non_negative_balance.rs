//! No customer account's postings sum below zero, and every touched account's
//! `AccountingRevision` matches its live posting count (including institution
//! cash and settlement accounts), judged over every commit that touches an
//! account or its postings: ordinary debits, reverts, and merges that combine
//! debits or reverts from separate branches.
//!
//! Institution cash and settlement accounts are double-entry offset accounts
//! and may carry negative balances; personal and business accounts may not.
use bank_domain::model::{AccountJournalRevision, SignedMoney, USD};
use bank_domain::schema::{
    Account, AccountKind, AccountProfile, AccountRecords, AccountState, AccountingRevision,
    BankSchema, Kind, PaymentRecords, Posting, PostingAccount, PostingAmount, PostingValue,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::application_invariants::{
    WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantFieldBinding, WorthQueryApplicationInvariantIncomingSumBinding,
    WorthQueryApplicationInvariantRule, WorthQueryApplicationInvariantSchemaResolver,
    WorthQueryApplicationInvariantScopePlanner, WorthQueryApplicationInvariantVerdict,
    WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
};

/// The stable code a merge or commit that overdraws a customer account is refused with.
pub const ACCOUNT_OVERDRAWN: &str = "bank.account.overdrawn";

/// The stable code a merge or commit whose `AccountingRevision` disagrees with
/// its live posting count (e.g. concurrent reverts of the same debit) is refused with.
pub const ACCOUNTING_REVISION_MISMATCH: &str = "bank.account.revision-mismatch";

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type AccountEntity = WorthQueryApplicationInvariantEntity<BankSchema, Account>;

pub(super) struct AccountBalanceTarget {
    account: AccountEntity,
    enforce_non_negative: bool,
}

pub(super) fn resolve_rule(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, BankSchema>,
) -> Result<BankNonNegativeBalanceRule, String> {
    let kind = select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
        AccountRecords,
        Account,
        AccountProfile,
        "Kind",
    );
    let revision = select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
        AccountRecords,
        Account,
        AccountState,
        "AccountingRevision",
    );
    let amount = select_field::<_, _, _, <PostingAmount as RecordSelection>::Value, _, _>(
        PaymentRecords,
        Posting,
        PostingValue,
        "PostingAmount",
    );
    Ok(BankNonNegativeBalanceRule {
        account: resolver
            .typed_entity(Account::reference())
            .ok_or("missing bank account entity")?,
        kind: resolver
            .typed_field(kind)
            .ok_or("missing bank account kind field")?,
        revision: resolver
            .typed_field(revision)
            .ok_or("missing bank account accounting revision field")?,
        balance: resolver
            .typed_incoming_sum(PostingAccount::reference(), amount)
            .ok_or("missing bank account posting balance sum")?,
    })
}

pub(super) struct BankNonNegativeBalanceRule {
    account: WorthQueryApplicationInvariantEntityBinding<BankSchema, Account>,
    kind: WorthQueryApplicationInvariantFieldBinding<BankSchema, Account, AccountKind>,
    revision:
        WorthQueryApplicationInvariantFieldBinding<BankSchema, Account, AccountJournalRevision>,
    balance: WorthQueryApplicationInvariantIncomingSumBinding<
        BankSchema,
        PostingAccount,
        Posting,
        Account,
        SignedMoney<USD>,
    >,
}

impl WorthQueryApplicationInvariantRule<BankSchema> for BankNonNegativeBalanceRule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Vec<AccountBalanceTarget>;

    const USES_LEASE_BUDGET: bool = true;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, BankSchema>,
    ) -> Result<Self::Scope, Error> {
        let budget = planner.lease_budget();
        if !budget.checkpoint(0) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        let proposed = planner.proposed();
        let touched = proposed
            .touched_entities_of(&self.account)
            .map_err(Error::from)?;
        let mut accounts = Vec::with_capacity(touched.len());
        for account in touched {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            let kind = proposed.field(&self.kind, &account).map_err(Error::from)?;
            let _ = proposed
                .field(&self.revision, &account)
                .map_err(Error::from)?;
            // Prepare every incoming-sum read that evaluate will make (including cash accounts).
            proposed
                .summarize_exclusive_incoming(&self.balance, &account)
                .map_err(Error::from)?;
            accounts.push(AccountBalanceTarget {
                account,
                enforce_non_negative: matches!(
                    kind,
                    Some(AccountKind::Personal | AccountKind::Business)
                ),
            });
        }
        Ok(accounts)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, BankSchema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        let budget = context.lease_budget();
        if !budget.checkpoint(0) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        let proposed = context.proposed();
        for target in scope {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            let revision = proposed
                .field(&self.revision, &target.account)
                .map_err(Error::from)?;
            let balance = proposed
                .summarize_exclusive_incoming(&self.balance, &target.account)
                .map_err(Error::from)?;
            if revision.map(AccountJournalRevision::get) != Some(balance.source_count()) {
                let refusal = WorthQueryDomainRefusal::new(
                    ACCOUNTING_REVISION_MISMATCH,
                    "This account's accounting revision does not match its posting count.",
                )
                .expect("the revision-mismatch refusal is admissible");
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(refusal));
            }
            if target.enforce_non_negative && balance.value().minor_units() < 0 {
                let refusal = WorthQueryDomainRefusal::new(
                    ACCOUNT_OVERDRAWN,
                    "This account has insufficient funds for the combined postings.",
                )
                .expect("the overdraft refusal is admissible");
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(refusal));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
