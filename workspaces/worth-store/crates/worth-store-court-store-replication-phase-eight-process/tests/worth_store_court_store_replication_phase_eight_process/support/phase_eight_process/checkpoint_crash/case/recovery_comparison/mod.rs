use worth_store_recovery_runtime::RecoveryReportOutcome;

use crate::checkpoint_crash::evidence::snapshot::snapshot_directory;
use crate::phase_eight_process::checkpoint_crash::case::independent_recoveries::RecoverySet;
use crate::phase_eight_process::comparison::assert_runtime_matches_history;
use crate::phase_eight_process::history::physical_history::ParentPhysicalHistory;
use crate::process::support::inspection::{assert_matches_history, inspect_closed_store};

pub(crate) fn compare(recoveries: &RecoverySet) {
    let crash = &recoveries.crash;
    let stage = crash.fixture.stage;
    let expected = &crash.fixture.operation_program.expected;
    let first_history =
        ParentPhysicalHistory::capture_with_unresolved_record(&recoveries.first_root, expected)
            .expect("capture parent history after checkpoint recovery");
    let second_history =
        ParentPhysicalHistory::capture_with_unresolved_record(&recoveries.second_root, expected)
            .expect("capture independent parent history after checkpoint recovery");
    assert_eq!(
        first_history, second_history,
        "recovery roots diverged at {stage:?}"
    );

    let (_, first_inspection) = inspect_closed_store(&recoveries.first_root);
    let (_, reopened_inspection) = inspect_closed_store(&recoveries.first_root);
    let (_, second_inspection) = inspect_closed_store(&recoveries.second_root);
    assert_matches_history(&first_inspection, &first_history);
    assert_matches_history(&second_inspection, &second_history);
    assert_eq!(
        first_inspection, reopened_inspection,
        "same-root inspection drift at {stage:?}"
    );
    assert_eq!(
        first_inspection, second_inspection,
        "independent inspection drift at {stage:?}"
    );

    if crash.expected_outcome == RecoveryReportOutcome::Blocked {
        assert_eq!(
            snapshot_directory(&recoveries.first_root),
            crash.effect_snapshot,
            "blocked recovery changed persisted bytes at {stage:?}"
        );
    }
    assert_runtime_matches_history(&recoveries.first, &first_history, 4 * 1024 * 1024);
    assert_eq!(
        snapshot_directory(&recoveries.first_root),
        snapshot_directory(&recoveries.second_root),
        "fresh recovery bytes drift at {stage:?}"
    );
}
