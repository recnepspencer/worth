//! Allocation slope of plain commits on Directory Home across retained
//! histories behind real checkpoints and a cold reopen.
use super::pending_support::{balance, scope};
use super::single_wal_member::commit;
use super::*;
use worth_query_host::facade::{
    storage::StoreCommitDurability, ApplicationHomeCheckpointDenial as Store,
    WorthQueryApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial as Checkpoint,
    WorthQueryApplicationHomeCheckpointLimits, WorthQueryMaintenanceExecutionMode,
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
    let home = open(&location, execution, false);
    let mut next = 1;
    let mut previous = None;
    for _ in 0..checkpoints {
        for _ in 0..commits_per_checkpoint {
            commit(&home, next, next);
            next += 1;
        }
        let completed = checkpoint(&home, &execution);
        if let Some((generation, covered)) = previous {
            assert!(completed.generation() > generation);
            assert_eq!(completed.covered().0 - covered, commits_per_checkpoint);
        }
        previous = Some((completed.generation(), completed.covered().0));
    }
    drop(home);
    let home = open(&location, execution, true);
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

fn open(
    location: &std::path::Path,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    reopening: bool,
) -> Home {
    // Keep maintenance on the invoking thread so a measured checkpoint never
    // races a second capture of the same Home. The normal due policy still runs.
    let limits = WorthQueryApplicationHomeCheckpointLimits::default()
        .with_maintenance_mode(WorthQueryMaintenanceExecutionMode::SynchronousOnCommit);
    let request = fixture::request_with_initializer(
        location.to_path_buf(),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::new(AtomicUsize::new(0)),
        move |_, graph, schema| {
            assert!(!reopening, "an existing Home never replays its initializer");
            fixture::schema::seed(graph, schema)
        },
    )
    .with_commit_durability(StoreCommitDurability::StrictFullSync)
    .with_checkpoint_limits(limits);
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .expect("the real bootstrap execution opens")
        .unwrap_or_else(|refused| {
            super::reopening::opening_failed("allocation slope Home", &refused)
        })
}

pub(super) fn checkpoint(
    home: &Home,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> WorthQueryApplicationHomeCheckpoint {
    for _ in 0..100 {
        let result = match home.checkpoint(execution) {
            Ok(completed) => return completed,
            Err(Checkpoint::Directory(cause)) => *cause,
            Err(cause) => panic!("checkpoint refused: {cause:?}"),
        };
        match result {
            // The coverage receipt is durable even when subsequent artifact
            // reclamation cannot finish within this checkpoint.
            Store::Reclamation { completed, .. } => return completed,
            Store::RecoveryRequired(_)
            | Store::WorldReadmission(WorldReadmissionDenial::Medium(
                WorldDurableMediumDenial::PublicationBusy,
            )) => match home.checkpoint_port().unwrap().settle(execution) {
                Ok(completed) | Err(Store::Reclamation { completed, .. }) => return completed,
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
