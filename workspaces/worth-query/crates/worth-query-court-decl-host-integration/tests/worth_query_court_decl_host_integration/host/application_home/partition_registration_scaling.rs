//! An ordinary registration that creates one account in the seeded rows'
//! existing partition of a real Directory Home allocates the same amount
//! whether that partition holds a thousand or ten thousand rows: publication
//! proves the created record's shared layout keys present at the newest prior
//! holder instead of searching every older record.
use super::pending_support::scope;
use super::warm_session_run_scaling::open_with_rows;
use super::*;
use worth_query_host::facade::{
    application_entry::{WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestExt},
    runtime::ExecutionAllocationPolicy,
};
use worth_query_testkit_host::facade::host::commit_cost::measure_allocations;

/// The fewest allocations of the measured registrations after `rows` rows.
fn warm_registration_allocations(rows: u64) -> u64 {
    let lease = checkpoint_capture::lease(1 << 30);
    let home = open_with_rows(rows, worth_execution::ExecutionRequest::leased(&lease));
    let (_, live) = scope();
    let runtime = home.runtime();
    let principal = identity::inspection_authentication::authenticate(
        runtime.runtime().installed_schema(),
        &live,
    );
    let open = |id: u64| {
        let outcome = runtime
            .request(&principal, &live)
            .advanced()
            .mutate(fixture::native_mutation::OpenAccountNumber(id))
            .without_source()
            .idempotency(&id)
            .execute_in_program(runtime, ExecutionAllocationPolicy::SystemAllocation)
            .expect("ordinary registration");
        assert!(
            matches!(
                outcome,
                WorthQueryApplicationMutationOutcome::Committed { .. }
            ),
            "one genuine registration: {outcome:?}"
        );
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
