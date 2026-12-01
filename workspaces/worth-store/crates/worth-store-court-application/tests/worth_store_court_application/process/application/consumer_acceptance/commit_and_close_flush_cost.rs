//! Media cost of ordinary local commits and of Home close, read through the
//! production media counter observer an application Home exposes. The court
//! pins the current flush mechanism exactly (files created, full and barrier
//! file flushes, directory flushes, replacements, writes) so a change to the
//! WAL or checkpoint flush path shows up as a counted difference, and it
//! measures whether close cost grows with the rows committed since the last
//! checkpoint. Elapsed time is printed for the operator, never asserted.
use super::{commit, create_record};
use std::time::Instant;
use worth_execution::ExecutionRequest;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_store_application::{MediaCounterObserver, MediaCounterSnapshot};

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

    const fn flushes(self) -> u64 {
        self.full_syncs + self.barrier_syncs + self.directory_syncs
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
        "{label:<28} created={:>3} full={:>4} barrier={:>3} dir={:>4} renames={:>3} \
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

struct CommitCosts {
    create: MediaCost,
    update: MediaCost,
}

/// Seeds `seed_rows` single-row commits on a fresh Directory World Home,
/// measures one create and one update commit, then measures Home close with
/// every commit since bootstrap still uncovered by a checkpoint.
fn commit_then_close(seed_rows: usize) -> (CommitCosts, MediaCost) {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("flush-cost");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let home = crate::durable_run::world::open(
        &location,
        crate::schema_transition::SOURCE,
        true,
        &execution,
    )
    .unwrap_or_else(|_| panic!("open Directory World Home"));
    let observer = home.home.storage().media_counter_observer();
    let runtime = home.home.relational().runtime();
    let mut seeded: Vec<EntityId> = Vec::with_capacity(seed_rows);
    for row in 0..seed_rows {
        let batch = create_record(row, 1, 64);
        seeded.extend(commit(runtime, &execution, &main, batch).entities());
    }
    let create = measured(
        &format!("create commit ({seed_rows} rows)"),
        &observer,
        || {
            commit(runtime, &execution, &main, create_record(seed_rows, 1, 64));
        },
    );
    let update = measured(
        &format!("update commit ({seed_rows} rows)"),
        &observer,
        || {
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(seeded[0], 50_000),
            );
        },
    );
    let close = measured(&format!("close ({seed_rows} rows)"), &observer, || {
        crate::durable_run::world::close(home, &execution);
    });
    (CommitCosts { create, update }, close)
}

/// The pinned shape of one measured step. Exact full-sync counts can vary by
/// ±2 across runs depending on extent/segment allocation layout for random
/// IDs, so full syncs are bounded while every other counter is pinned exactly
/// relative to them.
struct Baseline {
    full_syncs: std::ops::RangeInclusive<u64>,
    directory_syncs_over_full: u64,
    writes_over_full: u64,
    replacements: u64,
}

impl Baseline {
    fn assert_matches(&self, what: &str, cost: MediaCost) {
        assert!(
            self.full_syncs.contains(&cost.full_syncs)
                && cost.barrier_syncs == 0
                && cost.directory_syncs == cost.full_syncs + self.directory_syncs_over_full
                && cost.writes == cost.full_syncs + self.writes_over_full
                && cost.replacements == self.replacements
                && cost.files_created <= cost.full_syncs
                && cost.full_syncs - cost.files_created <= 2,
            "{what} departs from the pre-#608 flush baseline: {cost:?}"
        );
    }
}

/// Pre-#608: each commit creates and full-flushes one file per artifact it
/// writes, flushes three more directories than files, and publishes through
/// three replacements. The file count already grows with uncheckpointed rows.
const COMMIT_AFTER_20_ROWS: Baseline = Baseline {
    full_syncs: 18..=24,
    directory_syncs_over_full: 3,
    writes_over_full: 1,
    replacements: 3,
};
const COMMIT_AFTER_60_ROWS: Baseline = Baseline {
    full_syncs: 20..=28,
    directory_syncs_over_full: 3,
    writes_over_full: 1,
    replacements: 3,
};
/// Pre-#608: close checkpoints every uncovered commit with its own file and
/// directory flushes, so its cost is `O(commits since the last checkpoint)`.
const CLOSE_AFTER_22_COMMITS: Baseline = Baseline {
    full_syncs: 96..=106,
    directory_syncs_over_full: 59,
    writes_over_full: 53,
    replacements: 7,
};
const CLOSE_AFTER_62_COMMITS: Baseline = Baseline {
    full_syncs: 174..=188,
    directory_syncs_over_full: 135,
    writes_over_full: 129,
    replacements: 7,
};

#[test]
fn local_commit_and_home_close_media_flush_costs_match_the_pinned_baseline() {
    let (small_commits, small_close) = commit_then_close(20);
    let (large_commits, large_close) = commit_then_close(60);
    COMMIT_AFTER_20_ROWS.assert_matches("create commit after 20 rows", small_commits.create);
    COMMIT_AFTER_20_ROWS.assert_matches("update commit after 20 rows", small_commits.update);
    COMMIT_AFTER_60_ROWS.assert_matches("create commit after 60 rows", large_commits.create);
    COMMIT_AFTER_60_ROWS.assert_matches("update commit after 60 rows", large_commits.update);
    CLOSE_AFTER_22_COMMITS.assert_matches("close after 22 commits", small_close);
    CLOSE_AFTER_62_COMMITS.assert_matches("close after 62 commits", large_close);
    let extra_commits = 40;
    assert!(
        large_close.flushes() - small_close.flushes() > 4 * extra_commits,
        "close flushes grow with the commits since the last checkpoint: {small_close:?} vs {large_close:?}"
    );
}
