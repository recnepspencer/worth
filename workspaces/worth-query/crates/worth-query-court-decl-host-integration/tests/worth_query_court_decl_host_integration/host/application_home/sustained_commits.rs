//! A cleanly completed managed run is discharged with its release record, so a
//! Directory Home's managed-run ledger holds only the live run and a plain
//! commit allocates no more after many commits than before them. Before, every
//! commit left one row that each later commit cloned: about 31 more
//! allocations per commit per prior commit. The 2,000-commit sustained run is
//! the `--release` `worth_sqlite_parity_probe` `sustained_commits_tail` check.
use super::pending_support::{balance, scope};
use super::single_wal_member::{commit, open_at, reopen_at};
use super::*;
use worth_query_host::facade::storage::StoreCommitDurability;
use worth_query_testkit_host::facade::host::commit_cost::{
    allocation_probe_is_installed, measure_allocations,
};

/// Consecutive commits whose fewest allocations stand for one steady commit.
const WINDOW: u64 = 4;
/// Commits accumulated between the early and the late window: enough for the
/// old per-row growth (about 2,600 allocations) to exceed the 10% bar.
const ACCUMULATED: u64 = 80;

type Home = worth_query_host::facade::WorthQueryApplicationHome<
    fixture::schema::HomeIdentitySchema,
    fixture::HomeProgram,
>;

/// The fewest allocations among `WINDOW` consecutive commits from key `first`.
fn fewest_commit_allocations(home: &Home, first: u64) -> u64 {
    (first..first + WINDOW)
        .map(|key| measure_allocations(|| commit(home, key, key)).1.alloc_count)
        .min()
        .expect("a nonempty window")
}

#[test]
fn commit_allocations_and_the_run_ledger_stay_bounded_across_commits_and_reopen() {
    assert!(
        allocation_probe_is_installed(),
        "tracking global allocator must be installed"
    );
    let location = fixture::location();
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let interval = std::num::NonZeroU64::new(1_000).expect("nonzero interval");
    let home = open_at(
        &location,
        StoreCommitDurability::CheckpointSync { interval },
        execution,
    );
    (1..=8).for_each(|key| {
        commit(&home, key, key);
    });
    let early = fewest_commit_allocations(&home, 9);
    assert!(early > 0, "a real commit must record nonzero allocations");
    let late_first = 9 + WINDOW + ACCUMULATED;
    (9 + WINDOW..late_first).for_each(|key| {
        commit(&home, key, key);
    });
    let late = fewest_commit_allocations(&home, late_first);
    assert!(
        late <= early * 11 / 10 + 50,
        "a plain commit after {ACCUMULATED} more commits allocates {late} times, {early} before"
    );
    let runs = home.primary_graph().managed_run_obligations();
    assert!(runs.len() <= 1, "only the live run remains: {runs:?}");

    // Abandon without close: every acknowledged commit survives, the ended
    // incarnation's live run is the only row, and the Home keeps committing.
    let last = late_first + WINDOW - 1;
    drop(home);
    let home = reopen_at(&location, execution);
    let (_, live) = scope();
    assert_eq!(balance(home.runtime(), &live), last);
    let runs = home.primary_graph().managed_run_obligations();
    assert!(runs.len() <= 1, "reopen keeps only the ended run: {runs:?}");
    commit(&home, last + 1, last + 1);
    assert_eq!(balance(home.runtime(), &live), last + 1);
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("sustained Home closes: {refused:?}"))
        .reclaim();
}
