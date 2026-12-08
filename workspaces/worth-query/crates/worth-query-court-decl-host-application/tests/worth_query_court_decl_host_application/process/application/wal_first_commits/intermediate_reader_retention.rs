//! A checkpoint that collapses a committed chain under a reader of one of
//! its intermediate roots keeps resident only the frames that reader's root
//! reaches. Every other superseded frame of the chain is released at the
//! collapse, so what the reader holds does not grow with the chain behind
//! it, and the reader still reads its root after clean frames are evicted.
use super::{append, open, payload, read, try_read};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store_application::StoreCommitDurability;

/// Frames held for the reader after a collapse of `later` commits behind its
/// root, checked against the reads the reader's root must still serve.
fn frames_held_for_a_reader_behind(later: u8) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("intermediate-reader-retention");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let home = open(&location, durability, true, &execution);
    home.home.checkpoint(&execution).expect("Home checkpoint");
    let held_frames = with_world_serving(&home, |serving| {
        let first = append(serving, [1; 32], &payload(1, 96));
        let first_id = first.into_acknowledgment().record_ids().next().unwrap();
        // One more commit puts the reader's root strictly inside the chain.
        let second = append(serving, [2; 32], &payload(2, 96));
        let second_id = second.into_acknowledgment().record_ids().next().unwrap();
        let reader = serving.records().unwrap();
        let hidden = (3..3 + later)
            .map(|step| {
                let completed = append(serving, [step; 32], &payload(step, 96));
                completed.into_acknowledgment().record_ids().next().unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(serving.certification_superseded_committed_frames(), 0);
        home.home
            .checkpoint(&execution)
            .expect("checkpoint collapses the chain");
        let held_frames = serving.certification_superseded_committed_frames();
        serving
            .certification_physical_residency()
            .drain_unpinned_clean_frames();
        assert_eq!(read(&reader, first_id), payload(1, 96));
        assert_eq!(read(&reader, second_id), payload(2, 96));
        for id in hidden {
            assert!(try_read(&reader, id).is_none(), "the reader predates it");
        }
        drop(reader);
        held_frames
    });
    // The next checkpoint releases what the finished reader held.
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        assert_eq!(serving.certification_superseded_committed_frames(), 0);
    });
    crate::durable_run::world::close(home, &execution);
    held_frames
}

#[test]
fn frames_held_for_an_intermediate_reader_do_not_grow_with_the_collapsed_chain() {
    let short = frames_held_for_a_reader_behind(2);
    let long = frames_held_for_a_reader_behind(24);
    assert!(
        short > 0,
        "the reader's own superseded frames stay resident"
    );
    assert_eq!(
        long, short,
        "a longer chain behind the reader must not pin more frames"
    );
}
