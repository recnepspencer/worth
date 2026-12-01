//! A Directory Home bootstrap seed of ten thousand rows, bound without any
//! explicit `commit_seed_batch`, opens, serves an ordinary commit, closes
//! gracefully and reopens with every seeded row and the edit readable and
//! further commits admitted. The final seed flush commits principals, relations
//! and anchored rows first and then commits relation-free rows in bounded
//! batches, so no single canonical commit has to carry the whole seed.
use super::correction_material::program::{sized_request, Home};
use super::correction_material::undeclared_aftermath::{edit_label, read_open_account_label};
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture as label;

const SEEDED_ACCOUNTS: usize = 10_000;

fn open_seeded(
    location: std::path::PathBuf,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    extra_accounts: usize,
) -> Home {
    // The desktop default execution policy, not the test kit's 8,000,000-unit
    // ordinary allocation: the first identity lookup on the reopened Home
    // faults its index from cold storage, and work is charged per byte read.
    let world = identity::world_resources()
        .with_execution_policy(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
    with_bootstrap_advancement_from_request(execution, |phase| {
        sized_request(location, extra_accounts, world).open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("seeded Directory Home: {refused:?}"))
}

fn assert_account_exists(home: &Home, account_identity: &str) {
    let request = WorthQueryRequestScope::new(
        Some(Instant::now() + Duration::from_secs(120)),
        WorthQueryCancellationSource::new().token(),
        worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let graph = home.runtime().runtime();
    let selected = graph
        .with_host_advancement(|phase| graph.on_branch(graph.current_world()).select(&phase))
        .expect("host advancement opens")
        .expect("seeded current branch selects");
    graph
        .with_host_advancement(|phase| {
            selected.resolve_entity(
                &phase,
                select_field::<_, _, _, String, _, _>(
                    label::ExecutionRecords,
                    label::Account,
                    label::AccountPolicy,
                    "AccountIdentity",
                ),
                account_identity.to_owned(),
                &request,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
        })
        .expect("host advancement opens")
        .unwrap_or_else(|denial| {
            panic!("seeded account {account_identity} should be resolvable: {denial:?}")
        });
}

/// Bytes of the Home's WAL family directory.
fn wal_bytes(location: &std::path::Path) -> u64 {
    std::fs::read_dir(location.join("families").join("wal"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok().filter(|meta| meta.is_file()))
        .map(|meta| meta.len())
        .sum()
}

fn assert_seeded(home: &Home) {
    let publication = home.runtime().runtime().publication();
    assert_eq!(publication.policy_entity_count(), SEEDED_ACCOUNTS + 1);
    assert_eq!(publication.policy_relation_count(), 1);
    for key in [
        "account-1",
        "seeded-account-0",
        "seeded-account-5000",
        "seeded-account-9999",
    ] {
        assert_account_exists(home, key);
    }
}

#[test]
fn ten_thousand_row_seed_without_explicit_batches_closes_and_reopens_a_serving_directory_home() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(1 << 30);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let started = Instant::now();
    let home = open_seeded(location.clone(), execution, SEEDED_ACCOUNTS);
    println!(
        "{SEEDED_ACCOUNTS} seeded accounts opened in {:?}; WAL bytes {}",
        started.elapsed(),
        wal_bytes(&location)
    );
    assert_seeded(&home);
    assert_eq!(read_open_account_label(&home), "primary");
    drop(edit_label(
        &home,
        "after-seed".to_owned(),
        "label-after-seed",
    ));
    assert_eq!(read_open_account_label(&home), "after-seed");
    let started = Instant::now();
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("seeded close: {refused:?}"))
        .reclaim();
    println!(
        "seeded Home closed in {:?}; WAL bytes at reopen {}",
        started.elapsed(),
        wal_bytes(&location)
    );
    // The initializer never runs for an existing Home.
    let started = Instant::now();
    let home = open_seeded(location.clone(), execution, 0);
    println!("seeded Home reopened in {:?}", started.elapsed());
    assert_seeded(&home);
    assert_eq!(read_open_account_label(&home), "after-seed");
    drop(edit_label(
        &home,
        "after-reopen".to_owned(),
        "label-after-reopen",
    ));
    assert_eq!(read_open_account_label(&home), "after-reopen");
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("reopened close: {refused:?}"))
        .reclaim();
}
