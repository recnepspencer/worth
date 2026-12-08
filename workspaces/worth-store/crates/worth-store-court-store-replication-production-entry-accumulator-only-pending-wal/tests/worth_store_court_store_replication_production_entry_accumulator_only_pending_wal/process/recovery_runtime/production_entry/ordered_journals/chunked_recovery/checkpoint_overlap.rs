use super::*;
use std::{sync::mpsc, time::Duration};
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    production::PhysicalCheckpointStep, PhysicalCheckpointDeadline,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointRequest,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

#[test]
fn chunked_publication_waits_for_the_active_physical_checkpoint() {
    let store = prepared_store(&[PRIOR.to_vec()], 2);
    let (serving, _) = open_with_faults(store.path(), &[]).unwrap();
    let publish = |position, bytes: Vec<u8>| {
        let digest = Sha256::digest(&bytes).into();
        serving.publish_led(
            OrderedJournalName::relational_canonical_commits(),
            OrderedJournalPublication::new(position, bytes, placement(), deadline()),
            (position, digest),
            None,
        )
    };
    // Inline entries create WAL pressure without taking the chunk checkpoint path.
    for position in 2..=7 {
        publish(position, vec![position as u8; 7 << 20]).unwrap();
    }
    assert!(serving.physical_retention_checkpoint_due());
    let gate =
        serving.pause_physical_checkpoint_at(PhysicalCheckpointStep::CandidateSynchronization);
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([0x51; 32]),
        PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
    );
    let TransitionOutcome::Success(active) = serving.checkpoints().start(request).into_raw() else {
        panic!("expected the competing checkpoint to start");
    };
    assert!(gate.await_arrival());

    std::thread::scope(|scope| {
        let (result, completion) = mpsc::channel();
        let worker = scope.spawn(move || {
            result.send(publish(8, vec![0x35; 9 << 20])).unwrap();
        });
        let early = completion.recv_timeout(Duration::from_millis(100));
        gate.release();
        assert!(matches!(
            active.wait(),
            PhysicalCheckpointOutcome::Completed(_)
        ));
        assert!(
            matches!(early, Err(mpsc::RecvTimeoutError::Timeout)),
            "{early:?}"
        );
        assert!(completion
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .is_ok());
        worker.join().unwrap();
    });
    let journal = serving.canonical_commits().unwrap();
    assert_eq!(journal.head().unwrap().unwrap().position(), 8);
    assert_eq!(
        journal.read(8, 9 << 20).unwrap().bytes(),
        vec![0x35; 9 << 20]
    );
    let _ = serving.close();
}
