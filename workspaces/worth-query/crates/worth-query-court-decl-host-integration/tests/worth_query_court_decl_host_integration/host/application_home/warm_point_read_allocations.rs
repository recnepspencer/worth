//! Heap allocation ceiling, 10x row & checkpoint scale invariance, and
//! on-demand deferred evidence fidelity for the warm point-read fast path
//! (Issue #693, governed by `proofs/lean/warm_point_read/`).
use super::pending_support::{scope, set};
use super::*;
use fixture::schema::{Account, AccountIdentity, HomeIdentitySchema, HomeRecords};
use worth_query_decl::facade::application_schema::fragment::{self, FieldSelection};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationMutationOutcome,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
    storage::StoreCommitDurability,
    WorthQueryApplicationHome,
};
use worth_query_testkit_host::facade::host::commit_cost::{measure_allocations, AllocDelta};

/// Constitutional ceiling for a warm standing point read (`Issue #693`).
const WARM_POINT_READ_MAX_ALLOCS: u64 = 30;
const WARM_POINT_READ_MAX_BYTES: u64 = 4_096;

fn bind_extra_accounts(
    graph: &mut WorthQueryPrimaryGraphBootstrap<HomeIdentitySchema>,
    count: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for id in 2..=count {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                fragment::entity(HomeRecords, Account),
                WorthQueryApplicationEntityKey::new(format!("scale-row-{id}")).unwrap(),
            )
            .field(
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
                format!("account-{id:03}"),
            )
            .field(
                FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
                7 * id,
            ),
        )?;
    }
    Ok(())
}

fn open_seeded(
    rows: u64,
    prior_checkpoints: usize,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> WorthQueryApplicationHome<HomeIdentitySchema, fixture::HomeProgram> {
    let interval = std::num::NonZeroU64::new(1_000).expect("nonzero interval");
    let request = fixture::request_with_initializer(
        fixture::location(),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::new(AtomicUsize::new(0)),
        move |_phase, graph, schema| {
            fixture::schema::seed(graph, schema)?;
            bind_extra_accounts(graph, rows)
        },
    )
    .with_commit_durability(StoreCommitDurability::CheckpointSync { interval });
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .expect("bootstrap execution opens")
    .unwrap_or_else(|refused| panic!("fresh Directory Home: {refused:?}"));

    if prior_checkpoints > 0 {
        let (_cancel, live) = scope();
        for index in 1..=prior_checkpoints as u64 {
            let outcome = set(home.runtime(), &live, 0x6930_0000 + index, 7 + index)
                .expect("ordinary mutation before checkpoint");
            assert!(matches!(
                outcome,
                WorthQueryApplicationMutationOutcome::Committed { .. }
            ));
            home.checkpoint(&execution).expect("checkpoint succeeds");
        }
    }
    home
}

fn measure_warm_read(
    home: &WorthQueryApplicationHome<HomeIdentitySchema, fixture::HomeProgram>,
    account: &str,
    expected_balance: u64,
) -> AllocDelta {
    let runtime = home.runtime();
    let (_cancel, live) = scope();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        &live,
    );
    let request = runtime.request(&principal, &live);
    // Warm up the standing admission cache (cold first read + one warm hit).
    for _ in 0..2 {
        let warmup = request
            .query(fixture::balance_query::AccountRead(account.to_owned()))
            .execute()
            .expect("warm-up point read succeeds");
        assert_eq!(warmup.rows(), &[expected_balance]);
    }
    let key = account.to_owned();
    let (result, delta) = measure_allocations(|| {
        request
            .query(fixture::balance_query::AccountRead(key))
            .execute()
            .expect("measured warm point read succeeds")
    });
    assert_eq!(result.rows(), &[expected_balance]);
    delta
}

#[test]
fn warm_point_read_stays_under_ceiling_and_scales_flat_with_rows_and_checkpoints() {
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);

    let small = open_seeded(100, 0, execution);
    let alloc_100 = measure_warm_read(&small, "account-050", 7 * 50);

    let large = open_seeded(1_000, 0, execution);
    let alloc_1000 = measure_warm_read(&large, "account-500", 7 * 500);

    let checkpointed = open_seeded(100, 10, execution);
    let alloc_10cp = measure_warm_read(&checkpointed, "account-050", 7 * 50);

    for (label, delta) in [
        ("100 rows / 0 cp", alloc_100),
        ("1000 rows / 0 cp", alloc_1000),
        ("100 rows / 10 cp", alloc_10cp),
    ] {
        assert!(
            delta.alloc_count > 0 && delta.alloc_count <= WARM_POINT_READ_MAX_ALLOCS,
            "{label}: warm point read allocated {delta:?}, ceiling {WARM_POINT_READ_MAX_ALLOCS} allocs"
        );
        assert!(
            delta.alloc_bytes <= WARM_POINT_READ_MAX_BYTES,
            "{label}: warm point read allocated {delta:?}, ceiling {WARM_POINT_READ_MAX_BYTES} bytes"
        );
    }

    // 10x row scaling and 0 -> 10 checkpoint scaling must stay flat (<= 1.10x).
    assert!(
        alloc_1000.alloc_count * 10 <= alloc_100.alloc_count * 11,
        "10x row growth must stay <= 1.10x: 100={alloc_100:?}, 1000={alloc_1000:?}"
    );
    assert!(
        alloc_10cp.alloc_count * 10 <= alloc_100.alloc_count * 11,
        "10 checkpoints must stay <= 1.10x: 0cp={alloc_100:?}, 10cp={alloc_10cp:?}"
    );
}

#[test]
fn warm_point_read_deferred_evidence_matches_cold_read_on_inspection() {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_seeded(10, 0, execution);
    let runtime = home.runtime();
    let (_cancel, live) = scope();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        &live,
    );
    let request = runtime.request(&principal, &live);

    let cold = request
        .query(fixture::balance_query::AccountRead("account-001".to_owned()))
        .execute()
        .expect("cold first point read");
    let warm = request
        .query(fixture::balance_query::AccountRead("account-001".to_owned()))
        .execute()
        .expect("warm standing point read");

    assert_eq!(warm.rows(), cold.rows());
    let cold_receipt = cold.receipt().inspect();
    let warm_receipt = warm.receipt().inspect();
    assert_eq!(warm_receipt.query_identity(), cold_receipt.query_identity());
    assert_eq!(
        warm_receipt.parameter_binding_identity(),
        cold_receipt.parameter_binding_identity()
    );
    assert_eq!(warm_receipt.result_count(), cold_receipt.result_count());
    assert_eq!(
        warm_receipt.basis().branch(),
        cold_receipt.basis().branch()
    );
    assert_eq!(
        warm_receipt.basis().version(),
        cold_receipt.basis().version()
    );
    assert!(
        warm_receipt.basis().snapshot() > cold_receipt.basis().snapshot(),
        "warm point reads must preserve monotonic snapshot ids"
    );
    assert!(warm_receipt.terminal_resources_released());
    assert_eq!(
        warm_receipt.observation().is_some(),
        cold_receipt.observation().is_some()
    );
    assert_eq!(warm.observed_sources().len(), cold.observed_sources().len());
    assert_eq!(
        warm.result_set_observation().is_some(),
        cold.result_set_observation().is_some()
    );
}
