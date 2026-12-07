//! A staged checkpoint relieves WAL growth pressure before its next member.

use super::fixture::*;
use crate::physical_runtime::record_serving::{DurableRecordAppend, PreparedDurableRecordAppend};
use crate::physical_runtime::{AnchoredRecordMember, PhysicalMutationOutcome, RecordAppendBatch};

const WAL_SEGMENT: u64 = 1 << 20;
const TAIL: u64 = 4 * WAL_SEGMENT;
const CHUNK: usize = 700 * KIB;

#[test]
fn staged_writes_reclaim_old_redo_before_crossing_the_retained_growth_limit() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize_with_wal(directory.path(), (WAL_SEGMENT, TAIL));
    let submission = serving.record_submission();
    for seed in 0..16 {
        if submission.wal_observation().unwrap().appended_bytes() >= TAIL * 7 / 8 {
            break;
        }
        let append = DurableRecordAppend {
            batch: RecordAppendBatch::builder()
                .push_owned(bytes(seed, 256 * KIB))
                .build()
                .unwrap(),
            idempotency: [seed; 32],
            placement: placement(),
            deadline: deadline(),
        };
        let Ok(PreparedDurableRecordAppend::Prepared(prepared)) =
            append.prepare_with_interruption(&submission, None)
        else {
            panic!("foreground append must prepare");
        };
        assert!(matches!(
            prepared.execute(),
            PhysicalMutationOutcome::Completed(_)
        ));
    }
    let before = submission.wal_observation().unwrap();
    assert!(before.appended_bytes() >= TAIL * 7 / 8);
    assert!(before.appended_bytes() <= TAIL);
    assert!(before.active_segment_count() > 1);
    assert_eq!(before.reclaimed_segments(), 0);

    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    // Payload plus the observed foreground WAL exceeds even the original
    // 8 MiB candidate allowance plus the scaled retained WAL tail.
    let count = 15;
    assert!(before.appended_bytes() + (count * CHUNK) as u64 > TAIL + (8 << 20));
    let mut members = Vec::new();
    for seed in 0..count {
        let member = session
            .stage(&records, inline_member(seed as u8, CHUNK), None)
            .unwrap_or_else(|failure| panic!("stage {seed} failed: {failure:?}"));
        members.push(AnchoredRecordMember::Staged { member });
    }
    let staged = submission.wal_observation().unwrap();
    assert!(staged.reclaimed_bytes() >= before.appended_bytes());
    assert!(records.read(target(), 1 << 20).unwrap().is_none());

    let published = session
        .finalize(&records, value(0, b"checkpoint", members))
        .unwrap();
    assert_eq!(published.version().generation(), 1);
    assert_eq!(published.members().len(), count);
    drop(serving.close());
    let serving = reopen_with_wal(directory.path(), (WAL_SEGMENT, TAIL));
    let records = serving.anchored_records().unwrap();
    let reopened = records.read(target(), 1 << 20).unwrap().unwrap();
    assert_eq!(reopened.members(), published.members());
    for (seed, locator) in reopened.members().iter().enumerate() {
        assert_eq!(
            records.read_member(target(), *locator, 1 << 20).unwrap(),
            bytes(seed as u8, CHUNK)
        );
    }
}
