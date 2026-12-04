//! A bundle whose deadline elapses while it is queued behind a leader leaves
//! before admission: it is refused with no effect on its journal, and the
//! leader it queued behind still commits once the writer frees. Readers are
//! answered throughout: no read waits for the writer a cohort holds or awaits.
use super::super::open;
use super::{journal, payload, publish};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{OrderedJournalBundleFailure, PhysicalMutationDeadline};
use worth_store_application::StoreCommitDurability;

#[test]
fn a_bundle_whose_deadline_elapses_in_the_queue_is_refused_before_any_effect() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(
        &dir.path().join("group-commit-deadline"),
        StoreCommitDurability::StrictFullSync,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        let hold = PhysicalMutationDeadline::after_milliseconds(30_000).unwrap();
        std::thread::scope(|threads| {
            let leader = serving
                .excluding_home_journal_writers(hold, None, || {
                    let leader = threads.spawn(|| publish(serving, 0, 1, payload(0, 1, 0), 30_000));
                    while serving.queued_group_commit_bundles() != 1 {
                        std::thread::yield_now();
                    }
                    let read = serving.ordered_journal(journal(0)).unwrap();
                    assert_eq!(
                        read.head().unwrap(),
                        None,
                        "a reader is answered while a cohort waits on the writer"
                    );
                    let expired = threads
                        .spawn(|| publish(serving, 1, 1, payload(1, 1, 0), 150))
                        .join()
                        .unwrap();
                    match expired {
                        Err(failure @ OrderedJournalBundleFailure::WriterBusy) => {
                            assert!(failure.proven_no_effect())
                        }
                        other => panic!("the expired bundle leaves before admission: {other:?}"),
                    }
                    assert_eq!(serving.queued_group_commit_bundles(), 1);
                    leader
                })
                .expect("the court takes the idle Home journal writer");
            leader.join().unwrap().expect("the leader commits");
        });
        let untouched = serving.ordered_journal(journal(1)).unwrap();
        assert_eq!(
            untouched.head().unwrap(),
            None,
            "the expired bundle wrote nothing"
        );
        let led = serving.ordered_journal(journal(0)).unwrap();
        assert_eq!(led.head().unwrap().map(|e| e.position()), Some(1));
    });
    crate::durable_run::world::close(home, &execution);
}
