//! A Bank ledger on a real Home: the ledger institution, a teller, an auditor,
//! a supervisor holding both roles, and two customers whose accounts are each
//! other's paired estate.
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use bank_domain::model::JournalEntryId;
use bank_domain::model::{
    AccountId, BankPrincipalId, BankSnapshotVersion, CustomerRole, EmployeeAssignmentId,
    EmployeeRole, Money,
};
use bank_domain::proposals::BankSnapshotBuilder;
use bank_domain::queries;
use bank_domain::schema::{ReversalReason, ReverseJournal, Withdraw};
use bank_server::{
    mutations, open_bank_application_home, BankAuthenticatedPrincipal, BankEmployeeAssignmentSeed,
    BankIdentityRuntime, BankMutationControls, BankPrincipalSeed, BankReadControls, BankWorldSeed,
    LEDGER_INSTITUTION,
};
use worth_query_bank_testkit_server::facade::ordinary_reads::fixture::proposals::{
    create_personal, fund, grant, key,
};
use worth_query_bank_testkit_server::facade::support::{
    authentication_configuration, local_principal, request_scope, DynamicIdentity,
};
use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance as Advance;
use worth_query_host::facade::branches::{BranchName, ProductRevision};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation as Location, WorthQueryHomeCloseOptions,
};

/// Owns the account the auditor may also view.
pub const OWNER: usize = 0;
/// Owns the paired estate's account, which only the neighbour views.
pub const NEIGHBOUR: usize = 1;
pub const TELLER: usize = 2;
/// An auditor that is no teller: it may merge, but not read branches.
pub const AUDITOR: usize = 3;
/// A teller who is also an auditor.
pub const SUPERVISOR: usize = 4;
/// Holds no role at the institution and views no account.
pub const STRANGER: usize = 5;
/// A second supervisor (teller + auditor), distinct from `SUPERVISOR`.
pub const SECOND_SUPERVISOR: usize = 6;
const PRINCIPALS: usize = 7;
const CASH: u64 = 100;
/// Each customer account opens with this many cents.
pub const OPENING: i64 = 10_000;

/// What a posting came to.
#[derive(Debug, Eq, PartialEq)]
pub enum Posted {
    Committed,
    Refused(String),
}

pub struct Ledger {
    pub bank: BankIdentityRuntime,
    recipe: String,
    directory: Option<PathBuf>,
    identities: Vec<DynamicIdentity>,
    pub owner_account: AccountId,
    pub neighbour_account: AccountId,
}

/// Runs `check` on a ledger in memory, then on one in a directory.
pub fn on_each_medium(recipe: &str, check: impl Fn(Ledger)) {
    check(Ledger::open(recipe, None));
    let directory = scratch(recipe);
    check(Ledger::open(recipe, Some(directory.clone())));
    let _ = std::fs::remove_dir_all(directory);
}

impl Ledger {
    pub fn in_memory(recipe: &str) -> Self {
        Self::open(recipe, None)
    }

    fn open(recipe: &str, directory: Option<PathBuf>) -> Self {
        let identities = (0..PRINCIPALS)
            .map(|ordinal| DynamicIdentity::from_recipe(&format!("{recipe}-{ordinal}")))
            .collect::<Vec<_>>();
        let (seed, owner_account, neighbour_account) = seed(&identities);
        let location = directory
            .clone()
            .map_or(Location::MemoryOnly, Location::Directory);
        let bank = open_bank_application_home(location, seed)
            .unwrap_or_else(|refused| panic!("the Bank Home opens: {refused:?}"));
        Self {
            bank,
            recipe: recipe.to_owned(),
            directory,
            identities,
            owner_account,
            neighbour_account,
        }
    }

    /// Whether this ledger outlives its process.
    pub fn is_durable(&self) -> bool {
        self.directory.is_some()
    }

    /// Closes a directory ledger and opens it again from what it wrote. A
    /// ledger in memory has nothing to reopen and is returned as it is.
    pub fn reopened(self) -> Self {
        let Some(directory) = self.directory.clone() else {
            return self;
        };
        let home = self.bank.into_home().ok().expect("the ledger holds a Home");
        // As the Bank process closes it: under the Home's own installed limits.
        let policy = home
            .runtime()
            .runtime()
            .installed_execution_policy()
            .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
        let scope = request_scope();
        home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
            .unwrap_or_else(|refused| panic!("the ledger closes: {refused:?}"))
            .reclaim();
        Self::open(&self.recipe, Some(directory))
    }

    pub fn principal(&self, who: usize) -> BankAuthenticatedPrincipal {
        let authentication = self
            .bank
            .admit_authentication_adapter(
                authentication_configuration(),
                local_principal(&self.identities[who]),
            )
            .expect("the local principal admits");
        self.bank
            .authenticate_local(&authentication, &request_scope())
            .expect("the principal authenticates")
    }

    /// The external subject `who` authenticates as, as audit entries name it.
    pub fn subject(&self, who: usize) -> &str {
        &self.identities[who].subject
    }

    /// The supervisor cuts `name` from the serving branch's head.
    pub fn cut(&self, name: &str) -> Branch {
        let supervisor = self.principal(SUPERVISOR);
        let session = self.bank.branch_session(&supervisor).unwrap();
        let branches = session.branches();
        let main = session.branch();
        let head = branches.observe(main).expect("the serving head");
        branches
            .create_branch(main, &named(name), head.revision())
            .expect("a branch at the head")
            .branch()
    }

    /// The branch named `name`, as this ledger's Home now holds it.
    pub fn branch(&self, name: &str) -> Branch {
        let supervisor = self.principal(SUPERVISOR);
        let session = self.bank.branch_session(&supervisor).unwrap();
        let named = worth_query_host::facade::branches::RefSpec::Branch(named(name));
        session
            .branches()
            .resolve_ref(&named)
            .expect("the branch exists")
            .branch()
    }

    /// The serving branch, as the supervisor sees it.
    pub fn main(&self) -> Branch {
        let supervisor = self.principal(SUPERVISOR);
        self.bank.branch_session(&supervisor).unwrap().branch()
    }

    /// The revision `branch` is at.
    pub fn revision(&self, branch: Branch) -> ProductRevision {
        let supervisor = self.principal(SUPERVISOR);
        let session = self.bank.branch_session(&supervisor).unwrap();
        session.branches().observe(branch).unwrap().revision()
    }

    /// The teller takes `cents` out of `account` on `on`, or the serving branch.
    pub fn withdraw(
        &self,
        account: AccountId,
        cents: i64,
        request: &str,
        on: Option<Branch>,
    ) -> Posted {
        let teller = self.principal(TELLER);
        let scope = request_scope();
        let mut controls = BankMutationControls::new(scope.clone(), key(request));
        if let Some(branch) = on {
            controls = controls.on_branch(branch);
        }
        let input = Withdraw {
            institution: LEDGER_INSTITUTION,
            account,
            amount: Money::from_minor(cents).unwrap(),
        };
        let operation = self
            .bank
            .mutate(mutations::withdraw(input))
            .as_principal(&teller)
            .controls(controls)
            .retain_operation()
            .unwrap_or_else(|refused| panic!("the withdrawal is constructed: {refused:?}"));
        let request = self.bank.request_on(&teller, &scope, on);
        match operation.advance(&request, NonZeroUsize::new(20_000)) {
            Advance::Completed(done) => match done.close(&request) {
                Ok(_) => Posted::Committed,
                Err((_, cause)) => panic!("the posting closes: {cause:?}"),
            },
            // A refused posting is closed, so it leaves nothing owed on its branch.
            Advance::Refused { operation, denial } => {
                if let Err((_, cause)) = operation.close(&request) {
                    panic!("a refused posting closes: {cause:?}");
                }
                Posted::Refused(format!("{denial:?}"))
            }
            Advance::Terminal(stopped) => {
                let cause = match stopped.native_admission_denial() {
                    Some(cause) => format!("{cause:?}"),
                    None => format!("{:?}", stopped.native_outcome()),
                };
                if let Err((_, closing)) = stopped.close(&request) {
                    panic!("a stopped posting closes: {closing:?}");
                }
                Posted::Refused(cause)
            }
            Advance::Progress(_) => panic!("a posting settles in one advance"),
        }
    }

    /// The teller withdraws `cents` on the serving branch: the journal it posts.
    pub fn withdrawn(&self, account: AccountId, cents: i64, request: &str) -> JournalEntryId {
        let teller = self.principal(TELLER);
        let scope = request_scope();
        let controls = BankMutationControls::new(scope.clone(), key(request));
        let input = Withdraw {
            institution: LEDGER_INSTITUTION,
            account,
            amount: Money::from_minor(cents).unwrap(),
        };
        let operation = self
            .bank
            .mutate(mutations::withdraw(input))
            .as_principal(&teller);
        let operation = operation.controls(controls).retain_operation().unwrap();
        let request = self.bank.request_on(&teller, &scope, None);
        let Advance::Completed(done) = operation.advance(&request, NonZeroUsize::new(20_000))
        else {
            panic!("the withdrawal posts");
        };
        let worth_query_host::facade::application_entry::WorthQuerySourceCompletion::Fresh {
            result,
            ..
        } = done.evidence()
        else {
            panic!("a fresh withdrawal answers its journal");
        };
        let journal = result.journal;
        done.close(&request)
            .unwrap_or_else(|_| panic!("the withdrawal closes"));
        journal
    }

    /// The teller reverses `journal` on `on`, or the serving branch.
    pub fn reverse(&self, journal: JournalEntryId, request: &str, on: Option<Branch>) -> Posted {
        let teller = self.principal(TELLER);
        let scope = request_scope();
        let mut controls = BankMutationControls::new(scope.clone(), key(request));
        if let Some(branch) = on {
            controls = controls.on_branch(branch);
        }
        let input = ReverseJournal {
            institution: LEDGER_INSTITUTION,
            journal,
            reason: ReversalReason::OperatorCorrection,
        };
        let operation = self
            .bank
            .mutate(mutations::reverse_journal(input))
            .as_principal(&teller);
        let operation = operation.controls(controls).retain_operation().unwrap();
        let request = self.bank.request_on(&teller, &scope, on);
        match operation.advance(&request, NonZeroUsize::new(20_000)) {
            Advance::Completed(done) => {
                done.close(&request)
                    .unwrap_or_else(|_| panic!("the reversal closes"));
                Posted::Committed
            }
            Advance::Refused { denial, .. } => Posted::Refused(format!("{denial:?}")),
            Advance::Terminal(stopped) => {
                Posted::Refused(format!("{:?}", stopped.native_outcome()))
            }
            Advance::Progress(_) => panic!("a reversal settles in one advance"),
        }
    }

    /// The serving branch's balance of `account`, as `owner` reads it.
    pub fn balance(&self, owner: usize, account: AccountId) -> i64 {
        let principal = self.principal(owner);
        let controls = BankReadControls::current(request_scope(), 1).unwrap();
        let published = self
            .bank
            .query(queries::account_summary(account))
            .as_principal(&principal)
            .controls(controls)
            .execute()
            .unwrap_or_else(|denied| panic!("the owner reads the account: {denied:?}"));
        let rows = published.into_rows();
        assert_eq!(rows.len(), 1);
        rows[0].current_balance().minor_units()
    }
}

pub fn named(name: &str) -> BranchName {
    BranchName::new(name).expect("a branch name")
}

fn principal_id(ordinal: usize) -> BankPrincipalId {
    BankPrincipalId::new(u64::try_from(ordinal).unwrap() + 1).unwrap()
}

fn seed(identities: &[DynamicIdentity]) -> (BankWorldSeed, AccountId, AccountId) {
    let mut builder = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
        .institution(LEDGER_INSTITUTION)
        .institution_cash_account(AccountId::new(CASH).unwrap(), LEDGER_INSTITUTION);
    for ordinal in 0..identities.len() {
        builder = builder.principal(principal_id(ordinal));
    }
    let snapshot = builder.build().expect("the ledger builds");
    let snapshot = create_personal(snapshot, principal_id(OWNER), "Owner", "owner");
    let snapshot = create_personal(snapshot, principal_id(NEIGHBOUR), "Neighbour", "neighbour");
    let owner_account = snapshot.primary_account(principal_id(OWNER)).unwrap();
    let neighbour_account = snapshot.primary_account(principal_id(NEIGHBOUR)).unwrap();
    let snapshot = fund(
        snapshot,
        LEDGER_INSTITUTION,
        owner_account,
        OPENING,
        "fund-owner",
    );
    let snapshot = fund(
        snapshot,
        LEDGER_INSTITUTION,
        neighbour_account,
        OPENING,
        "fund-neighbour",
    );
    let viewer = CustomerRole::Viewer;
    let snapshot = grant(
        snapshot,
        owner_account,
        principal_id(AUDITOR),
        viewer,
        "auditor-views",
    );
    let employees = [
        (TELLER, EmployeeRole::Teller),
        (AUDITOR, EmployeeRole::Auditor),
        (SUPERVISOR, EmployeeRole::Teller),
        (SUPERVISOR, EmployeeRole::Auditor),
        (SECOND_SUPERVISOR, EmployeeRole::Teller),
        (SECOND_SUPERVISOR, EmployeeRole::Auditor),
    ];
    let mut seed = BankWorldSeed::new(snapshot);
    for (assignment, (who, role)) in (1..).zip(employees) {
        seed = seed.employee(BankEmployeeAssignmentSeed::new(
            EmployeeAssignmentId::new(assignment).unwrap(),
            LEDGER_INSTITUTION,
            principal_id(who),
            role,
        ));
    }
    for (ordinal, identity) in identities.iter().enumerate() {
        let principal = BankPrincipalSeed::enabled(principal_id(ordinal), identity.external());
        seed = seed.principal(principal);
    }
    (seed, owner_account, neighbour_account)
}

/// A fresh directory for one ledger.
fn scratch(recipe: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("bank-branching-{recipe}-{}-{unique}", std::process::id());
    Path::new(&std::env::temp_dir()).join(name)
}
