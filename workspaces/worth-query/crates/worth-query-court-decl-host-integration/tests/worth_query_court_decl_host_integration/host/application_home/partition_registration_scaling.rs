//! An ordinary registration that creates one account in the seeded rows'
//! existing partition of a real Directory Home allocates the same amount
//! whether that partition holds a thousand or ten thousand rows: publication
//! proves the created record's shared layout keys present at the newest prior
//! holder instead of searching every older record.
use super::pending_support::scope;
use super::warm_session_run_scaling::open_with_rows;
use super::*;
use worth_query_testkit_host::facade::host::commit_cost::measure_allocations;

/// The fewest allocations of the measured registrations after `rows` rows.
fn warm_registration_allocations(rows: u64) -> u64 {
    let lease = checkpoint_capture::lease(1 << 30);
    let home = open_with_rows(rows, worth_execution::ExecutionRequest::leased(&lease));
    let (_, live) = scope();
    let principal = identity::inspection_authentication::authenticate(
        home.runtime().runtime().installed_schema(),
        &live,
    );
    let session = home.session(principal);
    let open = |id: u64| {
        let committed = session
            .run(fixture::native_mutation::OpenAccountNumber(id))
            .unwrap_or_else(|refused| panic!("ordinary registration: {refused:?}"));
        assert_eq!(*committed.result(), id, "one genuine registration");
    };
    // The first registration brings the layout's keys into the partition.
    open(rows + 1);
    open(rows + 2);
    (rows + 3..rows + 8)
        .map(|id| measure_allocations(|| open(id)).1.alloc_count)
        .min()
        .expect("measured registrations")
}

#[test]
fn registration_allocations_do_not_grow_with_partition_rows() {
    let small = warm_registration_allocations(1_000);
    let large = warm_registration_allocations(10_000);
    assert!(small > 0, "the allocation window observed the registration");
    assert!(
        large * 100 <= small * 115,
        "ten times the partition rows grew registration allocations from {small} to {large}"
    );
}
