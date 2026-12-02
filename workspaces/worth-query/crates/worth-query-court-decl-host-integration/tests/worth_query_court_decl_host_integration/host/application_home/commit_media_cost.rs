//! Media cost of one ordinary local Query mutation on a real Directory Home,
//! counted through the Home's own Store media observer across the full
//! Query, World, Relational and Store stack. A plain local mutation commits
//! its World open, Relational canonical commit and World occurrence as one
//! Home commit unit: one WAL member and exactly the WAL flush its declared
//! `StoreCommitDurability` names. It creates no file, flushes no directory
//! and replaces nothing; checkpoint alone writes data and root files.
use super::pending_support::{balance, scope, set};
use super::*;
use fixture::{schema::HomeIdentitySchema, HomeProgram};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationMutationOutcome,
    storage::{MediaCounterObserver, MediaCounterSnapshot, StoreCommitDurability},
    WorthQueryApplicationHome,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MediaCost {
    pub(super) files_created: u64,
    pub(super) full_syncs: u64,
    pub(super) barrier_syncs: u64,
    pub(super) directory_syncs: u64,
    pub(super) replacements: u64,
    pub(super) writes: u64,
}

impl MediaCost {
    pub(super) fn between(before: MediaCounterSnapshot, after: MediaCounterSnapshot) -> Self {
        let writes = |snapshot: MediaCounterSnapshot| {
            snapshot.positioned_write_attempts() + snapshot.append_attempts()
        };
        Self {
            files_created: after.created_files() - before.created_files(),
            full_syncs: after.full_syncs() - before.full_syncs(),
            barrier_syncs: after.barrier_syncs() - before.barrier_syncs(),
            directory_syncs: after.directory_syncs() - before.directory_syncs(),
            replacements: after.replacements() - before.replacements(),
            writes: writes(after) - writes(before),
        }
    }
}

pub(super) fn open(
    durability: StoreCommitDurability,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> WorthQueryApplicationHome<HomeIdentitySchema, HomeProgram> {
    let request = fixture::request(
        fixture::location(),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    )
    .with_commit_durability(durability);
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .expect("the real bootstrap execution opens")
        .unwrap_or_else(|refused| panic!("fresh Directory Home: {refused:?}"))
}

/// Commits one warm-up mutation, then measures two ordinary mutations.
fn measured_mutations(durability: StoreCommitDurability) -> [MediaCost; 2] {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open(durability, execution);
    let observer: MediaCounterObserver = home
        .storage()
        .media_counter_observer()
        .expect("a Directory Home serves Store media");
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
    commit(0x6d65_6469, 8);
    let costs = [(0x6d65_6470, 9), (0x6d65_6471, 10)].map(|(key, value)| {
        let before = observer.snapshot();
        let started = Instant::now();
        commit(key, value);
        let elapsed_ms = started.elapsed().as_secs_f64() * 1e3;
        let cost = MediaCost::between(before, observer.snapshot());
        println!("{durability:?} local Home mutation: {cost:?} elapsed_ms={elapsed_ms:.2}");
        cost
    });
    assert_eq!(balance(runtime, &live), 10);
    costs
}

fn assert_one_wal_member(what: &str, costs: [MediaCost; 2], full: u64, barrier: u64) {
    for cost in costs {
        assert_eq!(
            cost,
            MediaCost {
                files_created: 0,
                full_syncs: full,
                barrier_syncs: barrier,
                directory_syncs: 0,
                replacements: 0,
                writes: 1,
            },
            "{what}: a plain local Home mutation is one WAL member"
        );
    }
}

#[test]
fn plain_local_home_mutation_is_one_wal_member_under_each_commit_durability() {
    assert_one_wal_member(
        "StrictFullSync",
        measured_mutations(StoreCommitDurability::StrictFullSync),
        1,
        0,
    );
    assert_one_wal_member(
        "BarrierSync",
        measured_mutations(StoreCommitDurability::BarrierSync),
        0,
        1,
    );
    let interval = std::num::NonZeroU64::new(1_000).expect("nonzero interval");
    assert_one_wal_member(
        "CheckpointSync",
        measured_mutations(StoreCommitDurability::CheckpointSync { interval }),
        0,
        0,
    );
}
