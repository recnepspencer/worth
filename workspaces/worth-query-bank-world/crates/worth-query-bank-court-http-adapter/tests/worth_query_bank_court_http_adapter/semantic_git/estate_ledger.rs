//! A real Bank Home seeded with estate cases for Semantic Git courts:
//! - Case 1 (`CONFLICT_ESTATE`) starts `PendingOpening` with verified notice,
//!   recognized executor, and completed release review, so concurrent branches
//!   can create a genuine `EstateCaseStatusField` field conflict.
//! - Case 2 (`WIRE_ESTATE`) starts `Open` with a `Reported` death notice, so
//!   `NotifyEstateDeath` emits a real provider-dispatch external effect over
//!   an installed `SpyTransport`.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bank_domain::estate::{
    DeathNoticeId, EstateAction, EstateCaseId, LegalAuthorityId, MandatoryReviewId,
};
use bank_domain::schema::{NotifyEstateDeath, OpenEstateCase, ReleaseEstate};
use bank_server::{
    mutations, open_bank_application_home, BankAuthenticatedPrincipal, BankIdentityRuntime,
    BankMutationControls,
};
use worth_query_bank_testkit_server::facade::ordinary_reads::fixture::proposals::key;
use worth_query_bank_testkit_server::facade::support::{
    authentication_configuration, local_principal, request_scope, DynamicIdentity,
};
use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance as Advance;
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::primary_graph::{
    WorthQueryExternalDispatchRequest, WorthQueryExternalEffectTransport,
    WorthQueryExternalTransportOutcome,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::publication::application_aftermath::WorthQueryPublishedExternalEffectFailure;
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation as Location, WorthQueryHomeCloseOptions,
};

mod seed;

pub const DECEASED: usize = 0;
pub const WIRE_DECEASED: usize = 1;
pub const TELLER: usize = 2;
pub const SUPERVISOR: usize = 3;
pub const SECOND_SUPERVISOR: usize = 4;
pub const EXECUTOR: usize = 5;
pub const REVIEWER: usize = 6;
pub const STRANGER: usize = 7;
const PRINCIPALS: usize = 8;

pub const CONFLICT_ESTATE: EstateCaseId = EstateCaseId::new(30).unwrap();
pub const WIRE_ESTATE: EstateCaseId = EstateCaseId::new(31).unwrap();
pub(super) const CONFLICT_NOTICE: DeathNoticeId = DeathNoticeId::new(60).unwrap();
pub(super) const WIRE_NOTICE: DeathNoticeId = DeathNoticeId::new(61).unwrap();
pub(super) const AUTHORITY: LegalAuthorityId = LegalAuthorityId::new(70).unwrap();
pub(super) const REVIEW: MandatoryReviewId = MandatoryReviewId::new(80).unwrap();

/// Records every outbound external-effect correlation that reaches the rail.
#[derive(Default)]
pub struct SpyTransport {
    sent: Mutex<Vec<[u8; 32]>>,
}

impl SpyTransport {
    pub fn dispatches(&self) -> Vec<[u8; 32]> {
        self.sent.lock().expect("spy lock").clone()
    }
}

impl WorthQueryExternalEffectTransport for SpyTransport {
    fn dispatch(
        &self,
        request: WorthQueryExternalDispatchRequest<'_>,
    ) -> WorthQueryExternalTransportOutcome {
        self.sent
            .lock()
            .expect("spy lock")
            .push(*request.correlation_token());
        WorthQueryExternalTransportOutcome::Acknowledged
    }
}

pub struct EstateLedger {
    pub bank: BankIdentityRuntime,
    pub spy: Arc<SpyTransport>,
    recipe: String,
    directory: Option<PathBuf>,
    identities: Vec<DynamicIdentity>,
}

/// Runs `check` on an estate ledger in memory, then on one in a directory.
pub fn on_each_medium(recipe: &str, check: impl Fn(EstateLedger)) {
    check(EstateLedger::open(
        recipe,
        None,
        Arc::new(SpyTransport::default()),
    ));
    let directory = scratch(recipe);
    check(EstateLedger::open(
        recipe,
        Some(directory.clone()),
        Arc::new(SpyTransport::default()),
    ));
    let _ = std::fs::remove_dir_all(directory);
}

impl EstateLedger {
    fn open(recipe: &str, directory: Option<PathBuf>, spy: Arc<SpyTransport>) -> Self {
        let identities = (0..PRINCIPALS)
            .map(|ordinal| DynamicIdentity::from_recipe(&format!("estate-{recipe}-{ordinal}")))
            .collect::<Vec<_>>();
        let location = directory
            .clone()
            .map_or(Location::MemoryOnly, Location::Directory);
        let bank = open_bank_application_home(location, seed::seed(&identities))
            .unwrap_or_else(|refused| panic!("the Estate Bank Home opens: {refused:?}"));
        bank.install_external_effect_transport(spy.clone())
            .expect("spy rail installs once");
        Self {
            bank,
            spy,
            recipe: recipe.to_owned(),
            directory,
            identities,
        }
    }

    pub fn reopened(self) -> Self {
        let Some(directory) = self.directory.clone() else {
            return self;
        };
        let home = self.bank.into_home().ok().expect("the ledger holds a Home");
        let policy = home
            .runtime()
            .runtime()
            .installed_execution_policy()
            .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
        let scope = request_scope();
        home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
            .unwrap_or_else(|refused| panic!("the estate ledger closes: {refused:?}"))
            .reclaim();
        Self::open(&self.recipe, Some(directory), self.spy)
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

    pub fn cut(&self, name: &str) -> Branch {
        let supervisor = self.principal(SUPERVISOR);
        let session = self.bank.branch_session(&supervisor).unwrap();
        let branches = session.branches();
        let main = session.branch();
        let head = branches.observe(main).expect("the serving head");
        branches
            .create_branch(main, &BranchName::new(name).unwrap(), head.revision())
            .expect("a branch at the head")
            .branch()
    }

    /// Transitions `CONFLICT_ESTATE` from `PendingOpening` to `Open`.
    pub fn open_conflict_case(&self, request: &str, on: Option<Branch>) {
        let actor = self.principal(SUPERVISOR);
        let scope = request_scope();
        let mut controls = BankMutationControls::new(scope.clone(), key(request));
        if let Some(branch) = on {
            controls = controls.on_branch(branch);
        }
        let intent = OpenEstateCase::try_from(EstateAction::OpenEstateCase {
            estate: CONFLICT_ESTATE,
            notice: CONFLICT_NOTICE,
        })
        .expect("open estate case intent");
        let operation = self
            .bank
            .mutate(mutations::open_estate_case(intent))
            .as_principal(&actor)
            .controls(controls)
            .retain_operation()
            .unwrap_or_else(|refused| panic!("open_estate_case constructs: {refused:?}"));
        let req = self.bank.request_on(&actor, &scope, on);
        let Advance::Completed(done) = operation.advance(&req) else {
            panic!("open_estate_case commits");
        };
        done.close_with_evidence(&req)
            .unwrap_or_else(|(_, cause)| panic!("open_estate_case closes: {cause:?}"));
    }

    /// Transitions `CONFLICT_ESTATE` from `Open` to `Released`.
    pub fn release_conflict_case(&self, request: &str, on: Option<Branch>) {
        let actor = self.principal(SUPERVISOR);
        let scope = request_scope();
        let mut controls = BankMutationControls::new(scope.clone(), key(request));
        if let Some(branch) = on {
            controls = controls.on_branch(branch);
        }
        let intent = ReleaseEstate::try_from(EstateAction::ReleaseEstate {
            estate: CONFLICT_ESTATE,
            executor: seed::principal_id(EXECUTOR),
            authority: AUTHORITY,
            review: REVIEW,
        })
        .expect("release estate intent");
        let operation = self
            .bank
            .mutate(mutations::release_estate(intent))
            .as_principal(&actor)
            .controls(controls)
            .retain_operation()
            .unwrap_or_else(|refused| panic!("release_estate constructs: {refused:?}"));
        let req = self.bank.request_on(&actor, &scope, on);
        let Advance::Completed(done) = operation.advance(&req) else {
            panic!("release_estate commits");
        };
        done.close_with_evidence(&req)
            .unwrap_or_else(|(_, cause)| panic!("release_estate closes: {cause:?}"));
    }

    /// Runs `NotifyEstateDeath` on `WIRE_ESTATE` on `on` (or main).
    pub fn notify_wire_death(
        &self,
        request: &str,
        on: Option<Branch>,
    ) -> Option<WorthQueryPublishedExternalEffectFailure> {
        let actor = self.principal(SUPERVISOR);
        let scope = request_scope();
        let mut controls = BankMutationControls::new(scope.clone(), key(request));
        if let Some(branch) = on {
            controls = controls.on_branch(branch);
        }
        let intent = NotifyEstateDeath::try_from(EstateAction::NotifyDeath {
            estate: WIRE_ESTATE,
            notice: WIRE_NOTICE,
            subject: seed::principal_id(WIRE_DECEASED),
        })
        .expect("notify death intent");
        let operation = self
            .bank
            .mutate(mutations::notify_estate_death(intent))
            .as_principal(&actor)
            .controls(controls)
            .retain_operation()
            .unwrap_or_else(|refused| panic!("notify_estate_death constructs: {refused:?}"));
        let req = self.bank.request_on(&actor, &scope, on);
        let Advance::Completed(done) = operation.advance(&req) else {
            panic!("notify_estate_death commits a dispatch outbox");
        };
        let closed = done
            .close_with_evidence(&req)
            .unwrap_or_else(|(_, cause)| panic!("notify_estate_death closes: {cause:?}"));
        let receipt = bank_server::BankClosedSourceCompletion::from_query(closed);
        let live = receipt.live_receipt().expect("a live commit receipt");
        assert!(live.co_committed_dispatch_outbox());
        live.external_dispatch_posture()
            .expect("an external dispatch was declared")
            .failure()
    }
}

fn scratch(recipe: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("bank-estate-sg-{recipe}-{}-{unique}", std::process::id());
    Path::new(&std::env::temp_dir()).join(name)
}
