//! Heap allocations of a warm ordinary local mutation on a real Directory
//! Home. Install-time meaning is built once: the installed mutation operation
//! and its validated mutation binding are reused by their installed schema,
//! and Signal's built-in resource policy registry is frozen once per process.
//! Execution scopes share their lease lineage and cancellation sources instead
//! of copying them, and reuse their thread's kernel state cells. Aspect and
//! field keys, field paths and mask paths share their text when cloned, and a
//! commit's request lane borrows an idle Signal state instead of building a
//! runtime and declaring a per-attempt node. Relational encodes each canonical
//! patch into one exactly sized buffer, shares branch names across identities,
//! snapshot keys, handles and basis descriptors, and reads projected kind
//! registrations by reference.
use super::commit_media_cost::open;
use super::pending_support::{scope, set};
use super::*;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationMutationOutcome, storage::StoreCommitDurability,
};
use worth_query_testkit_host::facade::host::commit_cost::measure_allocations;

/// A warm commit measures ~3,870 allocations here. Growing a fresh buffer per
/// locator, value and patch for each canonical patch encoding (~210), copying
/// the branch name with each snapshot key, handle, binding, identity or basis
/// descriptor clone (~390), cloning kind registrations per projected entity
/// (~75), copying key text on every key, path or mask clone (~1,400), building
/// a Signal runtime and declaring a per-attempt node for each request lane
/// (~440), copying each scope's lease lineage and cancellation tokens again
/// (~2,500), allocating a kernel state cell per scope (~400) or rebuilding the
/// mutation binding descriptor and principal binding on each lookup (~250)
/// exceeds this ceiling.
const WARM_COMMIT_ALLOCATIONS: u64 = 4_000;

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
    assert!(warm.alloc_count > 0, "the allocation window observed the commit");
    assert!(
        warm.alloc_count <= WARM_COMMIT_ALLOCATIONS,
        "warm local mutation allocated {warm:?}, ceiling {WARM_COMMIT_ALLOCATIONS}"
    );
}
