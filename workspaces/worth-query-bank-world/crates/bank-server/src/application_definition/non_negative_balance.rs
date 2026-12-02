//! No customer account's postings sum below zero, judged over every commit
//! that touches an account or its postings: ordinary debits, reverts, and
//! merges that combine debits from separate branches.
//!
//! Institution cash and settlement accounts are double-entry offset accounts
//! and may carry negative balances; personal and business accounts may not.
use bank_domain::model::{SignedMoney, USD};
use bank_domain::schema::{
    Account, AccountKind, AccountProfile, AccountRecords, BankSchema, Kind, PaymentRecords,
    Posting, PostingAccount, PostingAmount, PostingValue,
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

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type AccountEntity = WorthQueryApplicationInvariantEntity<BankSchema, Account>;

pub(super) fn resolve_rule(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, BankSchema>,
) -> Result<BankNonNegativeBalanceRule, String> {
    let kind = select_field::<_, _, _, <Kind as RecordSelection>::Value, _, _>(
        AccountRecords,
        Account,
        AccountProfile,
        "Kind",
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
        balance: resolver
            .typed_incoming_sum(PostingAccount::reference(), amount)
            .ok_or("missing bank account posting balance sum")?,
    })
}

pub(super) struct BankNonNegativeBalanceRule {
    account: WorthQueryApplicationInvariantEntityBinding<BankSchema, Account>,
    kind: WorthQueryApplicationInvariantFieldBinding<BankSchema, Account, AccountKind>,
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
    type Scope = Vec<AccountEntity>;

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
        let mut customer_accounts = Vec::new();
        for account in touched {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            let kind = proposed.field(&self.kind, &account).map_err(Error::from)?;
            if matches!(kind, Some(AccountKind::Personal | AccountKind::Business)) {
                // Prepare every incoming-sum read that evaluate will make.
                proposed
                    .summarize_exclusive_incoming(&self.balance, &account)
                    .map_err(Error::from)?;
                customer_accounts.push(account);
            }
        }
        Ok(customer_accounts)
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
        for account in scope {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            let balance = proposed
                .summarize_exclusive_incoming(&self.balance, account)
                .map_err(Error::from)?;
            if balance.value().minor_units() < 0 {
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
