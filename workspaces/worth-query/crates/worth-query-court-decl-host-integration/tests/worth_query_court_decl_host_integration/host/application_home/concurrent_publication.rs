//! Contending calls on one Directory Home must leave every attempt settled.
use super::{checkpoint_capture, fixture, identity, pending_support, reopening};
use fixture::{
    balance_query::AccountRead,
    native_mutation::{BalanceDenialBinding, OpenAccount, OpenAccountNumber},
    schema::{
        Account, AccountIdentity, ExternalMapping, HomeIdentitySchema, IdentityBinding, Principal,
    },
    HomeProgram,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Barrier,
    },
};
use worth_query_decl::facade::application_schema::{
    ApplicationAbilityRef, ApplicationBindingContext, ApplicationPrincipalBindingRef,
    U64ApplicationValueBinding,
};
use worth_query_host::facade::{
    application_contribution::with_bootstrap_advancement_from_request,
    application_entry::WorthQueryApplicationRequestMutationDenial as RequestDenial,
    application_installation::ApplicationBuildIdentity,
    branches::{BranchAuthorization, BranchDenial, BranchName, ProductRevision},
    eligibility::WorthQueryEligibilityQuestion,
    primary_graph::{
        WorthQueryApplicationIdempotencyResolutionDenialKind as KeyDenial,
        WorthQueryApplicationUncommitted as Uncommitted,
    },
    WorthQueryApplicationHome, WorthQueryHostSession, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial, WorthQueryUserFacingRefusal,
};

type Home = WorthQueryApplicationHome<HomeIdentitySchema, HomeProgram>;
type Session<'home> = WorthQueryHostSession<'home, HomeIdentitySchema, HomeProgram>;

const WRITERS: u64 = 6;
const READERS: usize = 2;
const WAVES: u64 = 16;

#[test]
fn contending_directory_writes_reads_and_branches_survive_cold_reopen() {
    let location = fixture::location();
    let initialized = Arc::new(AtomicUsize::new(0));
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open(location.clone(), &initialized, execution);
    let session = session(&home);
    let main = session.branch();
    let seed = session.branches().observe(main).expect("observe main");

    for wave in 0..WAVES {
        contend(&session, wave, seed.revision());
    }
    drop(session);
    home.close(&execution)
        .unwrap_or_else(|cause| panic!("close after contention: {cause:?}"))
        .reclaim();

    let home = open(location, &initialized, execution);
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    {
        let reopened = self::session(&home);
        let branches = reopened.branches();
        for wave in 0..WAVES {
            let name = branch_name(wave);
            let branch = branches
                .branch(&name)
                .unwrap()
                .expect("the fork survived reopen");
            assert_eq!(branch.name(), name.as_str());
            assert_eq!(
                branch.commit_generation(),
                seed.commit_generation() + 1,
                "the fork comes from the requested revision"
            );
            for writer in 0..WRITERS {
                let id = account_id(wave, writer);
                assert_eq!(
                    reopened
                        .query(AccountRead(format!("account-{id:03}")))
                        .unwrap(),
                    [7 * id]
                );
            }
        }
    }
    home.close(&execution)
        .unwrap_or_else(|cause| panic!("close reopened Home: {cause:?}"))
        .reclaim();
}

fn contend(session: &Session<'_>, wave: u64, seed: ProductRevision) {
    let start = Barrier::new(WRITERS as usize + READERS + 1);
    let name = branch_name(wave);
    let (writes, branch) = std::thread::scope(|threads| {
        let start = &start;
        let name = &name;
        let writers: Vec<_> = (0..WRITERS)
            .map(|writer| {
                threads.spawn(move || {
                    let id = account_id(wave, writer);
                    start.wait();
                    (id, session.run(OpenAccountNumber(id)))
                })
            })
            .collect();
        let readers: Vec<_> = (0..READERS)
            .map(|_| {
                threads.spawn(move || {
                    start.wait();
                    for _ in 0..WRITERS {
                        let rows = session.query(AccountRead("account-001".to_owned()));
                        assert_eq!(
                            rows.expect("the seed remains readable while writers contend"),
                            [7]
                        );
                    }
                })
            })
            .collect();
        let branch = threads.spawn(move || {
            start.wait();
            session
                .branches()
                .create_branch(session.branch(), name, seed)
                .map_err(Box::new)
        });
        let writes: Vec<_> = writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect();
        for reader in readers {
            reader.join().unwrap();
        }
        (writes, branch.join().unwrap())
    });
    let retries: Vec<_> = writes
        .into_iter()
        .filter_map(|(id, result)| classify_write(id, result))
        .collect();
    let branch = match branch {
        Ok(entry) => entry,
        Err(cause) => {
            assert!(
                matches!(cause.as_ref(), BranchDenial::Moved) || cause.user_summary().retryable(),
                "branch {name:?}: {cause:?}"
            );
            session
                .branches()
                .create_branch(session.branch(), &name, seed)
                .unwrap_or_else(|cause| panic!("branch {name:?} after contention: {cause:?}"))
        }
    };
    assert_eq!(branch.name(), name.as_str());
    for id in retries {
        let receipt = session
            .run(OpenAccountNumber(id))
            .unwrap_or_else(|cause| panic!("account {id} after contention: {cause:?}"));
        assert_eq!(*receipt.result(), id);
    }
}

fn classify_write(
    id: u64,
    result: Result<WorthQuerySessionCommit<u64>, WorthQuerySessionRunDenial<()>>,
) -> Option<u64> {
    match result {
        Ok(receipt) => {
            assert_eq!(*receipt.result(), id);
            None
        }
        Err(cause) => {
            let summary = match &cause {
                WorthQuerySessionRunDenial::Request(request) => {
                    assert!(
                        !matches!(request.as_ref(), RequestDenial::Idempotency(denial)
                            if denial.kind() == KeyDenial::ProviderUnavailable),
                        "account {id}: {cause:?}"
                    );
                    request.user_summary()
                }
                WorthQuerySessionRunDenial::Uncommitted(outcome) => {
                    if let Uncommitted::ProductUnpublished(effects) = outcome.as_ref() {
                        panic!(
                            "account {id}: {cause:?}, before-effect refusal: {:?}",
                            effects.before_effect_refusal()
                        );
                    }
                    assert!(
                        matches!(
                            outcome.as_ref(),
                            Uncommitted::ProductPreparationRefused(_)
                                | Uncommitted::ProductStale(_)
                                | Uncommitted::NoEffect(_)
                                | Uncommitted::Stale(_)
                                | Uncommitted::Denied(_)
                        ),
                        "account {id}: {cause:?}"
                    );
                    outcome.user_summary()
                }
                _ => panic!("account {id}: {cause:?}"),
            };
            assert!(summary.retryable(), "account {id}: {cause:?}");
            Some(id)
        }
    }
}

fn account_id(wave: u64, writer: u64) -> u64 {
    2 + wave * WRITERS + writer
}

fn branch_name(wave: u64) -> BranchName {
    BranchName::new(&format!("draft-{wave}")).unwrap()
}

fn session(home: &Home) -> Session<'_> {
    let principal = identity::inspection_authentication::authenticate(
        home.runtime().runtime().installed_schema(),
        &pending_support::scope().1,
    );
    home.session(principal)
}

fn open(
    location: PathBuf,
    initialized: &Arc<AtomicUsize>,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let request = fixture::request(
        location,
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::clone(initialized),
        Arc::default(),
    )
    .with_branch_authorization(BranchAuthorization::reading(owns_seed()).creating(owns_seed()));
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .unwrap()
        .unwrap_or_else(|cause| reopening::opening_failed("concurrent Directory Home", &cause))
}

struct BranchContext;

impl ApplicationBindingContext<HomeIdentitySchema> for BranchContext {
    type PrincipalBinding = IdentityBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = BalanceDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.host.home.account-branch.v1";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        HomeIdentitySchema,
        IdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        IdentityBinding::reference()
    }
}

fn owns_seed() -> WorthQueryEligibilityQuestion<
    HomeIdentitySchema,
    BranchContext,
    OpenAccount,
    impl worth_query_decl::facade::application_schema::fragment::RecordSelection<Value = String>,
> {
    WorthQueryEligibilityQuestion::new(
        BranchContext,
        ApplicationAbilityRef::<HomeIdentitySchema, OpenAccount, Account>::from_schema_identifiers(
            "OpenFixtureAccount",
            "Account",
        ),
        AccountIdentity::NUMBER,
        "account-001".to_owned(),
    )
}
