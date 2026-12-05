//! The WORTH side of the parity schema: the `commit_media_cost` Directory Home
//! program (`HomeIdentitySchema`) seeded with `rows` accounts, each the logical
//! SQLite row `(id INTEGER PRIMARY KEY, balance INTEGER NOT NULL, label TEXT
//! NOT NULL)` with `label = account-{id:03}` and initial `balance = 7 * id`.
//! Row 1 is the fixture's own `account-001` seed (balance 7), the only row the
//! fixture's `SetAccountBalance` handler updates. Reads select by the
//! equality-queryable label, the program's only point-lookup path.
use std::sync::{atomic::AtomicUsize, Arc, Mutex};
use std::time::{Duration, Instant};
use worth_query_decl::facade::application_schema::fragment::{self, FieldSelection};
use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
    },
    application_contribution::with_bootstrap_advancement_from_request,
    application_entry::{WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestExt},
    application_installation::ApplicationBuildIdentity,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
    runtime::ExecutionAllocationPolicy,
    storage::{MediaCounterObserver, StoreCommitDurability},
    WorthQueryApplicationHome, WorthQueryApplicationHomeCheckpointLimits,
};
use worth_query_testkit_host::facade::host::{
    application_home as fixture, application_runtime_surface as identity,
};

use fixture::schema::{Account, AccountIdentity, HomeIdentitySchema, HomeRecords};
use worth_query_testkit_host::facade::host::commit_cost::{measure_allocations, AllocDelta};

pub(crate) type Home = WorthQueryApplicationHome<HomeIdentitySchema, fixture::HomeProgram>;

pub(crate) fn label(id: u64) -> String {
    format!("account-{id:03}")
}

pub(crate) const fn initial_balance(id: u64) -> u64 {
    7 * id
}

/// Seeds rows `first..=last` beyond the fixture's own row 1.
fn bind_rows(
    graph: &mut WorthQueryPrimaryGraphBootstrap<HomeIdentitySchema>,
    first: u64,
    last: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for id in first..=last {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                fragment::entity(HomeRecords, Account),
                WorthQueryApplicationEntityKey::new(format!("parity-row-{id}")).unwrap(),
            )
            .field(
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
                label(id),
            )
            .field(
                FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
                initial_balance(id),
            ),
        )?;
    }
    Ok(())
}

/// One timed seed batch committed during bootstrap.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SeedBatch {
    pub(crate) elapsed: Duration,
    pub(crate) allocations: AllocDelta,
}

/// Opens a fresh Directory Home of `rows` accounts. With `timed_batch`, the
/// `rows` accounts are committed as one seed batch first and `timed_batch`
/// further accounts are then committed as one measured seed batch.
pub(crate) fn create(
    location: std::path::PathBuf,
    durability: StoreCommitDurability,
    checkpoint_limits: WorthQueryApplicationHomeCheckpointLimits,
    rows: u64,
    timed_batch: Option<(u64, Arc<Mutex<Option<SeedBatch>>>)>,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let request = fixture::request_with_initializer(
        location,
        build(),
        Arc::new(AtomicUsize::new(0)),
        move |phase, graph, schema| {
            fixture::schema::seed(graph, schema)?;
            bind_rows(graph, 2, rows)?;
            let Some((batch, slot)) = timed_batch else {
                return Ok(());
            };
            graph.commit_seed_batch(phase)?;
            let started = Instant::now();
            let (committed, allocations) = measure_allocations(|| {
                bind_rows(graph, rows + 1, rows + batch)?;
                graph.commit_seed_batch(phase)
            });
            let elapsed = started.elapsed();
            committed?;
            *slot.lock().unwrap() = Some(SeedBatch {
                elapsed,
                allocations,
            });
            Ok(())
        },
    )
    .with_commit_durability(durability)
    .with_checkpoint_limits(checkpoint_limits);
    open_request(request, execution)
}

/// Reopens an existing Directory Home; its initializer never runs.
pub(crate) fn reopen(
    location: std::path::PathBuf,
    durability: StoreCommitDurability,
    checkpoint_limits: WorthQueryApplicationHomeCheckpointLimits,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let request = fixture::request_with_initializer(
        location,
        build(),
        Arc::new(AtomicUsize::new(0)),
        |_, _, _| unreachable!("an existing Home never reruns its initializer"),
    )
    .with_commit_durability(durability)
    .with_checkpoint_limits(checkpoint_limits);
    open_request(request, execution)
}

fn build() -> ApplicationBuildIdentity {
    ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap()
}

fn open_request(
    request: worth_query_host::facade::WorthQueryApplicationHomeRequest<
        'static,
        HomeIdentitySchema,
        fixture::HomeProgram,
    >,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .expect("the bootstrap execution opens")
        .unwrap_or_else(|refused| panic!("parity Directory Home: {refused:?}"))
}

pub(crate) fn media(home: &Home) -> MediaCounterObserver {
    home.storage()
        .media_counter_observer()
        .expect("a Directory Home serves Store media")
}

pub(crate) fn scope() -> (WorthQueryCancellationSource, WorthQueryRequestScope) {
    let cancellation = WorthQueryCancellationSource::new();
    let scope = WorthQueryRequestScope::new(
        None,
        cancellation.token(),
        WorthQueryAdmissionClock::system(),
    );
    (cancellation, scope)
}

/// Commits `balance` to row 1 as one ordinary local mutation.
pub(crate) fn update(home: &Home, scope: &WorthQueryRequestScope, key: u64, balance: u64) {
    let runtime = home.runtime();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        scope,
    );
    let outcome = runtime
        .request(&principal, scope)
        .advanced()
        .mutate(fixture::native_mutation::SetAccountBalance {
            account: label(1),
            balance,
        })
        .without_source()
        .idempotency(&key)
        .execute_in_program(runtime, ExecutionAllocationPolicy::SystemAllocation)
        .expect("ordinary local mutation");
    assert!(
        matches!(
            outcome,
            WorthQueryApplicationMutationOutcome::Committed { .. }
        ),
        "one genuine ordinary commit: {outcome:?}"
    );
}

/// Opens account `id` (`label(id)`, balance `initial_balance(id)`) as one
/// ordinary local mutation creating into the seeded rows' partition.
pub(crate) fn open_account(home: &Home, scope: &WorthQueryRequestScope, key: u64, id: u64) {
    let runtime = home.runtime();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        scope,
    );
    let outcome = runtime
        .request(&principal, scope)
        .advanced()
        .mutate(fixture::native_mutation::OpenAccountNumber(id))
        .without_source()
        .idempotency(&key)
        .execute_in_program(runtime, ExecutionAllocationPolicy::SystemAllocation)
        .expect("ordinary registration");
    assert!(
        matches!(
            outcome,
            WorthQueryApplicationMutationOutcome::Committed { .. }
        ),
        "one genuine ordinary registration: {outcome:?}"
    );
}

/// A warm Host session acting as the parity principal on the active branch.
pub(crate) type Session<'home> = worth_query_host::facade::WorthQueryHostSession<
    'home,
    HomeIdentitySchema,
    fixture::HomeProgram,
>;

/// Opens the reusable session `session_run_update` commits through.
pub(crate) fn session<'home>(home: &'home Home, scope: &WorthQueryRequestScope) -> Session<'home> {
    let principal = identity::inspection_authentication::authenticate(
        home.runtime().runtime().installed_schema(),
        scope,
    );
    home.session(principal)
}

/// Commits `balance` to row 1 through `session.run` and its automatic key.
pub(crate) fn session_update(session: &Session<'_>, balance: u64) {
    let committed = session
        .run(fixture::native_mutation::SetAccountBalance {
            account: label(1),
            balance,
        })
        .unwrap_or_else(|refused| panic!("ordinary session commit: {refused:?}"));
    assert_eq!(*committed.result(), balance, "one genuine ordinary commit");
}

/// Reads row `id`'s balance through the public point query.
pub(crate) fn read(home: &Home, scope: &WorthQueryRequestScope, id: u64) -> u64 {
    let runtime = home.runtime();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        scope,
    );
    let result = runtime
        .request(&principal, scope)
        .query(fixture::balance_query::AccountRead(label(id)))
        .execute()
        .expect("point read");
    result.rows()[0]
}

/// FNV-1a over `(id LE, balance LE, label UTF-8)` for every row in id order;
/// the driver folds SQLite's `SELECT id, balance, label ORDER BY id` the same way.
pub(crate) fn checksum(rows: impl IntoIterator<Item = (u64, u64)>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for (id, balance) in rows {
        let label = label(id);
        let bytes = id
            .to_le_bytes()
            .into_iter()
            .chain(balance.to_le_bytes())
            .chain(label.bytes());
        for byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// Reads every row back through the public point query and folds the checksum.
pub(crate) fn state_checksum(home: &Home, rows: u64) -> u64 {
    let (_cancellation, scope) = scope();
    checksum((1..=rows).map(|id| (id, read(home, &scope, id))))
}
