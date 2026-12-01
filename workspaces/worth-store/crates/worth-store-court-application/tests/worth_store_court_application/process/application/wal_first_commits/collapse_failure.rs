//! A checkpoint collapse that fails while writing the committed chain's
//! frames revokes serving without dropping them: every frame it did not
//! write stays parked resident for the committed root, nothing panics, and
//! the acknowledged commits recover from the WAL after the crash.
use super::{append, open, payload, payload_of};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest,
};
use worth_store_application::StoreCommitDurability;

#[test]
fn a_frame_write_failure_mid_collapse_parks_unwritten_frames_and_recovers_every_commit() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("collapse-failure");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let acknowledged = {
        let home = open(&location, durability, true, &execution);
        home.home.checkpoint(&execution).expect("Home checkpoint");
        with_world_serving(&home, |serving| {
            let acknowledged = (1..=4u8)
                .map(|step| {
                    let completed = append(serving, [step; 32], &payload(step, 160));
                    (step, completed.persisted_records()[0])
                })
                .collect::<Vec<_>>();
            assert_eq!(serving.certification_unpublished_committed_frames(), 0);
            serving.certification_fail_next_committed_frame_write();
            let checkpoint = PhysicalCheckpointRequest::fuzzy(
                PhysicalCheckpointIdempotencyKey::new([0x5c; 32]),
                PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
            );
            let completed = match serving.checkpoints().start(checkpoint).into_raw() {
                TransitionOutcome::Success(handle) => {
                    matches!(handle.wait(), PhysicalCheckpointOutcome::Completed(_))
                }
                _ => false,
            };
            assert!(
                !completed,
                "a checkpoint whose frame write fails completes nothing"
            );
            // The first frame failed before its effect: it and every later
            // one are parked rather than dropped dirty.
            assert!(
                serving.certification_unpublished_committed_frames() > 0,
                "the failed collapse parks its unwritten frames"
            );
            acknowledged
        })
        // A crash: the revoked runtime is dropped without close.
    };
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        for (step, record) in &acknowledged {
            assert_eq!(
                payload_of(serving, *record),
                Some(payload(*step, 160)),
                "acknowledged commit {step} recovers from the WAL"
            );
        }
        assert_eq!(serving.certification_unpublished_committed_frames(), 0);
    });
    crate::durable_run::world::close(home, &execution);
}
