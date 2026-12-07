//! Tail appends inside deterministically formed cohorts: the court holds the
//! Home journal writer while each writer joins the queue in turn, then
//! releases it. A cohort assigns its tail appends consecutive positions in
//! queue order under one WAL barrier; a tail append that a cohort cannot
//! carry, behind a stale compare-and-set writer or past the batch's entry
//! cap, is assigned again in the next cohort instead of conflicting.
use super::super::open;
use super::{append_at_tail, full_syncs, journal, payload, publish_bundle, Appended};
use crate::media_case::with_world_serving;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    executor::RefusalDisposition, OrderedJournalBundleFailure, OrderedJournalEntry,
    OrderedJournalPublication, OrderedJournalPublicationFailure, OrderedJournalPublished,
    PhysicalMutationDeadline, PhysicalMutationPreparationDenial,
    PhysicalMutationPreparationRefusal, RecordAppendDenial, ServingPhysicalRuntime,
};
use worth_store_application::{ApplicationHomeCertificationProfile, StoreCommitDurability};
use worth_store_testkit_application_oracle::facade::world_home::WorldHomeFixture;

type Writer<'s> = Box<dyn FnOnce() -> Appended + Send + 's>;

fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(30_000).unwrap()
}

/// Queues `writers` behind the held Home journal writer in order, then
/// releases it so the first leads them. Answers in queue order.
fn queued_cohort<'s>(
    serving: &'s ServingPhysicalRuntime,
    writers: Vec<Writer<'s>>,
) -> Vec<Appended> {
    std::thread::scope(|threads| {
        let handles = serving
            .excluding_home_journal_writers(deadline(), None, || {
                let mut handles = Vec::new();
                for (queued, writer) in writers.into_iter().enumerate() {
                    handles.push(threads.spawn(writer));
                    let expires = Instant::now() + Duration::from_secs(5);
                    while serving.queued_group_commit_bundles() != queued + 1 {
                        assert!(Instant::now() < expires, "writer did not enqueue");
                        std::thread::yield_now();
                    }
                }
                handles
            })
            .expect("the court takes the idle Home journal writer");
        handles
            .into_iter()
            .map(|handle| handle.join().expect("a queued writer completes"))
            .collect()
    })
}

fn committed(answer: &Appended) -> OrderedJournalEntry {
    match answer {
        Ok(OrderedJournalPublished::Committed(entry)) => *entry,
        other => panic!("the append commits: {other:?}"),
    }
}

fn with_home(name: &str, court: impl FnOnce(&ServingPhysicalRuntime)) {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let home: WorldHomeFixture = open(&dir.path().join(name), durability, true, &execution);
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, court);
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn one_cohort_carries_sixteen_tail_appends_at_consecutive_positions_under_one_barrier() {
    with_home("tail-cohort", |serving| {
        let writers = (0..16_u64)
            .map(|writer| {
                Box::new(move || append_at_tail(serving, 0, payload(0, writer, 0), deadline()))
                    as Writer<'_>
            })
            .collect();
        let before = full_syncs(serving);
        let answers = queued_cohort(serving, writers);
        assert_eq!(full_syncs(serving) - before, 1, "one shared WAL barrier");
        let positions: Vec<u64> = answers.iter().map(|a| committed(a).position()).collect();
        assert_eq!(positions, (1..=16).collect::<Vec<_>>(), "queue order");
        let access = serving.ordered_journal(journal(0)).unwrap();
        for (writer, position) in (0..16_u64).zip(positions) {
            let durable = access.read(position, 1 << 20).unwrap();
            assert_eq!(durable.bytes(), payload(0, writer, 0));
        }
    });
}

#[test]
fn a_stale_compare_and_set_writer_is_refused_and_tail_appends_behind_it_commit_after_it() {
    with_home("tail-behind-cas", |serving| {
        let stale = move || {
            publish_bundle(serving, 0, 1, payload(0, 1, 0x5a), 30_000, false)
                .map(|published| published.entries()[0].1)
        };
        let writers: Vec<Writer<'_>> = vec![
            Box::new(move || append_at_tail(serving, 0, payload(0, 1, 0), deadline())),
            Box::new(stale),
            Box::new(move || append_at_tail(serving, 0, payload(0, 2, 0), deadline())),
        ];
        let answers = queued_cohort(serving, writers);
        let first = committed(&answers[0]);
        assert_eq!(first.position(), 1);
        match &answers[1] {
            Err(
                failure @ OrderedJournalBundleFailure::Journal {
                    failure: OrderedJournalPublicationFailure::PositionConflict(actual),
                    ..
                },
            ) => {
                assert_eq!(
                    *actual, first,
                    "refused against the tail append that took 1"
                );
                assert!(failure.proven_no_effect());
                assert_eq!(
                    failure.refusal_disposition(),
                    Some(RefusalDisposition::RetryableBeforeEffects)
                );
            }
            other => panic!("the stale writer is refused before any effect: {other:?}"),
        }
        let behind = committed(&answers[2]);
        assert_eq!(
            behind.position(),
            2,
            "deferred behind the stale writer, then appended"
        );
    });
}

#[test]
fn a_tail_append_past_the_batch_entry_cap_rides_the_next_cohort_at_the_next_position() {
    with_home("tail-capacity", |serving| {
        // A first member of 64 entries fills the record batch.
        let full = move || {
            let mut bundle = serving.ordered_journal_bundle();
            for position in 1..=64 {
                let entry = payload(1, position, 0);
                let publication =
                    OrderedJournalPublication::new(position, entry, super::placement(), deadline());
                bundle.stage(journal(1), publication).unwrap();
            }
            bundle
                .publish_after_writer()
                .map(|published| published.entries()[0].1)
        };
        let writers: Vec<Writer<'_>> = vec![
            Box::new(full),
            Box::new(move || append_at_tail(serving, 0, payload(0, 1, 0), deadline())),
            Box::new(move || append_at_tail(serving, 0, payload(0, 2, 0), deadline())),
        ];
        let before = full_syncs(serving);
        let answers = queued_cohort(serving, writers);
        assert_eq!(committed(&answers[0]).position(), 1);
        assert_eq!(
            committed(&answers[1]).position(),
            1,
            "assigned in the next cohort"
        );
        assert_eq!(
            committed(&answers[2]).position(),
            2,
            "behind it in FIFO order"
        );
        assert_eq!(
            full_syncs(serving) - before,
            2,
            "the cap splits two cohorts"
        );
        let access = serving.ordered_journal(journal(0)).unwrap();
        assert_eq!(access.read(2, 1 << 20).unwrap().bytes(), payload(0, 2, 0));
    });
}

#[test]
fn a_deferred_tail_append_repositions_after_its_planned_predecessor_is_refused() {
    let segment_bytes = NonZeroU64::new(256 << 10).unwrap();
    ApplicationHomeCertificationProfile::with_wal_segment_bytes(segment_bytes).run(|| {
        with_home("tail-after-refusal", |serving| {
            let limit = serving.ordered_journal_batch_bytes() as usize;
            let oversized = move || {
                // The first member is planned as the cohort's lone append.
                // Its payload fills the physical limit before adding the header.
                publish_bundle(serving, 0, 1, vec![0x5a; limit], 30_000, false)
                    .map(|published| published.entries()[0].1)
            };
            let bytes = payload(0, 1, 0);
            let deferred = || append_at_tail(serving, 0, bytes.clone(), deadline());
            let before = full_syncs(serving);
            let answers = queued_cohort(serving, vec![Box::new(oversized), Box::new(deferred)]);
            assert!(
                matches!(
                    &answers[0],
                    Err(OrderedJournalBundleFailure::Preparation(
                        PhysicalMutationPreparationRefusal::Denied(
                            PhysicalMutationPreparationDenial::RecordAppend(
                                RecordAppendDenial::BatchByteLimitExceeded { .. }
                            )
                        )
                    ))
                ),
                "the predecessor is refused when its framed batch exceeds the limit: {:?}",
                answers[0]
            );
            let receipt = committed(&answers[1]);
            assert_eq!(receipt.position(), 1, "position 2 was only provisional");
            assert_eq!(full_syncs(serving) - before, 1);
            let access = serving.ordered_journal(journal(0)).unwrap();
            assert_eq!(access.read(1, 1 << 20).unwrap().bytes(), bytes);
        });
    });
}
