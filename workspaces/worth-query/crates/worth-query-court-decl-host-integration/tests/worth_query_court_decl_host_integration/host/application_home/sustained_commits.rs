//! Allocation slope of plain commits on Directory Home across retained
//! histories behind real checkpoints and a cold reopen.
use super::pending_support::{balance, scope};
use super::single_wal_member::{commit, open_at, reopen_at};
use super::*;
use worth_query_host::facade::{
    storage::StoreCommitDurability, ApplicationHomeCheckpointDenial as Store,
    WorthQueryApplicationHomeCheckpointDenial as Checkpoint,
};
use worth_query_testkit_host::facade::host::commit_cost::{
    allocation_probe_is_installed, measure_allocations,
};
use worth_runtime_world::facade::{WorldDurableMediumDenial, WorldReadmissionDenial};

/// Consecutive commits whose fewest allocations stand for one steady commit.
const WINDOW: u64 = 4;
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
fn plain_commit_allocation_slope_survives_checkpoint_and_history_growth() {
    assert!(allocation_probe_is_installed());
    for checkpoints in [1, 10, 100] {
        let one = allocations_behind_checkpoints(checkpoints, 1);
        let ten = allocations_behind_checkpoints(checkpoints, 10);
        eprintln!("{checkpoints} checkpoints: {one} allocations at 1×, {ten} at 10×");
        assert!(
            ten * 10 <= one * 11,
            "{checkpoints} checkpoints: {one} allocations at 1×, {ten} at 10×"
        );
    }
}

fn allocations_behind_checkpoints(checkpoints: u64, commits_per_checkpoint: u64) -> u64 {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(&location, StoreCommitDurability::StrictFullSync, execution);
    let mut next = 1;
    for _ in 0..checkpoints {
        for _ in 0..commits_per_checkpoint {
            commit(&home, next, next);
            next += 1;
        }
        checkpoint(&home, &execution);
    }
    drop(home);
    let home = reopen_at(&location, execution);
    let (_, live) = scope();
    assert_eq!(balance(home.runtime(), &live), next - 1);
    let allocations = fewest_commit_allocations(&home, next);
    assert!(allocations > 0);
    assert!(home.primary_graph().managed_run_obligations().is_empty());
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("sustained Home closes: {refused:?}"))
        .reclaim();
    allocations
}

fn checkpoint(home: &Home, execution: &worth_execution::ExecutionRequest<'_, '_>) {
    for _ in 0..100 {
        let result = match home.checkpoint(execution) {
            Ok(_) => return,
            Err(Checkpoint::Directory(cause)) => *cause,
            Err(cause) => panic!("checkpoint refused: {cause:?}"),
        };
        match result {
            Store::RecoveryRequired(_)
            | Store::WorldReadmission(WorldReadmissionDenial::Medium(
                WorldDurableMediumDenial::PublicationBusy,
            )) => match home.checkpoint_port().unwrap().settle(execution) {
                Ok(_) => return,
                Err(
                    Store::NoPendingCheckpoint
                    | Store::RecoveryRequired(_)
                    | Store::WorldReadmission(WorldReadmissionDenial::Medium(
                        WorldDurableMediumDenial::PublicationBusy,
                    )),
                ) => std::thread::yield_now(),
                Err(cause) => panic!("checkpoint recovery refused: {cause:?}"),
            },
            cause => panic!("checkpoint refused: {cause:?}"),
        }
    }
    panic!("bounded checkpoint retries did not complete");
}
