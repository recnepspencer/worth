//! Warm one-row commit stages stay delta-bounded from 1k to 10k live rows.
use super::{measure, populate, report, CommitSample, Edit};
use worth_execution::ExecutionRequest;

const SMALL: usize = 1_000;
const LARGE: usize = 10_000;

/// Release stage profile (p50/p95 wall time is meaningful only in `--release`):
/// `cargo test --release ... commit_cpu -- --ignored --nocapture`.
#[test]
#[ignore = "release-only timing profile; run with --release --nocapture"]
fn warm_one_row_commit_stage_profile() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    for rows in [SMALL, LARGE] {
        let populated = populate(execution, rows);
        for edit in [Edit::Update, Edit::Create] {
            let samples = measure(execution, &populated, edit, 50, 400);
            report(&format!("rows={rows} {edit:?}"), &samples);
        }
    }
}

/// Mean allocations per stage. A create fills its 32-slot page, so a full
/// page cycle (64 commits) averages page births and AVL rebalances alike in
/// both fixtures instead of sampling where one happens to land.
fn allocation_means(samples: &[CommitSample]) -> [usize; 3] {
    let mean = |pick: fn(&CommitSample) -> usize| {
        samples.iter().map(pick).sum::<usize>() / samples.len()
    };
    [
        mean(|s| s.validate.allocations),
        mean(|s| s.prepare.allocations),
        mean(|s| s.publish.allocations),
    ]
}

/// Heap allocations are deterministic for one warm edit; a hidden
/// `O(rows)` or `O(log2 rows)` path in any stage breaks the 1.10x bound.
#[test]
fn warm_one_row_commit_allocations_are_row_count_independent() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let small = populate(execution, SMALL);
    let large = populate(execution, LARGE);
    for edit in [Edit::Update, Edit::Create] {
        let small = allocation_means(&measure(execution, &small, edit, 32, 64));
        let large = allocation_means(&measure(execution, &large, edit, 32, 64));
        eprintln!("{edit:?} allocations validate/prepare/publish: {small:?} -> {large:?}");
        for ((stage, small), large) in ["validate", "prepare", "publish"]
            .into_iter()
            .zip(small)
            .zip(large)
        {
            assert!(small > 0, "{edit:?} {stage} must be measured");
            assert!(
                large * 10 <= small * 11,
                "{edit:?} {stage} allocations grew with live rows: {small} -> {large}"
            );
        }
    }
}
