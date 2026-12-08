//! Intra-cohort anchor conflicts: two writers race for one journal position
//! in the same cohort. The first in queue order commits beside an unrelated
//! writer in one shared full flush; the racer is refused against the durable
//! winner with no effect, and an exact duplicate of the winner answers its
//! already-committed receipt, so neither poisons nor duplicates its peers.
use super::super::open;
use super::{full_syncs, journal, one_cohort, payload, Writer};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    OrderedJournalBundleFailure, OrderedJournalPublicationFailure, OrderedJournalPublished,
};
use worth_store_application::StoreCommitDurability;

#[test]
fn a_racing_writer_in_a_cohort_is_refused_without_poisoning_its_peers() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(
        &dir.path().join("group-commit-conflict"),
        StoreCommitDurability::StrictFullSync,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        let winner = Writer {
            journal: 0,
            position: 1,
            variant: 0,
        };
        let racer = Writer {
            variant: 0x5a,
            ..winner
        };
        let unrelated = Writer {
            journal: 1,
            position: 1,
            variant: 0,
        };
        let before = full_syncs(serving);
        let answers = one_cohort(serving, &[winner, racer, winner, unrelated]);
        assert_eq!(
            full_syncs(serving) - before,
            1,
            "the winner and the unrelated writer share one full flush; the racer and the duplicate write nothing"
        );
        let committed = |index: usize| match answers[index].as_ref().map(|p| p.entries()) {
            Ok([(_, OrderedJournalPublished::Committed(entry))]) => *entry,
            other => panic!("writer {index} commits: {other:?}"),
        };
        let won = committed(0);
        assert_eq!(won.position(), 1);
        assert_eq!(committed(3).position(), 1);
        match &answers[1] {
            Err(
                failure @ OrderedJournalBundleFailure::Journal {
                    journal: name,
                    failure: OrderedJournalPublicationFailure::PositionConflict(entry),
                },
            ) => {
                assert_eq!(*name, journal(0));
                assert_eq!(
                    *entry, won,
                    "the racer is refused against the durable winner"
                );
                assert!(failure.proven_no_effect());
            }
            other => panic!("the racer is refused before any effect: {other:?}"),
        }
        match answers[2].as_ref().map(|p| p.entries()) {
            Ok([(_, OrderedJournalPublished::AlreadyCommitted(entry))]) => assert_eq!(*entry, won),
            other => panic!("the duplicate answers the winner's receipt: {other:?}"),
        }
        let access = serving.ordered_journal(journal(0)).unwrap();
        assert_eq!(access.head().unwrap(), Some(won));
        assert_eq!(access.read(1, 1 << 20).unwrap().bytes(), payload(0, 1, 0));
    });
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn a_capacity_deferred_bundle_blocks_later_same_journal_bundles_in_fifo_order() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(
        &dir.path().join("group-commit-deferred-fifo"),
        StoreCommitDurability::StrictFullSync,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        let deadline =
            worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(30_000)
                .unwrap();
        let publish_range = |journal_index: usize, positions: std::ops::RangeInclusive<u64>| {
            let mut bundle = serving.ordered_journal_bundle();
            for pos in positions {
                bundle
                    .stage(
                        journal(journal_index),
                        worth_store::physical_runtime::OrderedJournalPublication::new(
                            pos,
                            payload(journal_index, pos, 0),
                            super::super::placement(),
                            deadline,
                        ),
                    )
                    .unwrap();
            }
            bundle.publish_after_writer()
        };
        // M0 (40 entries on journal 0) + M1 (30 entries on journal 1) exceeds
        // the 64-entry batch cap so M1 is deferred; M2 (position 31 on journal 1)
        // must also defer behind M1 rather than hitting a false PositionGap.
        let answers = std::thread::scope(|threads| {
            let handles = serving
                .excluding_home_journal_writers(deadline, None, || {
                    let specs: [(usize, std::ops::RangeInclusive<u64>); 3] =
                        [(0, 1..=40), (1, 1..=30), (1, 31..=31)];
                    specs
                        .into_iter()
                        .enumerate()
                        .map(|(queued, (j, range))| {
                            let handle = threads.spawn(move || publish_range(j, range));
                            while serving.queued_group_commit_bundles() != queued + 1 {
                                std::thread::yield_now();
                            }
                            handle
                        })
                        .collect::<Vec<_>>()
                })
                .expect("the court takes the idle Home journal writer");
            handles
                .into_iter()
                .map(|handle| handle.join().expect("a writer thread completes"))
                .collect::<Vec<_>>()
        });
        for (index, answer) in answers.into_iter().enumerate() {
            assert!(
                answer.is_ok(),
                "bundle {index} must commit in FIFO order without false PositionGap: {answer:?}"
            );
        }
        assert_eq!(
            serving
                .ordered_journal(journal(1))
                .unwrap()
                .head()
                .unwrap()
                .map(|entry| entry.position()),
            Some(31)
        );
    });
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn a_one_millisecond_deadline_commits_on_an_idle_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(
        &dir.path().join("group-commit-one-ms"),
        StoreCommitDurability::StrictFullSync,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        let published = super::publish(serving, 0, 1, payload(0, 1, 0), 1);
        assert!(
            published.is_ok(),
            "a 1 ms deadline on an idle runtime must not truncate to zero and fail WriterBusy: {published:?}"
        );
    });
    crate::durable_run::world::close(home, &execution);
}
