//! Heap allocations of a warm ordinary local mutation on a real Directory
//! Home. Install-time meaning is built once: the installed mutation operation
//! is reused by its installed schema, and Signal's built-in resource policy
//! registry is frozen once per process, so neither is rebuilt per commit.
use super::commit_media_cost::open;
use super::pending_support::{scope, set};
use super::*;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationMutationOutcome, storage::StoreCommitDurability,
};
use worth_query_testkit_host::facade::host::commit_cost::measure_allocations;

/// A warm commit measures ~12,100 allocations here. Rebuilding its three
/// operation installations (~1,700) or its two built-in policy registries
/// (~1,480) per commit, as before reuse, exceeds this ceiling (15,273 measured).
const WARM_COMMIT_ALLOCATIONS: u64 = 12_800;

#[test]
fn warm_local_mutation_stays_under_its_allocation_ceiling() {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let interval = std::num::NonZeroU64::new(1_000).expect("nonzero interval");
    let home = open(
        StoreCommitDurability::CheckpointSync { interval },
        execution,
    );
    let runtime = home.runtime();
    let (_, live) = scope();
    let commit = |key: u64, value: u64| {
        let outcome = set(runtime, &live, key, value).expect("ordinary local mutation");
        assert!(
            matches!(
                outcome,
                WorthQueryApplicationMutationOutcome::Committed { .. }
            ),
            "one genuine ordinary commit: {outcome:?}"
        );
    };
    commit(0x7761_726d, 8);
    commit(0x7761_726e, 9);
    let ((), warm) = measure_allocations(|| commit(0x7761_726f, 10));
    assert!(
        warm.alloc_count <= WARM_COMMIT_ALLOCATIONS,
        "warm local mutation allocated {warm:?}, ceiling {WARM_COMMIT_ALLOCATIONS}"
    );
}
