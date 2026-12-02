//! A Home-backed ledger served over HTTP: a supervisor who is teller and
//! auditor, a customer with a funded account, and a stranger to both.
use std::num::NonZeroUsize;

use bank_domain::model::JournalEntryId;
use bank_domain::model::{
    AccountId, AccountName, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId,
    EmployeeRole, Money,
};
use bank_domain::proposals::{BankIdempotencyKey, BankSnapshotBuilder};
use bank_domain::schema::{AccountStatus, ReversalReason, ReverseJournal, Withdraw};
use bank_server::{
    mutations, open_bank_application_home, BankAuthenticatedPrincipal, BankEmployeeAssignmentSeed,
    BankMutationControls, BankPrincipalSeed, BankWorldSeed, LEDGER_INSTITUTION,
};
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance as Advance;
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::WorthQueryApplicationHomeLocation;

use super::{application_from_runtime, apply_funding, external_identity_for, CausalCredential};
use super::{CausalHttpApplication, FundingSpec};

pub(in crate::http::server) const LEDGER_ACCOUNT: u64 = 100;
/// The customer's account opens with this many cents.
pub(in crate::http::server) const OPENING: i64 = 10_000;

/// The ledger on a Home in memory, behind the causal authenticator.
pub(in crate::http::server) fn branch_ledger() -> CausalHttpApplication {
    let account = AccountId::new(LEDGER_ACCOUNT).unwrap();
    let principals = [(1, "supervisor"), (2, "owner"), (3, "stranger")];
    let mut builder = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
        .institution(LEDGER_INSTITUTION)
        .institution_cash_account(AccountId::new(1).unwrap(), LEDGER_INSTITUTION);
    for (id, _) in principals {
        builder = builder.principal(BankPrincipalId::new(id).unwrap());
    }
    let snapshot = builder
        .personal_account(
            account,
            LEDGER_INSTITUTION,
            BankPrincipalId::new(2).unwrap(),
            AccountName::new("Owner").unwrap(),
            AccountStatus::Open,
        )
        .build()
        .expect("the HTTP ledger builds");
    let snapshot = apply_funding(
        snapshot,
        FundingSpec::opening(LEDGER_INSTITUTION, account, OPENING),
    );
    let mut seed = BankWorldSeed::new(snapshot);
    for (id, subject) in principals {
        let principal = BankPrincipalId::new(id).unwrap();
        seed = seed.principal(BankPrincipalSeed::enabled(
            principal,
            external_identity_for(subject),
        ));
    }
    for (assignment, role) in [(1, EmployeeRole::Teller), (2, EmployeeRole::Auditor)] {
        seed = seed.employee(BankEmployeeAssignmentSeed::new(
            EmployeeAssignmentId::new(assignment).unwrap(),
            LEDGER_INSTITUTION,
            BankPrincipalId::new(1).unwrap(),
            role,
        ));
    }
    let runtime = open_bank_application_home(WorthQueryApplicationHomeLocation::MemoryOnly, seed)
        .unwrap_or_else(|refused| panic!("the HTTP ledger's Home opens: {refused:?}"));
    application_from_runtime(runtime)
}

impl CausalHttpApplication {
    pub(in crate::http::server) fn scope(&self) -> WorthQueryRequestScope {
        let clock = self.runtime.request_clock();
        WorthQueryRequestScope::new(
            Some(clock.now() + std::time::Duration::from_secs(5)),
            WorthQueryCancellationSource::new().token(),
            clock.clone(),
        )
    }

    pub(in crate::http::server) async fn principal(
        &self,
        subject: &str,
    ) -> BankAuthenticatedPrincipal {
        let identity = external_identity_for(subject);
        self.runtime
            .authenticate_with(
                &self.authentication,
                CausalCredential { identity },
                &self.scope(),
            )
            .await
            .expect("the ledger principal authenticates")
    }

    /// The supervisor cuts `name` from the serving ledger's head.
    pub(in crate::http::server) async fn cut(&self, name: &str) -> Branch {
        let supervisor = self.principal("supervisor").await;
        let session = self.runtime.branch_session(&supervisor).unwrap();
        let branches = session.branches();
        let head = branches.observe(session.branch()).unwrap();
        let name = BranchName::new(name).unwrap();
        let entry = branches.create_branch(session.branch(), &name, head.revision());
        entry.expect("the supervisor cuts a branch").branch()
    }

    /// The supervisor, as teller, posts withdrawal slip `slip` on `on`: the
    /// journal it posts.
    pub(in crate::http::server) async fn withdraw(
        &self,
        slip: &str,
        cents: i64,
        on: Option<Branch>,
    ) -> JournalEntryId {
        let teller = self.principal("supervisor").await;
        let scope = self.scope();
        let input = Withdraw {
            institution: LEDGER_INSTITUTION,
            account: AccountId::new(LEDGER_ACCOUNT).unwrap(),
            amount: Money::from_minor(cents).unwrap(),
        };
        let operation = self
            .runtime
            .mutate(mutations::withdraw(input))
            .as_principal(&teller)
            .controls(controls(&scope, slip, on))
            .retain_operation()
            .unwrap_or_else(|refused| panic!("the slip is constructed: {refused:?}"));
        let request = self.runtime.request_on(&teller, &scope, on);
        let Advance::Completed(done) = operation.advance(&request, NonZeroUsize::new(20_000))
        else {
            panic!("the slip posts");
        };
        let journal = match done.evidence() {
            worth_query_host::facade::application_entry::WorthQuerySourceCompletion::Fresh {
                result,
                ..
            } => result.journal,
            _ => panic!("a fresh slip answers its journal"),
        };
        if done.close(&request).is_err() {
            panic!("the slip closes");
        }
        journal
    }

    /// The supervisor, as teller, reverses `journal` on `on` under slip `slip`.
    pub(in crate::http::server) async fn reverse(
        &self,
        journal: JournalEntryId,
        slip: &str,
        on: Option<Branch>,
    ) {
        let teller = self.principal("supervisor").await;
        let scope = self.scope();
        let input = ReverseJournal {
            institution: LEDGER_INSTITUTION,
            journal,
            reason: ReversalReason::OperatorCorrection,
        };
        let operation = self
            .runtime
            .mutate(mutations::reverse_journal(input))
            .as_principal(&teller)
            .controls(controls(&scope, slip, on))
            .retain_operation()
            .unwrap_or_else(|refused| panic!("the reversal is constructed: {refused:?}"));
        let request = self.runtime.request_on(&teller, &scope, on);
        let Advance::Completed(done) = operation.advance(&request, NonZeroUsize::new(20_000))
        else {
            panic!("the reversal posts");
        };
        if done.close(&request).is_err() {
            panic!("the reversal closes");
        }
    }

    /// The serving ledger's balance of the customer's account, as `owner` reads it.
    pub(in crate::http::server) async fn balance(&self, owner: &str) -> i64 {
        let owner = self.principal(owner).await;
        let controls = bank_server::BankReadControls::current(self.scope(), 1).unwrap();
        let account = AccountId::new(LEDGER_ACCOUNT).unwrap();
        let rows = self
            .runtime
            .query(bank_server::queries::account_summary(account))
            .as_principal(&owner)
            .controls(controls)
            .execute()
            .expect("the owner reads the account")
            .into_rows();
        rows[0].current_balance().minor_units()
    }
}

fn controls(
    scope: &WorthQueryRequestScope,
    slip: &str,
    on: Option<Branch>,
) -> BankMutationControls {
    let controls = BankMutationControls::new(scope.clone(), BankIdempotencyKey::new(slip).unwrap());
    match on {
        Some(branch) => controls.on_branch(branch),
        None => controls,
    }
}
