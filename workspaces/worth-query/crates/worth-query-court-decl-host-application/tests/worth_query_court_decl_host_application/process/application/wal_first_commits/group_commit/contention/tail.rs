//! Sixteen tail appenders to one journal name no position: their cohorts'
//! leaders assign consecutive positions under the held Home journal writer,
//! so 8,000 concurrent commits finish with no conflict, no `WriterBusy` and
//! no stall, sharing WAL barriers, and reopen at positions `1..=8000`.
use super::{contend, payload, Watchdog, COMMITS_PER_THREAD, CONTENDED, THREADS};
use std::sync::Barrier;
use std::time::{Duration, Instant};
use worth_store::physical_runtime::{
    OrderedJournalEntry, OrderedJournalPublished, ServingPhysicalRuntime,
};

const ROUNDS: usize = 20;

#[test]
fn sixteen_tail_appenders_commit_eight_thousand_consecutive_entries_without_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let (mut slowest, mut syncs) = (Duration::ZERO, 0);
    let location = dir.path().join("tail-contention");
    let acknowledged = contend(&location, ROUNDS, |serving, round| {
        let before = super::super::full_syncs(serving);
        let (receipts, elapsed) = tail_round(serving, round);
        syncs += super::super::full_syncs(serving) - before;
        slowest = slowest.max(elapsed);
        receipts
    });
    let commits = ROUNDS * THREADS * COMMITS_PER_THREAD;
    assert_eq!(acknowledged.len(), commits);
    assert!(
        syncs < commits as u64,
        "concurrent tail appends share WAL barriers: {syncs} full syncs for {commits} commits"
    );
    println!(
        "GAP-013d tail appends: {commits} commits ({ROUNDS} rounds x {THREADS} threads x \
         {COMMITS_PER_THREAD}), 0 conflicts, 0 WriterBusy, {syncs} full syncs, slowest round \
         {slowest:?}, total including close and reopen verification {:?}",
        started.elapsed()
    );
}

/// One round: every writer appends its commits as soon as the barrier
/// opens. Every append must commit, and each writer's positions ascend.
fn tail_round(
    serving: &ServingPhysicalRuntime,
    round: usize,
) -> (Vec<(OrderedJournalEntry, Vec<u8>)>, Duration) {
    let watchdog = Watchdog::start();
    let started = Instant::now();
    let gate = Barrier::new(THREADS);
    let per_writer: Vec<Vec<(OrderedJournalEntry, Vec<u8>)>> = std::thread::scope(|threads| {
        let handles: Vec<_> = (0..THREADS)
            .map(|writer| {
                let gate = &gate;
                threads.spawn(move || {
                    gate.wait();
                    (0..COMMITS_PER_THREAD)
                        .map(|commit| {
                            let bytes = payload(round, writer, commit);
                            let deadline = watchdog.deadline();
                            let appended = super::super::append_at_tail(
                                serving,
                                CONTENDED,
                                bytes.clone(),
                                deadline,
                            );
                            match appended {
                                Ok(OrderedJournalPublished::Committed(entry)) => (entry, bytes),
                                other => panic!(
                                    "round {round} writer {writer} commit {commit}: {other:?}"
                                ),
                            }
                        })
                        .collect()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("a tail appender completes"))
            .collect()
    });
    for receipts in &per_writer {
        assert!(
            receipts
                .windows(2)
                .all(|pair| pair[0].0.position() < pair[1].0.position()),
            "a writer's sequential appends commit in its own order"
        );
    }
    let elapsed = watchdog.assert_met(round, started);
    (per_writer.into_iter().flatten().collect(), elapsed)
}
