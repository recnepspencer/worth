use std::fs;

use worth_proof::TransitionOutcome;

use crate::physical_runtime::{
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalDeadlineSpan,
};

use super::{payload, read_record, Home, PhysicalOpenMode, RecoveryOutcomeKind};

#[test]
fn fallback_replays_records_with_a_checkpoint_compacted_binding() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let records = home.record_batch(&writer, 7, 3);
    assert!(writer.publish_committed_backlog().unwrap());
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([7; 32]),
        PhysicalCheckpointDeadline::at(PhysicalDeadlineSpan::milliseconds(30_000).unwrap()),
    );
    let TransitionOutcome::Success(handle) = writer.checkpoints().start(request).into_raw() else {
        panic!("checkpoint must start");
    };
    let completed = handle.wait();
    assert!(
        matches!(completed, PhysicalCheckpointOutcome::Completed(_)),
        "{completed:?}"
    );
    drop(writer);

    let manifest = home
        .path()
        .join("families/records/roots/root-0000000000000002.manifest");
    let mut bytes = fs::read(&manifest).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(manifest, bytes).unwrap();

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.base_generation, 1);
    assert_eq!(opened.report.recovered_generation, 2);
    assert_eq!(opened.report.replayed_wal_frames, 1);
    for record in records {
        assert_eq!(read_record(&opened.runtime, record), payload(7));
    }
    drop(opened);
    let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(clean.report.outcome, RecoveryOutcomeKind::CleanOpen);
    assert_eq!(clean.report.recovered_generation, 2);
}
