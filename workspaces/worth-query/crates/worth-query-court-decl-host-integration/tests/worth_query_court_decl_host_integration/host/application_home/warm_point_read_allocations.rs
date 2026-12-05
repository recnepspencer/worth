//! Allocation scaling and receipts for repeated canonical point reads.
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
    WorthQueryApplicationHome, WorthQueryApplicationHomeCheckpointLimits,
    WorthQueryMaintenanceExecutionMode,
};
use worth_query_testkit_host::facade::host::commit_cost::{measure_allocations, AllocDelta};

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

pub(super) fn open_seeded(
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
    .with_commit_durability(StoreCommitDurability::CheckpointSync { interval })
    .with_checkpoint_limits(
        WorthQueryApplicationHomeCheckpointLimits::default()
            .with_maintenance_mode(WorthQueryMaintenanceExecutionMode::SynchronousOnCommit),
    );
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .expect("bootstrap execution opens")
    .unwrap_or_else(|refused| panic!("fresh Directory Home: {refused:?}"));

    if prior_checkpoints > 0 {
        let (_cancel, live) = scope();
        let mut previous = None;
        for index in 1..=prior_checkpoints as u64 {
            let outcome = set(home.runtime(), &live, 0x6930_0000 + index, 7 + index)
                .expect("ordinary mutation before checkpoint");
            assert!(matches!(
                outcome,
                WorthQueryApplicationMutationOutcome::Committed { .. }
            ));
            let completed = super::sustained_commits::checkpoint(&home, &execution);
            let progress = (completed.generation(), completed.covered().0);
            if let Some((generation, covered)) = previous {
                assert!(progress.0 > generation);
                assert!(progress.1 > covered);
            }
            previous = Some(progress);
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
    // Warm the installed binding and graph review before measuring.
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
fn warm_point_read_allocations_scale_flat_with_rows_and_checkpoints() {
    // The 10k-row bootstrap seed publishes in one commit, as the parity probe's does.
    let lease = checkpoint_capture::lease(1 << 30);
    let execution = worth_execution::ExecutionRequest::leased(&lease);

    let small = open_seeded(1_000, 1, execution);
    let alloc_1k = measure_warm_read(&small, "account-500", 7 * 500);

    let large = open_seeded(10_000, 1, execution);
    let alloc_10k = measure_warm_read(&large, "account-5000", 7 * 5000);

    let checkpointed = open_seeded(1_000, 10, execution);
    let alloc_10cp = measure_warm_read(&checkpointed, "account-500", 7 * 500);

    println!("Directory point-read allocations: 1k rows={alloc_1k:?}, 10k rows={alloc_10k:?}, 10× history={alloc_10cp:?}");
    assert!(alloc_1k.alloc_count > 0);
    assert!(
        alloc_1k.alloc_bytes <= 56 * 1024,
        "one point read must not allocate a residency directory for each snapshot consultation: {alloc_1k:?}"
    );
    for scaled in [alloc_10k, alloc_10cp] {
        assert!(
            scaled.alloc_count * 10 <= alloc_1k.alloc_count * 11,
            "10× row or checkpoint growth: base={alloc_1k:?}, scaled={scaled:?}"
        );
        assert!(
            scaled.alloc_bytes * 10 <= alloc_1k.alloc_bytes * 11,
            "10× row or checkpoint growth: base={alloc_1k:?}, scaled={scaled:?}"
        );
    }
}

#[test]
fn warm_point_read_receipt_matches_first_read() {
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
        .query(fixture::balance_query::AccountRead(
            "account-001".to_owned(),
        ))
        .execute()
        .expect("cold first point read");
    let warm = request
        .query(fixture::balance_query::AccountRead(
            "account-001".to_owned(),
        ))
        .execute()
        .expect("repeated point read");

    assert_eq!(warm.rows(), cold.rows());
    let cold_receipt = cold.receipt().inspect();
    let warm_receipt = warm.receipt().inspect();
    assert_eq!(warm_receipt.query_identity(), cold_receipt.query_identity());
    assert_eq!(
        warm_receipt.parameter_binding_identity(),
        cold_receipt.parameter_binding_identity()
    );
    assert_eq!(warm_receipt.result_count(), cold_receipt.result_count());
    assert_eq!(warm_receipt.basis().branch(), cold_receipt.basis().branch());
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
