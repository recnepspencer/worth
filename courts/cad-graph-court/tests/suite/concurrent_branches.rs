//! One, sixteen and sixty-four threads each commit to their own branch at
//! once, every commit settling a derived output, on a home on files with
//! every branch power-loss durable. No commit on one branch is ever
//! refused for another's, every output is exact afterwards, and the
//! store's write-ahead log, whose leader syncs once for every record
//! appended while it waits, coalesces concurrent commits into fewer syncs
//! than commits. Throughput, p99 latency and syncs are reported.

use std::path::Path;
use std::sync::{Barrier, Mutex};
use std::time::Duration;
use std::{fs, thread};

use cad_graph_court::{clock, config, reader, SCOPE};
use worth_home::{CommitOutcome, ForkNote, Home};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, MAIN};
use worth_store::FsMedia;
use worth_value::{Clock, SystemClock};

use super::derived_fork_scaling::{doubled, int, CELL, DOUBLED, VALUE};

/// Commits each thread makes.
const COMMITS: usize = 24;

/// What one run of `threads` committers did.
struct Run {
    commits: usize,
    refused: usize,
    syncs: u64,
    elapsed: Duration,
    p99: Duration,
}

/// A home on files whose `threads` cells each hold a settled output, and
/// one durable fork of `MAIN` per thread.
fn home(threads: usize) -> (Home, Vec<(BranchId, EntityId)>) {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("concurrent-branches")
        .join(threads.to_string());
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    let media = FsMedia::open(&directory).unwrap();
    let home = Home::open(media, doubled(), config(&clock())).unwrap().0;
    let (cells, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            (0..threads)
                .map(|at| {
                    let cell = tx.create(CELL, at as u64 + 1, SCOPE)?;
                    tx.put(cell, VALUE, int(0))?;
                    Ok(cell)
                })
                .collect::<Result<Vec<EntityId>, _>>()
        })
        .unwrap();
    let lanes = cells
        .into_iter()
        .map(|cell| {
            let fork = home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None);
            (fork.unwrap(), cell)
        })
        .collect();
    (home, lanes)
}

fn run(threads: usize) -> Run {
    let (home, lanes) = home(threads);
    let monotonic = SystemClock::new();
    let before = home.media_counters();
    let barrier = Barrier::new(threads);
    let latencies = Mutex::new(Vec::with_capacity(threads * COMMITS));
    let started = monotonic.monotonic();
    let refused: usize = thread::scope(|scope| {
        let workers: Vec<_> = lanes
            .iter()
            .map(|&(branch, cell)| {
                let (home, barrier, latencies) = (&home, &barrier, &latencies);
                scope.spawn(move || {
                    let clock = SystemClock::new();
                    let mut refused = 0;
                    barrier.wait();
                    for at in 1..=COMMITS {
                        let begun = clock.monotonic();
                        let mut tx = home.begin(branch, None).unwrap();
                        tx.put(cell, VALUE, int(at as i64)).unwrap();
                        match home.commit(tx) {
                            CommitOutcome::Committed(receipt) => {
                                assert_eq!(receipt.derived().evaluated, 1);
                            }
                            _ => refused += 1,
                        }
                        let took = clock.monotonic().saturating_duration_since(begun);
                        latencies.lock().unwrap().push(took);
                    }
                    refused
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).sum()
    });
    let elapsed = monotonic.monotonic().saturating_duration_since(started);
    let syncs = home.media_counters().since(&before).full_syncs;
    for &(branch, cell) in &lanes {
        let mut tx = home.begin(branch, None).unwrap();
        assert_eq!(tx.get(cell, VALUE).unwrap(), Some(int(COMMITS as i64)));
        let doubled = int(2 * COMMITS as i64);
        assert_eq!(
            tx.get(cell, DOUBLED).unwrap(),
            Some(doubled),
            "an output is stale"
        );
    }
    let mut latencies = latencies.into_inner().unwrap();
    latencies.sort_unstable();
    let p99 = latencies[(latencies.len() * 99).div_ceil(100) - 1];
    Run {
        commits: threads * COMMITS,
        refused,
        syncs,
        elapsed,
        p99,
    }
}

#[test]
fn concurrent_commits_to_disjoint_branches_never_conflict_and_coalesce_their_syncs() {
    for threads in [1, 16, 64] {
        let run = run(threads);
        let per_second = run.commits as f64 / run.elapsed.as_secs_f64();
        println!(
            "concurrent branches: {threads} threads, {} commits in {:?}: \
             {per_second:.0} commits/s, p99 {:?}, {} syncs",
            run.commits, run.elapsed, run.p99, run.syncs
        );
        assert_eq!(run.refused, 0, "a disjoint branch commit was refused");
        if threads > 1 {
            assert!(
                run.syncs < run.commits as u64,
                "{threads} threads synced once per commit: {} syncs",
                run.syncs
            );
        }
    }
}
