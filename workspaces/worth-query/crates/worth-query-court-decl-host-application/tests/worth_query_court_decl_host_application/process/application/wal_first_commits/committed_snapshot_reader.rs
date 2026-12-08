//! A reader that captured an intermediate committed root keeps reading
//! exactly that root while a checkpoint collapses the unpublished chain.
//! Checkpoint writes only what the published root reaches; frames only the
//! reader's root reads stay resident until the reader finishes. Readers
//! after the checkpoint see the published root, and nothing leaks: a later
//! checkpoint and a clean close succeed, and a reopen reads every commit.
use super::{append, open, payload, payload_of, read, try_read};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store_application::StoreCommitDurability;

#[test]
fn a_reader_of_an_intermediate_committed_root_survives_the_checkpoint_that_collapses_it() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("committed-snapshot-reader");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let home = open(&location, durability, true, &execution);
    home.home.checkpoint(&execution).expect("Home checkpoint");
    let (first_record, later) = with_world_serving(&home, |serving| {
        let first = append(serving, [1; 32], &payload(1, 96));
        let first_record = first.persisted_records()[0];
        let first_id = first.into_acknowledgment().record_ids().next().unwrap();
        // The held reader's root is the committed root after the first commit;
        // the next commits make it an intermediate root of the chain.
        let held = serving.records().unwrap();
        let later = (2..6u8)
            .map(|step| {
                let completed = append(serving, [step; 32], &payload(step, 96));
                let record = completed.persisted_records()[0];
                let id = completed.into_acknowledgment().record_ids().next().unwrap();
                (step, record, id)
            })
            .collect::<Vec<_>>();
        home.home
            .checkpoint(&execution)
            .expect("checkpoint collapses the chain");
        // Clean frames may be evicted; the held root's reads must still succeed.
        serving
            .certification_physical_residency()
            .drain_unpinned_clean_frames();
        assert_eq!(read(&held, first_id), payload(1, 96));
        for (step, _, id) in &later {
            assert!(
                try_read(&held, *id).is_none(),
                "the held root predates commit {step}"
            );
        }
        let fresh = serving.records().unwrap();
        assert_eq!(read(&fresh, first_id), payload(1, 96));
        for (step, _, id) in &later {
            assert_eq!(read(&fresh, *id), payload(*step, 96), "commit {step}");
        }
        drop((held, fresh));
        (first_record, later)
    });
    // The next checkpoint releases the frames held for the finished reader;
    // a leaked frame would make the clean close require inspection.
    home.home.checkpoint(&execution).expect("Home checkpoint");
    crate::durable_run::world::close(home, &execution);
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        assert_eq!(payload_of(serving, first_record), Some(payload(1, 96)));
        for (step, record, _) in &later {
            assert_eq!(payload_of(serving, *record), Some(payload(*step, 96)));
        }
    });
    crate::durable_run::world::close(home, &execution);
}
