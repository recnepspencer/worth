//! A warm ordinary `session.run` on a real Directory Home allocates the same
//! amount whether the Home holds ten or a hundred times as many rows: its
//! automatic key seed, preparation and commit touch the changed row and the
//! branch head, never a row-count-sized structure.
use super::pending_support::scope;
use super::*;
use fixture::schema::{Account, AccountIdentity, HomeIdentitySchema, HomeRecords};
use worth_query_decl::facade::application_schema::fragment::{self, FieldSelection};
use worth_query_host::facade::{
    primary_graph::{WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed},
    storage::StoreCommitDurability,
};
use worth_query_testkit_host::facade::host::commit_cost::measure_allocations;

pub(super) type Home =
    worth_query_host::facade::WorthQueryApplicationHome<HomeIdentitySchema, fixture::HomeProgram>;

pub(super) fn open_with_rows(
    rows: u64,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let interval = std::num::NonZeroU64::new(1_000).expect("nonzero interval");
    let request = fixture::request_with_initializer(
        fixture::location(),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::new(AtomicUsize::new(0)),
        move |_, graph, schema| {
            fixture::schema::seed(graph, schema)?;
            for id in 2..=rows {
                graph.bind_entity(
                    WorthQueryApplicationEntitySeed::new(
                        fragment::entity(HomeRecords, Account),
                        WorthQueryApplicationEntityKey::new(format!("scaling-row-{id}")).unwrap(),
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
        },
    )
    .with_commit_durability(StoreCommitDurability::CheckpointSync { interval });
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .expect("the real bootstrap execution opens")
        .unwrap_or_else(|refused| panic!("seeded Directory Home: {refused:?}"))
}

/// The fewest allocations of `measured` warm `session.run` commits.
fn warm_session_run_allocations(rows: u64) -> u64 {
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let home = open_with_rows(rows, worth_execution::ExecutionRequest::leased(&lease));
    let (_, live) = scope();
    let principal = identity::inspection_authentication::authenticate(
        home.runtime().runtime().installed_schema(),
        &live,
    );
    let session = home.session(principal);
    let commit = |balance: u64| {
        let committed = session
            .run(fixture::native_mutation::SetAccountBalance {
                account: "account-001".to_owned(),
                balance,
            })
            .unwrap_or_else(|refused| panic!("ordinary session commit: {refused:?}"));
        assert_eq!(*committed.result(), balance, "one genuine ordinary commit");
    };
    commit(100);
    commit(101);
    (102..107)
        .map(|balance| measure_allocations(|| commit(balance)).1.alloc_count)
        .min()
        .expect("measured commits")
}

#[test]
fn warm_session_run_allocations_do_not_grow_with_row_count() {
    let small = warm_session_run_allocations(64);
    let large = warm_session_run_allocations(640);
    assert!(small > 0, "the allocation window observed the commit");
    assert!(
        large * 10 <= small * 11,
        "ten times the rows grew warm session.run allocations from {small} to {large}"
    );
}
