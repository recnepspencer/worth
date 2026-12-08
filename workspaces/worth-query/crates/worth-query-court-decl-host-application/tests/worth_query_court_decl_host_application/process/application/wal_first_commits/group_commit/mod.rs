//! WAL group commit on a real Directory World Home's serving runtime:
//! concurrent ordered-journal bundles that queue behind a leader's WAL
//! write share one WAL member and one barrier, each member is admitted in
//! FIFO order against the members before it, every member reports exactly
//! the durability its shared barrier reached, and every acknowledged entry
//! survives a process crash.
//!
//! Cohorts are formed deterministically: the court holds the Home journal
//! writer while each writer thread joins the runtime's queue in turn, observed
//! through `queued_group_commit_bundles`, then releases it. The bundles use the
//! Home's reserved Query journals, whose entries the World stage neither
//! readmits nor refuses, so a World Home reopens over them.
mod coalescing;
mod conflict;
mod contention;
mod durability;
mod pinned_home_read;
mod pinned_read;
mod queued_deadline;
mod seeded_schedules;
mod tail_cohort;

use super::placement;
use worth_store::physical_runtime::{
    OrderedJournalBundleFailure, OrderedJournalBundlePublished, OrderedJournalPublication,
    OrderedJournalPublished, OrderedJournalTailAppend, PhysicalMutationDeadline,
    ServingPhysicalRuntime,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

type Published = Result<OrderedJournalBundlePublished, OrderedJournalBundleFailure>;
type Appended = Result<OrderedJournalPublished, OrderedJournalBundleFailure>;

/// The reserved journals the court's bundles append to.
fn journal(index: usize) -> OrderedJournalName {
    const RESERVED: [&str; 3] = ["query.obligations", "query.dispatch", "query.corrections"];
    OrderedJournalName::new(RESERVED[index % RESERVED.len()]).unwrap()
}

/// Recognizable entry bytes, distinct per journal, position and variant.
fn payload(journal: usize, position: u64, variant: u8) -> Vec<u8> {
    (0..96_u64)
        .map(|index| (journal as u64 * 61 + position * 7 + index) as u8 ^ variant)
        .collect()
}

/// Publishes one bundle of one entry, waiting for at most `millis`.
fn publish(
    serving: &ServingPhysicalRuntime,
    journal_index: usize,
    position: u64,
    bytes: Vec<u8>,
    millis: u64,
) -> Published {
    publish_bundle(serving, journal_index, position, bytes, millis, false)
}

fn publish_bundle(
    serving: &ServingPhysicalRuntime,
    journal_index: usize,
    position: u64,
    bytes: Vec<u8>,
    millis: u64,
    require_full: bool,
) -> Published {
    let mut bundle = serving.ordered_journal_bundle();
    if require_full {
        bundle = bundle.requiring_full_sync();
    }
    bundle
        .stage(
            journal(journal_index),
            OrderedJournalPublication::new(
                position,
                bytes,
                placement(),
                PhysicalMutationDeadline::after_milliseconds(millis).unwrap(),
            ),
        )
        .unwrap();
    bundle.publish_after_writer()
}

/// Appends one entry at a journal's tail, naming no position.
fn append_at_tail(
    serving: &ServingPhysicalRuntime,
    journal_index: usize,
    bytes: Vec<u8>,
    deadline: PhysicalMutationDeadline,
) -> Appended {
    serving
        .ordered_journal(journal(journal_index))
        .unwrap()
        .append_at_tail(OrderedJournalTailAppend::new(bytes, placement(), deadline))
}

/// One writer of a cohort: its journal, position and payload variant.
#[derive(Debug, Clone, Copy)]
struct Writer {
    journal: usize,
    position: u64,
    variant: u8,
}

impl Writer {
    fn bytes(self) -> Vec<u8> {
        payload(self.journal, self.position, self.variant)
    }
}

/// Runs `writers` as one cohort: while the court holds the Home journal
/// writer, each writer thread joins the queue in order, the first as the
/// leader blocked on the writer; releasing the writer lets the leader take
/// them all. Answers in writer order.
fn one_cohort(serving: &ServingPhysicalRuntime, writers: &[Writer]) -> Vec<Published> {
    one_mixed_cohort(serving, writers, |_| false)
}

fn one_mixed_cohort(
    serving: &ServingPhysicalRuntime,
    writers: &[Writer],
    requires_full: impl Fn(usize) -> bool,
) -> Vec<Published> {
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).unwrap();
    std::thread::scope(|threads| {
        let handles = serving
            .excluding_home_journal_writers(deadline, None, || {
                writers
                    .iter()
                    .enumerate()
                    .map(|(queued, writer)| {
                        let writer = *writer;
                        let full = requires_full(queued);
                        let handle = threads.spawn(move || {
                            publish_bundle(
                                serving,
                                writer.journal,
                                writer.position,
                                writer.bytes(),
                                30_000,
                                full,
                            )
                        });
                        let expires = std::time::Instant::now() + std::time::Duration::from_secs(5);
                        while serving.queued_group_commit_bundles() != queued + 1 {
                            assert!(
                                std::time::Instant::now() < expires,
                                "writer did not enqueue"
                            );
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
            .collect()
    })
}

/// Full WAL flushes the runtime's media performed so far.
fn full_syncs(serving: &ServingPhysicalRuntime) -> u64 {
    serving.media_counter_observer().snapshot().full_syncs()
}
