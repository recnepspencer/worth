//! Media cost of ordinary local commits and of Home close, read through the
//! production media counter observer an application Home exposes. A
//! foreground commit is WAL-first: it appends its WAL frame, waits for the
//! WAL barrier its declared `StoreCommitDurability` names, and commits in
//! memory. It creates no file and performs no replacement and no directory
//! flush; the WAL append journals no recovery record because WAL reopen
//! verifies every frame itself. Checkpoint (here Home close) is the only
//! writer of data, manifest, root, selector and catalog files, and it writes
//! only what the published root reaches, so close cost does not grow with
//! the commits since the last checkpoint. Close never runs space
//! reclamation; the next maintenance checkpoint does. Elapsed time is
//! printed for the operator, never asserted.
use super::{commit, create_record};
use std::num::NonZeroU64;
use std::time::Instant;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_store_application::{MediaCounterObserver, MediaCounterSnapshot, StoreCommitDurability};

/// Media effects counted between two observer snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MediaCost {
    files_created: u64,
    full_syncs: u64,
    barrier_syncs: u64,
    directory_syncs: u64,
    replacements: u64,
    writes: u64,
}

impl MediaCost {
    fn between(before: MediaCounterSnapshot, after: MediaCounterSnapshot) -> Self {
        let writes = |snapshot: MediaCounterSnapshot| {
            snapshot.positioned_write_attempts() + snapshot.append_attempts()
        };
        assert_eq!(
            after.file_syncs() - before.file_syncs(),
            (after.full_syncs() - before.full_syncs())
                + (after.barrier_syncs() - before.barrier_syncs()),
            "every counted file flush has exactly one strength"
        );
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

/// Runs `step` and returns the media cost it caused.
fn measured(label: &str, observer: &MediaCounterObserver, step: impl FnOnce()) -> MediaCost {
    let before = observer.snapshot();
    let started = Instant::now();
    step();
    let elapsed = started.elapsed().as_millis();
    let cost = MediaCost::between(before, observer.snapshot());
    println!(
        "{label:<52} created={:>3} full={:>4} barrier={:>3} dir={:>4} renames={:>3} \
         writes={:>4} elapsed_ms={elapsed}",
        cost.files_created,
        cost.full_syncs,
        cost.barrier_syncs,
        cost.directory_syncs,
        cost.replacements,
        cost.writes,
    );
    cost
}

struct Costs {
    create: MediaCost,
    update: MediaCost,
    close: MediaCost,
}

/// Seeds `seed_rows` single-row commits on a fresh Directory World Home under
/// `durability`, checkpoints when `checkpointed` so close covers only the two
/// measured commits, measures one create and one update commit, then
/// measures Home close.
fn commit_then_close(
    seed_rows: usize,
    durability: StoreCommitDurability,
    checkpointed: bool,
) -> Costs {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("flush-cost");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let opening = home_opening::request(
        &location,
        crate::workload::runtime_builder(crate::schema_transition::SOURCE),
    )
    .with_commit_durability(durability);
    let home = world_home::open(opening, &execution)
        .unwrap_or_else(|refusal| panic!("open Directory World Home: {refusal:?}"));
    drop(home.bootstrap_root(&execution));
    let observer = home.home.storage().media_counter_observer();
    let runtime = home.home.relational().runtime();
    let mut seeded: Vec<EntityId> = Vec::with_capacity(seed_rows);
    for row in 0..seed_rows {
        let batch = create_record(row, 1, 64);
        seeded.extend(commit(runtime, &execution, &main, batch).entities());
    }
    if checkpointed {
        home.home.checkpoint(&execution).expect("Home checkpoint");
    }
    let uncovered = if checkpointed { 2 } else { seed_rows + 2 };
    let label = format!("{durability:?} {seed_rows} rows");
    let create = measured(&format!("create commit ({label})"), &observer, || {
        commit(runtime, &execution, &main, create_record(seed_rows, 1, 64));
    });
    let update = measured(&format!("update commit ({label})"), &observer, || {
        commit(
            runtime,
            &execution,
            &main,
            crate::batches::update(seeded[0], 50_000),
        );
    });
    let close = measured(
        &format!("close after {uncovered} uncovered commits ({label})"),
        &observer,
        || crate::durable_run::world::close(home, &execution),
    );
    Costs {
        create,
        update,
        close,
    }
}

/// One WAL-first commit: one WAL append plus exactly the WAL flush its policy
/// names. No file is created, replaced or directory-flushed.
fn assert_wal_first(what: &str, cost: MediaCost, wal_full: u64, wal_barrier: u64) {
    assert_eq!(
        cost,
        MediaCost {
            files_created: 0,
            full_syncs: wal_full,
            barrier_syncs: wal_barrier,
            directory_syncs: 0,
            replacements: 0,
            writes: 1,
        },
        "{what} departs from the WAL-first commit cost"
    );
}

#[test]
fn local_commits_flush_only_the_wal_and_home_close_publishes_the_committed_root() {
    let strict = commit_then_close(20, StoreCommitDurability::StrictFullSync, true);
    assert_wal_first("strict create after 20 rows", strict.create, 1, 0);
    assert_wal_first("strict update after 20 rows", strict.update, 1, 0);
    let larger = commit_then_close(60, StoreCommitDurability::StrictFullSync, true);
    assert_wal_first("strict create after 60 rows", larger.create, 1, 0);
    assert_wal_first("strict update after 60 rows", larger.update, 1, 0);
    let barrier = commit_then_close(20, StoreCommitDurability::BarrierSync, true);
    assert_wal_first("barrier create after 20 rows", barrier.create, 0, 1);
    assert_wal_first("barrier update after 20 rows", barrier.update, 0, 1);
    let interval = StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(1_000).expect("nonzero interval"),
    };
    let deferred = commit_then_close(20, interval, true);
    assert_wal_first(
        "checkpoint-sync create after 20 rows",
        deferred.create,
        0,
        0,
    );
    assert_wal_first(
        "checkpoint-sync update after 20 rows",
        deferred.update,
        0,
        0,
    );
    // Close checkpoints the committed root. Under policies that never ask
    // for a barrier, a barrier flush could only come from checkpoint
    // publication, which always flushes `Full`; under `BarrierSync` the commits
    // Home close itself makes still flush their WAL at `Barrier`.
    for close in [strict.close, larger.close, barrier.close, deferred.close] {
        assert!(
            close.replacements > 0,
            "close publishes the committed root: {close:?}"
        );
    }
    for close in [strict.close, larger.close, deferred.close] {
        assert_eq!(
            close.barrier_syncs, 0,
            "checkpoint publication flushes `Full`: {close:?}"
        );
    }
    assert_eq!(
        strict.close.replacements, larger.close.replacements,
        "close cost after a checkpoint does not grow with rows committed before it"
    );
    // Close runs no space reclamation (repack, evacuation, retirement): it
    // replaces only what its Home checkpoint and the committed root's
    // publication do. Before #608 slice 4 the reclaim passes after the close
    // checkpoint added four more replacements.
    for close in [strict.close, larger.close, barrier.close, deferred.close] {
        assert_eq!(
            close.replacements, 8,
            "close replaces only its checkpoint's catalog and selectors: {close:?}"
        );
    }
    // Close journals a constant number of recovery obligations: one per
    // checkpoint candidate stream and one per catalog replacement. The root
    // collapse's frame writes (new artifacts, fresh arena extents and
    // candidate writebacks) journal none, since no durable root reads their
    // bytes before the collapse's own catalog replacement. Measured (debug,
    // 20 rows): with a record per appended checkpoint record created=126..136
    // full=129..139 dir=212..222; with a record per collapse frame write
    // created=58..64 full=61..67 dir=76..82; now created=27..31 full=30..33
    // dir=12. What remains is the collapse's ~23 artifacts, two checkpoint
    // candidates, four records, close's own two WAL flushes and the arena
    // flush.
    for close in [strict.close, barrier.close, deferred.close] {
        assert_close_within(close, CloseCeiling::TWENTY_ROWS);
    }
    assert_close_within(larger.close, CloseCeiling::SIXTY_ROWS);
    assert_eq!(
        strict.close.directory_syncs, larger.close.directory_syncs,
        "close's directory flushes do not grow with the frames it writes"
    );
}

/// The media a close may spend, with room for the few frames by which a
/// close's layout varies between runs.
#[derive(Debug, Clone, Copy)]
struct CloseCeiling {
    files_created: u64,
    full_syncs: u64,
    directory_syncs: u64,
}

impl CloseCeiling {
    /// Measured: created=27..31 full=30..33 dir=12.
    const TWENTY_ROWS: Self = Self {
        files_created: 34,
        full_syncs: 36,
        directory_syncs: 12,
    };
    /// Measured: created=30..33 full=33..36 dir=12; with a record per
    /// collapse frame write, created=83 full=86 dir=116.
    const SIXTY_ROWS: Self = Self {
        files_created: 36,
        full_syncs: 39,
        directory_syncs: 12,
    };
}

fn assert_close_within(close: MediaCost, ceiling: CloseCeiling) {
    assert!(
        close.files_created <= ceiling.files_created
            && close.full_syncs <= ceiling.full_syncs
            && close.directory_syncs <= ceiling.directory_syncs,
        "close journals a constant number of obligations: {close:?} within {ceiling:?}"
    );
}

/// Close collapses every uncovered WAL-first commit into one published root
/// and writes only the frames that root reaches: a copy of a manifest path,
/// a root manifest or a tail generation a later commit superseded is never
/// written. Close after 22 uncovered commits therefore creates no more files
/// than close after a checkpoint and 2 commits, where writing every staged
/// generation would add about ten files per commit. Pre-#608 per-commit
/// publication created up to 106 files on this close; that bound holds too.
#[test]
fn close_writes_only_what_the_collapsed_root_reaches() {
    let uncovered = commit_then_close(20, StoreCommitDurability::StrictFullSync, false);
    let checkpointed = commit_then_close(20, StoreCommitDurability::StrictFullSync, true);
    assert!(
        uncovered.close.files_created <= checkpointed.close.files_created + 8,
        "close after 22 commits costs about what close after 2 does: {:?} vs {:?}",
        uncovered.close,
        checkpointed.close
    );
    assert!(
        uncovered.close.files_created <= 106,
        "close after 22 uncovered commits stays within per-commit publication cost: {:?}",
        uncovered.close
    );
}
