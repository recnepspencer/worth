//! A staged checkpoint relieves WAL growth pressure before its next member.

use super::fixture::*;
use crate::physical_runtime::record_serving::{DurableRecordAppend, PreparedDurableRecordAppend};
use crate::physical_runtime::{AnchoredRecordMember, PhysicalMutationOutcome, RecordAppendBatch};

const WAL_SEGMENT: u64 = 1 << 20;
const TAIL: u64 = 4 * WAL_SEGMENT;
const CHUNK: usize = 700 * KIB;

#[test]
fn staged_writes_retire_retry_bindings_below_wal_pressure() {
    let directory = tempfile::tempdir().unwrap();
    let limit = 24;
    let serving = initialize_with_binding_limit(directory.path(), limit);
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let mut members = Vec::new();
    let mut linked_frame_bytes = None;
    // Even one binding per member would overflow this policy without
    // retirement. Their bytes stay below one WAL segment of actual appends.
    for seed in 0..=limit as u8 {
        assert!(!serving.physical_retention_checkpoint_due());
        let member = session
            .stage(&records, inline_member(seed, 32), None)
            .unwrap_or_else(|failure| panic!("stage {seed} failed: {failure:?}"));
        members.push(AnchoredRecordMember::Staged { member });
        if seed > 0 {
            // Read the selected record's encoded length after each step. The
            // linked frame reads its predecessor and new chunk in fixed space.
            let ledger = records.ledger(&records.reader().unwrap()).unwrap().unwrap();
            let bytes = ledger.frame().length();
            assert_eq!(bytes, *linked_frame_bytes.get_or_insert(bytes));
        }
    }
    assert!(
        serving
            .record_submission()
            .wal_observation()
            .unwrap()
            .appended_bytes()
            < 16 << 20
    );
    assert!(records.read(target(), 1 << 20).unwrap().is_none());
    let published = session
        .finalize(&records, value(0, b"checkpoint", members))
        .unwrap();
    assert_eq!(published.members().len(), limit as usize + 1);
    drop(serving.close());

    let reopened = reopen_with_binding_limit(directory.path(), limit);
    let records = reopened.anchored_records().unwrap();
    let value = records.read(target(), 1 << 20).unwrap().unwrap();
    assert_eq!(value.members(), published.members());
    for (seed, locator) in value.members().iter().enumerate() {
        assert_eq!(
            records.read_member(target(), *locator, 1 << 20).unwrap(),
            bytes(seed as u8, 32)
        );
    }
    records
        .publish(super::fixture::value(1, b"accepted after reopen", vec![]))
        .unwrap();
}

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

fn fill_until_retention_checkpoint_due(
    serving: &crate::physical_runtime::ServingPhysicalRuntime,
    start_seed: u8,
) {
    let submission = serving.record_submission();
    for offset in 0..48u8 {
        serving.publish_pinned_roots().unwrap();
        if serving.physical_retention_checkpoint_due() {
            break;
        }
        let seed = start_seed.wrapping_add(offset);
        let append = DurableRecordAppend {
            batch: RecordAppendBatch::builder()
                .push_owned(bytes(seed, 512 * KIB))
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
    serving.publish_pinned_roots().unwrap();
    assert!(serving.physical_retention_checkpoint_due());
}

fn start_paused_checkpoint(
    serving: &crate::physical_runtime::ServingPhysicalRuntime,
    key_byte: u8,
) -> (
    crate::physical_runtime::production::PhysicalCheckpointPauseGate,
    crate::physical_runtime::PhysicalCheckpointHandle,
) {
    use crate::physical_runtime::production::PhysicalCheckpointStep;
    use crate::physical_runtime::{
        PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointRequest,
    };
    use worth_proof::TransitionOutcome;

    let gate = serving.pause_physical_checkpoint_at(PhysicalCheckpointStep::CandidateCreation);
    let TransitionOutcome::Success(handle) = serving
        .checkpoints()
        .start(PhysicalCheckpointRequest::fuzzy(
            PhysicalCheckpointIdempotencyKey::new([key_byte; 32]),
            PhysicalCheckpointDeadline::at(deadline().signal_deadline()),
        ))
        .into_raw()
    else {
        panic!("blocking physical checkpoint must start");
    };
    assert!(
        gate.await_arrival(),
        "blocking physical checkpoint must arrive at pause seam"
    );
    (gate, handle)
}

#[test]
fn retention_checkpoint_failure_retires_live_publication_and_staging_slot() {
    use crate::physical_runtime::{
        AnchoredRecordOperationFailure, AnchoredRecordPublicationFailure,
        AnchoredRecordStagingReclamation, PhysicalCheckpointOutcome, PhysicalMutationDeadline,
    };

    let wal = (WAL_SEGMENT, 10 * WAL_SEGMENT);
    let short_deadline = PhysicalMutationDeadline::after_milliseconds(250).unwrap();

    // 1. Pre-acceptance retention failure during `stage` must release
    // `state.live` so `session.abort` succeeds while the error is still held.
    let dir_stage = tempfile::tempdir().unwrap();
    let serving = initialize_with_wal(dir_stage.path(), wal);
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), short_deadline)
        .unwrap();
    let _first = session
        .stage(&records, inline_member(1, 64 * KIB), None)
        .unwrap();
    fill_until_retention_checkpoint_due(&serving, 10);
    let (gate, checkpoint) = start_paused_checkpoint(&serving, 0xA1);
    assert!(
        serving.physical_retention_checkpoint_due(),
        "retention checkpoint must remain due while paused checkpoint has not reclaimed WAL"
    );

    let stage_err = session
        .stage(&records, inline_member(2, 64 * KIB), None)
        .expect_err("blocked retention checkpoint must fail stage before acceptance");
    assert!(matches!(
        &stage_err,
        AnchoredRecordPublicationFailure::OwnedPublication(custody)
            if matches!(
                custody.cause(),
                AnchoredRecordOperationFailure::RetentionCheckpointUnavailable(None)
            )
    ));
    gate.release();
    assert!(matches!(
        checkpoint.wait(),
        PhysicalCheckpointOutcome::Completed(_)
    ));
    let aborted = session
        .abort(&records)
        .expect("abort must not hit PublicationBusy while stage error is held");
    assert!(matches!(
        aborted,
        AnchoredRecordStagingReclamation::Released { records } if records >= 1
    ));
    drop(stage_err);
    drop(serving.close());

    // 2. Pre-acceptance retention failure during `finalize` must release
    // `state.live` and `state.staging_open` so `reclaim_abandoned_staging` and
    // a fresh `begin_staging` succeed while the finalize error is still held.
    let dir_finalize = tempfile::tempdir().unwrap();
    let serving = initialize_with_wal(dir_finalize.path(), wal);
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), short_deadline)
        .unwrap();
    fill_until_retention_checkpoint_due(&serving, 100);
    let (gate, checkpoint) = start_paused_checkpoint(&serving, 0xA2);
    assert!(
        serving.physical_retention_checkpoint_due(),
        "retention checkpoint must remain due while paused checkpoint has not reclaimed WAL"
    );

    let finalize_publication = crate::physical_runtime::AnchoredRecordPublication::new(
        target(),
        0,
        b"checkpoint".to_vec(),
        placement(),
        short_deadline,
    )
    .with_members(vec![inline_member(3, 64 * KIB)]);
    let finalize_err = session
        .finalize(&records, finalize_publication)
        .expect_err("blocked retention checkpoint must fail finalize before acceptance");
    assert!(matches!(
        &finalize_err,
        AnchoredRecordPublicationFailure::OwnedPublication(custody)
            if matches!(
                custody.cause(),
                AnchoredRecordOperationFailure::RetentionCheckpointUnavailable(None)
            )
    ));
    gate.release();
    assert!(matches!(
        checkpoint.wait(),
        PhysicalCheckpointOutcome::Completed(_)
    ));
    let reclaimed = records
        .reclaim_abandoned_staging(placement(), deadline())
        .expect("reclaim_abandoned_staging must not hit SessionOpen while finalize error is held");
    assert!(matches!(
        reclaimed,
        AnchoredRecordStagingReclamation::Nothing
    ));
    let next = records
        .begin_staging(target(), 0, placement(), deadline())
        .expect("begin_staging must not hit SessionOpen while finalize error is held");
    next.abort(&records).unwrap();
    drop(finalize_err);
    drop(serving.close());
}
