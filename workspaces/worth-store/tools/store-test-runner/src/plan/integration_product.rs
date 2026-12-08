//! Court selections generated from the applied court plan. Categories are prefixes.
use super::TestExecutionUnit;
use std::path::Path;

pub(super) fn scenario(shard: Option<(usize, usize)>, root: &Path) -> Vec<TestExecutionUnit> {
    units(
        "scenario",
        &["ordinary", "process", "determinism"],
        shard,
        root,
    )
}
pub(super) fn ui(shard: Option<(usize, usize)>, root: &Path) -> Vec<TestExecutionUnit> {
    units("ui", &["compile_fail"], shard, root)
}
pub(super) fn formal(shard: Option<(usize, usize)>, root: &Path) -> Vec<TestExecutionUnit> {
    units("formal", &["oracle"], shard, root)
}
pub(super) fn cost(shard: Option<(usize, usize)>, root: &Path) -> Vec<TestExecutionUnit> {
    units("cost", &["cost"], shard, root)
}
fn units(
    lane: &str,
    categories: &[&str],
    shard: Option<(usize, usize)>,
    root: &Path,
) -> Vec<TestExecutionUnit> {
    let mut store = nextest_arguments(shard);
    store.extend([
        "--workspace".into(),
        "--filterset".into(),
        court_filter(COURTS, categories),
    ]);
    let mut units = vec![TestExecutionUnit::cargo(
        format!("{lane}::nextest"),
        root,
        store,
    )];
    if matches!(lane, "scenario" | "cost") {
        let mut application = nextest_arguments(shard);
        application.extend([
            "--manifest-path".into(),
            "../worth-query/Cargo.toml".into(),
            "--config-file".into(),
            "../worth-query/.config/nextest.toml".into(),
            "-p".into(),
            APPLICATION_COURT.0.into(),
            "--test".into(),
            APPLICATION_COURT.1.into(),
            "--filterset".into(),
            court_filter(&[APPLICATION_COURT], categories),
            "--cargo-profile".into(),
            "test".into(),
        ]);
        units.push(TestExecutionUnit::cargo(
            format!("{lane}::application"),
            root,
            application,
        ));
    }
    units
}

fn nextest_arguments(shard: Option<(usize, usize)>) -> Vec<String> {
    let mut args: Vec<String> = [
        "nextest",
        "run",
        "--tests",
        "--no-fail-fast",
        "--no-tests=fail",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if let Some((index, count)) = shard {
        args.extend([
            "--partition".into(),
            format!("hash:{}/{}", index + 1, count),
        ]);
    }
    args
}

fn court_filter(courts: &[(&str, &str)], categories: &[&str]) -> String {
    let mut filters = Vec::new();
    for &(package, binary) in courts {
        for &category in categories {
            let prefix = match category {
                "ordinary" => "not (test(/^process::/) + test(/^oracle::/) + test(/^cost::/) + test(/^determinism::/) + test(/^compile_fail::/))".to_owned(),
                "process" | "oracle" | "cost" | "determinism" | "compile_fail" => format!("test(/^{category}::/)"),
                other => panic!("unregistered category {other}"),
            };
            filters.push(format!("(binary_id(={package}::{binary}) & ({prefix}))"));
        }
    }
    filters.join(" + ")
}
const APPLICATION_COURT: (&str, &str) = (
    "worth-query-court-decl-host-application",
    "worth_query_court_decl_host_application",
);
const COURTS: &[(&str, &str)] = &[
    (
        "worth-store-court-application",
        "worth_store_court_application",
    ),
    ("worth-store-court-source", "worth_store_court_source"),
    ("worth-store-court-store", "worth_store_court_store"),
    (
        "worth-store-court-store-replication-physical-record-journeys-durability-admission",
        "worth_store_court_store_replication_physical_record_journeys_durability_admission",
    ),
    (
        "worth-store-court-store-replication-physical-record-journeys-physical-work",
        "worth_store_court_store_replication_physical_record_journeys_physical_work",
    ),
    (
        "worth-store-court-store-replication-physical-blob-journeys",
        "worth_store_court_store_replication_physical_blob_journeys",
    ),
    (
        "worth-store-court-store-replication",
        "worth_store_court_store_replication",
    ),
    (
        "worth-store-court-buffer-pool",
        "worth_store_court_buffer_pool",
    ),
    (
        "worth-store-court-physical-format",
        "worth_store_court_physical_format",
    ),
    (
        "worth-store-court-physical-format-integrity",
        "worth_store_court_physical_format_integrity",
    ),
    (
        "worth-store-court-store-replication-recovery",
        "worth_store_court_store_replication_recovery",
    ),
    (
        "worth-store-court-store-replication-phase-eight-process",
        "worth_store_court_store_replication_phase_eight_process",
    ),
    (
        "worth-store-court-store-replication-production-entry-certified-release-serving",
        "worth_store_court_store_replication_production_entry_certified_release_serving",
    ),
    (
        "worth-store-court-store-replication-production-entry-accumulator-only-pending-wal",
        "worth_store_court_store_replication_production_entry_accumulator_only_pending_wal",
    ),
    (
        "worth-store-court-store-replication-production-entry-production-custody-serving",
        "worth_store_court_store_replication_production_entry_production_custody_serving",
    ),
    (
        "worth-store-court-store-replication-store-physical-blob-journeys",
        "worth_store_court_store_replication_store_physical_blob_journeys",
    ),
    (
        "worth-store-court-store-replication-store-physical-record-journeys-durability-admission",
        "worth_store_court_store_replication_store_physical_record_journeys_durability_admission",
    ),
    (
        "worth-store-court-store-replication-store-physical-record-journeys-record-chunk-views",
        "worth_store_court_store_replication_store_physical_record_journeys_record_chunk_views",
    ),
];
