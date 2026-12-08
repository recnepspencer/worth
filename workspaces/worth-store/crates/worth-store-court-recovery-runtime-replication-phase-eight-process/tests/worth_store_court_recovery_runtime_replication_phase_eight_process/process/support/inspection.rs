use std::path::Path;
use std::process::{Command, Output};

use serde_json::{json, Value};

use crate::phase_eight_process::history::physical_history::ParentPhysicalHistory;
use crate::process::support::production_harness::{assert_child_succeeded, run_process};
use crate::support_binaries::phase_eight_process_binaries;

pub(crate) fn inspect_closed_store(root: &Path) -> (u32, Value) {
    let (process_id, output) = run_dry_run(root);
    assert_child_succeeded("Store inspector dry run", &output);
    (process_id, inspection_data(&output, "recovery_dry_run"))
}

pub(crate) fn run_dry_run(root: &Path) -> (u32, Output) {
    let mut command = Command::new(phase_eight_process_binaries().inspector().path());
    command
        .arg("recover")
        .arg(root)
        .args(["--dry-run", "--json"]);
    run_process(command)
}

pub(crate) fn inspection_data(output: &Output, event: &str) -> Value {
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("decode Store inspector JSON: {error}; output={output:?}"));
    assert_eq!(report["protocol"], "store.physical.integrity-observation");
    assert_eq!(report["version"], 1);
    assert_eq!(report["event"], event);
    report.get("data").expect("missing inspection data").clone()
}

pub(crate) fn assert_matches_history(dry_run: &Value, history: &ParentPhysicalHistory) {
    let evidence = &history.evidence;
    assert_eq!(
        dry_run["store_identity"],
        json!(evidence.selector_store_identity)
    );
    assert!(evidence.current_root_generation.is_some());
    assert_eq!(
        dry_run["root_generation"],
        json!(evidence.current_root_generation)
    );
    assert_eq!(
        *dry_run
            .get("previous_root_generation")
            .expect("missing previous root field"),
        json!(evidence.previous_root_generation)
    );
    let wal = &dry_run["sealed_wal"];
    assert_eq!(wal["segments"], evidence.wal_segment_count);
    assert_eq!(wal["frames"], evidence.wal_frame_count);
    assert_eq!(
        *wal.get("first_lsn").expect("missing first WAL LSN field"),
        json!(evidence.wal_first_lsn)
    );
    assert_eq!(
        *wal.get("end_lsn").expect("missing end WAL LSN field"),
        json!(evidence.wal_last_lsn)
    );
    assert_eq!(wal["observed_bytes"], evidence.observed_wal_bytes);
    assert_eq!(wal["sealed_bytes"], evidence.valid_wal_prefix_bytes);
    let tail_bytes = evidence.observed_wal_bytes - evidence.valid_wal_prefix_bytes;
    assert_eq!(wal["incomplete_tail_bytes"], tail_bytes);
    assert_eq!(dry_run["would_discard_tail_bytes"], tail_bytes);
    assert_eq!(dry_run["bytes_written"], 0);
}
