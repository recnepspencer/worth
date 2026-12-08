//! Warm one-row commit stages over live-row and untouched-schema growth.
use super::{commit_one, measure, populate, report, CommitSample, Edit, Sampling};
use worth_execution::{
    CancellationToken, ExecutionAuthority, ExecutionAuthorityConfig, ExecutionRequest,
};

const SMALL: usize = 1_000;
const LARGE: usize = 10_000;
const FEW_KINDS: u32 = 5;
const MANY_KINDS: u32 = 50;
const SCALES: [(usize, u32); 4] = [
    (SMALL, FEW_KINDS),
    (LARGE, FEW_KINDS),
    (SMALL, MANY_KINDS),
    (LARGE, MANY_KINDS),
];

/// Release stage profile (p50/p95 wall time is meaningful only in `--release`):
/// `cargo test --locked --release -p worth-court-relational-certification warm_one_row_commit_stage_profile -- --ignored --nocapture`.
/// Set `WORTH_RELATIONAL_LATENCY_ONLY` to omit allocation tracking. Set
/// `WORTH_RELATIONAL_INTERLEAVE_SCALES` to rotate short measurement windows
/// across scales, so each scale sees the same run-wide load and temperature drift.
#[test]
#[ignore = "release-only timing profile; run with --release --nocapture"]
fn warm_one_row_commit_stage_profile() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let authority = ExecutionAuthority::try_construct(ExecutionAuthorityConfig {
        max_workers: std::num::NonZeroUsize::new(4).unwrap(),
        charged_memory_bytes: Some(1 << 32),
    })
    .unwrap();
    let lease = authority
        .request_lease(
            crate::leased_preparation::ordinary_context::lease_request_with_work(
                1 << 32,
                CancellationToken::new(),
                u64::MAX,
            ),
        )
        .unwrap();
    use worth_foundational::{DeterminismContract, ExecutionPosture, ExecutionRequestPolicy};
    let native_host = worth_execution::SerialRequest::from_policy(
        &ExecutionRequestPolicy::for_workers(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            std::num::NonZeroUsize::MIN,
        ),
        CancellationToken::new(),
        None,
    );
    let sampling = if std::env::var_os("WORTH_RELATIONAL_LATENCY_ONLY").is_some() {
        Sampling::LatencyOnly
    } else {
        Sampling::MeasuredAllocations
    };
    for (lane, execution, durable) in [
        (
            "native-unaccounted",
            ExecutionRequest::serial(&native_host),
            false,
        ),
        ("native-accounted", ExecutionRequest::serial(&host), false),
        ("leased-durable", ExecutionRequest::leased(&lease), true),
    ] {
        if std::env::var_os("WORTH_RELATIONAL_INTERLEAVE_SCALES").is_some() {
            profile_interleaved(&execution, lane, durable, sampling);
        } else {
            profile(&execution, lane, durable, sampling);
        }
    }
}

fn profile(execution: &ExecutionRequest<'_, '_>, lane: &str, durable: bool, sampling: Sampling) {
    for (rows, kinds) in SCALES {
        let populated = populate(execution, rows, kinds, durable);
        for edit in [Edit::Update, Edit::Create] {
            let samples = measure(execution, &populated, edit, 50, 400, sampling);
            report(
                &format!("{lane} rows={rows} untouched_kinds={kinds} {edit:?}"),
                &samples,
                sampling,
            );
        }
    }
}

fn profile_interleaved(
    execution: &ExecutionRequest<'_, '_>,
    lane: &str,
    durable: bool,
    sampling: Sampling,
) {
    const WARMUP: usize = 50;
    const WINDOWS: usize = 20;
    const WINDOW_WARMUP: usize = 4;
    const SAMPLES: usize = 20;
    let populations = SCALES.map(|(rows, kinds)| populate(execution, rows, kinds, durable));
    for edit in [Edit::Update, Edit::Create] {
        let mut results = SCALES.map(|_| Vec::with_capacity(WINDOWS * SAMPLES));
        for population in &populations {
            for ordinal in 0..WARMUP {
                commit_one(execution, population, edit, ordinal, sampling);
            }
        }
        for window in 0..WINDOWS {
            let first_ordinal = WARMUP + window * (WINDOW_WARMUP + SAMPLES);
            for offset in 0..SCALES.len() {
                let index = (window + offset) % SCALES.len();
                let population = &populations[index];
                for ordinal in first_ordinal..first_ordinal + WINDOW_WARMUP {
                    commit_one(execution, population, edit, ordinal, sampling);
                }
                results[index].extend(
                    (first_ordinal + WINDOW_WARMUP..first_ordinal + WINDOW_WARMUP + SAMPLES)
                        .map(|ordinal| commit_one(execution, population, edit, ordinal, sampling)),
                );
            }
        }
        for ((rows, kinds), samples) in SCALES.into_iter().zip(results) {
            report(
                &format!("{lane} rows={rows} untouched_kinds={kinds} {edit:?}"),
                &samples,
                sampling,
            );
        }
    }
}

/// A full page cycle (64 commits) includes both page births and AVL rebalances.
fn allocation_totals(samples: &[CommitSample]) -> [usize; 3] {
    let total = |pick: fn(&CommitSample) -> usize| samples.iter().map(pick).sum();
    [
        total(|s| s.validate.allocations),
        total(|s| s.prepare.allocations),
        total(|s| s.publish.allocations),
    ]
}

#[test]
fn warm_one_row_commit_allocations_are_delta_bounded() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let measurements = SCALES.map(|(rows, kinds)| {
        let populated = populate(execution, rows, kinds, false);
        [Edit::Update, Edit::Create].map(|edit| {
            allocation_totals(&measure(
                execution,
                &populated,
                edit,
                32,
                64,
                Sampling::MeasuredAllocations,
            ))
        })
    });
    for (axis, small, large) in [
        ("rows with few types", 0, 1),
        ("rows with many types", 2, 3),
        ("types with few rows", 0, 2),
        ("types with many rows", 1, 3),
    ] {
        for (edit, (small, large)) in [Edit::Update, Edit::Create]
            .into_iter()
            .zip(measurements[small].into_iter().zip(measurements[large]))
        {
            for ((stage, small), large) in ["validate", "prepare", "publish"]
                .into_iter()
                .zip(small)
                .zip(large)
            {
                assert!(small > 0, "{edit:?} {stage} must be measured");
                assert!(
                    large * 10 <= small * 11,
                    "{edit:?} {stage} allocations grew with {axis}: {small} -> {large}"
                );
            }
        }
    }
}
