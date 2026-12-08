use std::sync::mpsc;
use std::time::{Duration, Instant};

use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::certification::{MediaFaultDirective, MediaOperationRole};
use worth_store::physical_runtime::{FilesystemAccessPosture, FilesystemMediaAdmission};

use super::{journal, payload, publish};
use crate::media_case::{open_world_with_media, with_world_serving};
use crate::media_faults::FaultedMedia;

#[test]
fn pinned_journal_reads_progress_while_the_next_commit_waits_for_wal_sync() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let media =
        FilesystemMediaAdmission::certification(FilesystemAccessPosture::CoordinatedServiceAccount);
    let authority = media.fault_schedule_authority();
    let activation = authority.one_shot_activation();
    let gate = authority.pause_gate();
    let rule = authority
        .rule(
            MediaOperationRole::SynchronizeFileState,
            1,
            MediaFaultDirective::PauseBefore(gate.clone()),
        )
        .for_next_identified_operation_after_activation(activation.clone());
    let schedule = authority.schedule(vec![rule]).unwrap();
    let media = FaultedMedia {
        admission: media.with_fault_schedule(schedule),
        activations: vec![activation.clone()],
    };
    let (home, _) = open_world_with_media(
        directory.path(),
        crate::schema_transition::SOURCE,
        media,
        &execution,
    );
    drop(home.bootstrap_root(&execution));
    home.home.checkpoint(&execution).unwrap();

    with_world_serving(&home, |serving| {
        let original = payload(0, 1, 0);
        publish(serving, 0, 1, original.clone(), 30_000).unwrap();
        let pinned = serving.records().unwrap();
        let journal = serving.ordered_journal(journal(0)).unwrap();
        activation.arm().unwrap();

        std::thread::scope(|threads| {
            let writer = threads.spawn(|| publish(serving, 0, 2, payload(0, 2, 0), 30_000));
            let expires = Instant::now() + Duration::from_secs(5);
            while gate.reached_context().is_none()
                && !writer.is_finished()
                && Instant::now() < expires
            {
                std::thread::yield_now();
            }
            if gate.reached_context().is_none() {
                gate.release();
                panic!("the in-flight WAL sync did not reach the pause");
            }

            let (observed, progress) = mpsc::channel();
            for _ in 0..2 {
                let observed = observed.clone();
                let pinned = &pinned;
                let journal = &journal;
                threads.spawn(move || {
                    let request = crate::workload::serial_request();
                    let execution = ExecutionRequest::serial(&request);
                    let before_sync = serving.records().unwrap();
                    let mut stream = journal
                        .open_payload_from(pinned, &execution, 1, 96)
                        .unwrap();
                    let mut bytes = [0; 96];
                    assert_eq!(stream.read_next(&mut bytes).unwrap(), bytes.len());
                    assert_eq!(stream.read_next(&mut [0; 1]).unwrap(), 0);
                    observed
                        .send((journal.head_position_from(&before_sync).unwrap(), bytes))
                        .unwrap();
                });
            }
            drop(observed);
            let observations = [
                progress.recv_timeout(Duration::from_secs(5)),
                progress.recv_timeout(Duration::from_secs(5)),
            ];
            let writer_waited = !writer.is_finished();
            gate.release();

            for result in observations {
                let (head, bytes) =
                    result.expect("the reader completes before WAL sync is released");
                assert_eq!(head, 1, "no reader observes an unacknowledgeable head");
                assert_eq!(bytes.as_slice(), original);
            }
            assert!(writer_waited);
            writer.join().unwrap().unwrap();
        });
        assert_eq!(journal.head_position_from(&pinned).unwrap(), 1);
        assert_eq!(
            journal
                .head_position_from(&serving.records().unwrap())
                .unwrap(),
            2
        );
    });
    crate::durable_run::world::close(home, &execution);
}
