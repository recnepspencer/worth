//! Sixteen compare-and-set writers race for one journal's next position.
//! A writer that loses is refused with `PositionConflict` carrying the
//! committed winner, proven to have had no effect and classified retryable
//! before effects; it retries past the winner and every writer completes.
//! Odd rounds mix tail appenders into the race: a tail append never
//! conflicts, and a compare-and-set writer it overtakes simply retries.
use super::{contend, payload, Watchdog, COMMITS_PER_THREAD, CONTENDED, THREADS};
use std::sync::Barrier;
use std::time::{Duration, Instant};
use worth_store::physical_runtime::{
    executor::RefusalDisposition, OrderedJournalBundleFailure, OrderedJournalEntry,
    OrderedJournalPublicationFailure, OrderedJournalPublished, ServingPhysicalRuntime,
};

const ROUNDS: usize = 4;

/// One writer's acknowledged commits and the conflicts it retried.
type WriterRun = (Vec<(OrderedJournalEntry, Vec<u8>)>, u64);

#[test]
fn sixteen_compare_and_set_writers_retry_refused_positions_to_completion() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let (mut slowest, mut conflicts) = (Duration::ZERO, 0);
    let location = dir.path().join("cas-contention");
    let acknowledged = contend(&location, ROUNDS, |serving, round| {
        let watchdog = Watchdog::start();
        let round_started = Instant::now();
        let runs = race(serving, round, watchdog);
        slowest = slowest.max(watchdog.assert_met(round, round_started));
        conflicts += runs.iter().map(|(_, refused)| refused).sum::<u64>();
        runs.into_iter()
            .flat_map(|(receipts, _)| receipts)
            .collect()
    });
    let commits = ROUNDS * THREADS * COMMITS_PER_THREAD;
    assert_eq!(acknowledged.len(), commits);
    assert!(
        conflicts > 0,
        "sixteen writers raced for the same positions"
    );
    println!(
        "GAP-013d compare-and-set: {commits} commits ({ROUNDS} rounds x {THREADS} threads x \
         {COMMITS_PER_THREAD}, odd rounds half tail appends), {conflicts} PositionConflict \
         refusals retried, 0 indeterminate, 0 hangs, slowest round {slowest:?}, total \
         including close and reopen verification {:?}",
        started.elapsed()
    );
}

/// Starts every writer on one barrier. In odd rounds odd writers append at
/// the tail; every other writer compares and sets.
fn race(serving: &ServingPhysicalRuntime, round: usize, watchdog: Watchdog) -> Vec<WriterRun> {
    let gate = Barrier::new(THREADS);
    std::thread::scope(|threads| {
        let handles: Vec<_> = (0..THREADS)
            .map(|writer| {
                let gate = &gate;
                let tail = round % 2 == 1 && writer % 2 == 1;
                threads.spawn(move || {
                    gate.wait();
                    if tail {
                        tail_writer(serving, round, writer, watchdog)
                    } else {
                        cas_writer(serving, round, writer, watchdog)
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("a writer completes"))
            .collect()
    })
}

/// Commits each payload at the head it last observed plus one, retrying
/// past every committed winner it is refused against.
fn cas_writer(
    serving: &ServingPhysicalRuntime,
    round: usize,
    writer: usize,
    watchdog: Watchdog,
) -> WriterRun {
    let access = serving.ordered_journal(super::journal(CONTENDED)).unwrap();
    let mut observed = access.head().unwrap().map_or(0, |entry| entry.position());
    let (mut receipts, mut refused) = (Vec::new(), 0);
    for commit in 0..COMMITS_PER_THREAD {
        let bytes = payload(round, writer, commit);
        loop {
            let position = observed + 1;
            let millis = watchdog.remaining_millis();
            let published =
                super::super::publish(serving, CONTENDED, position, bytes.clone(), millis);
            match published.as_ref().map(|published| published.entries()) {
                Ok([(_, OrderedJournalPublished::Committed(entry))]) => {
                    assert_eq!(entry.position(), position);
                    receipts.push((*entry, bytes));
                    observed = position;
                    break;
                }
                Err(
                    failure @ OrderedJournalBundleFailure::Journal {
                        failure: OrderedJournalPublicationFailure::PositionConflict(actual),
                        ..
                    },
                ) => {
                    assert_eq!(actual.position(), position, "the winner holds the position");
                    assert!(failure.proven_no_effect(), "a lost race has no effect");
                    assert_eq!(
                        failure.refusal_disposition(),
                        Some(RefusalDisposition::RetryableBeforeEffects)
                    );
                    refused += 1;
                    observed = actual.position();
                }
                other => panic!("round {round} writer {writer} at {position}: {other:?}"),
            }
        }
    }
    (receipts, refused)
}

fn tail_writer(
    serving: &ServingPhysicalRuntime,
    round: usize,
    writer: usize,
    watchdog: Watchdog,
) -> WriterRun {
    let receipts = (0..COMMITS_PER_THREAD)
        .map(|commit| {
            let bytes = payload(round, writer, commit);
            let deadline = watchdog.deadline();
            match super::super::append_at_tail(serving, CONTENDED, bytes.clone(), deadline) {
                Ok(OrderedJournalPublished::Committed(entry)) => (entry, bytes),
                other => panic!("round {round} tail writer {writer}: {other:?}"),
            }
        })
        .collect();
    (receipts, 0)
}
