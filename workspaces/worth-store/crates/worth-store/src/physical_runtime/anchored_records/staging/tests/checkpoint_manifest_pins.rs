use worth_proof::TransitionOutcome;

use super::fixture::{deadline, initialize, placement, reopen};
use crate::physical_runtime::record_serving::{DurableRecordAppend, PreparedDurableRecordAppend};
use crate::physical_runtime::{
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalMutationOutcome, RecordAppendBatch,
};

#[test]
fn selected_blob_manifest_pins_skip_directory_roster_after_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let mut batch = RecordAppendBatch::builder();
    for value in 0_u32..500 {
        batch = batch.push_owned(value.to_le_bytes().into());
    }
    let append = DurableRecordAppend {
        batch: batch.build().unwrap(),
        idempotency: [1; 32],
        placement: placement(),
        deadline: deadline(),
    };
    let Ok(PreparedDurableRecordAppend::Prepared(prepared)) =
        append.prepare_with_interruption(&serving.record_submission(), None)
    else {
        panic!("ordinary records must be admitted");
    };
    assert!(matches!(
        prepared.execute(),
        PhysicalMutationOutcome::Completed(_)
    ));
    drop(serving.close());

    let serving = reopen(directory.path());
    assert_eq!(serving.records().unwrap().selected_record_count(), 500);
    let protection = serving.read_protection_observer();
    let before = protection.snapshot().acquisitions();
    let TransitionOutcome::Success(checkpoint) = serving
        .checkpoints()
        .start(PhysicalCheckpointRequest::fuzzy(
            PhysicalCheckpointIdempotencyKey::new([2; 32]),
            PhysicalCheckpointDeadline::at(deadline().signal_deadline()),
        ))
        .into_raw()
    else {
        panic!("directory checkpoint must start");
    };
    assert!(matches!(
        checkpoint.wait(),
        PhysicalCheckpointOutcome::Completed(_)
    ));
    // Roster capture acquires a protected reader before creating scan scratch.
    // Neither checkpoint pass may enter that path, even after cold reopen.
    assert_eq!(protection.snapshot().acquisitions(), before);
    drop(serving.close());
}
