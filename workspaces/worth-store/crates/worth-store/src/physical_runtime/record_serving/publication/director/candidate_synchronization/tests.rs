//! The canonical-order take loop that runs a publication's candidate
//! synchronizations, on real worker threads. `Err` stands for a denied or
//! indeterminate synchronization. The cases mirror
//! `specs/lean/candidate_synchronization_fanout`.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::{every_taken_and, take_in_canonical_order};

const WORKER_COUNTS: [usize; 4] = [1, 2, 4, 16];

fn run(
    count: usize,
    workers: usize,
    fails: &[usize],
) -> (Vec<Option<Result<usize, usize>>>, Vec<usize>) {
    let executions = (0..count).map(|_| AtomicUsize::new(0)).collect::<Vec<_>>();
    let results = take_in_canonical_order(
        count,
        workers,
        |index| {
            executions[index].fetch_add(1, Ordering::Relaxed);
            if fails.contains(&index) {
                Err(index)
            } else {
                Ok(index)
            }
        },
        Result::is_err,
    );
    let executions = executions
        .iter()
        .map(|count| count.load(Ordering::Relaxed))
        .collect();
    (results, executions)
}

#[test]
fn every_index_is_taken_exactly_once_when_nothing_fails() {
    for workers in WORKER_COUNTS {
        for count in [0, 1, 5, 40] {
            let (results, executions) = run(count, workers, &[]);
            assert!(
                executions.iter().all(|&taken| taken == 1),
                "{workers} workers, {count} artifacts"
            );
            assert_eq!(
                results,
                (0..count).map(|index| Some(Ok(index))).collect::<Vec<_>>()
            );
            assert!(every_taken_and(&results, Result::is_ok));
        }
    }
}

#[test]
fn a_failure_refuses_and_leaves_only_later_indices_untaken() {
    for workers in WORKER_COUNTS {
        for failed in [0, 7, 39] {
            let (results, executions) = run(40, workers, &[failed]);
            assert!(executions.iter().all(|&taken| taken <= 1));
            assert_eq!(results[failed], Some(Err(failed)));
            for (index, result) in results.iter().enumerate() {
                if index <= failed {
                    assert!(
                        result.is_some(),
                        "{workers} workers left {index} untaken before {failed}"
                    );
                } else if let Some(result) = result {
                    assert_eq!(*result, Ok(index));
                }
            }
            assert!(!every_taken_and(&results, Result::is_ok));
        }
    }
}

#[test]
fn one_worker_takes_exactly_the_serial_prefix() {
    let (results, _) = run(40, 1, &[7, 20]);
    for (index, result) in results.iter().enumerate() {
        match index {
            0..7 => assert_eq!(*result, Some(Ok(index))),
            7 => assert_eq!(*result, Some(Err(7))),
            _ => assert_eq!(*result, None),
        }
    }
}

#[test]
fn an_untaken_or_failed_index_refuses_the_catalog_replacement() {
    let completed = |result: &Result<usize, usize>| result.is_ok();
    assert!(every_taken_and::<Result<usize, usize>>(&[], completed));
    assert!(every_taken_and(&[Some(Ok(0)), Some(Ok(1))], completed));
    assert!(!every_taken_and(&[Some(Ok(0)), None], completed));
    assert!(!every_taken_and(&[Some(Ok(0)), Some(Err(1))], completed));
}

/// With several workers, a second synchronization starts while the first is
/// still in flight; with one worker none ever does.
#[test]
fn several_workers_overlap_independent_synchronizations() {
    let overlapped = |workers| {
        let in_flight = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        take_in_canonical_order(
            4,
            workers,
            |_| {
                let now = in_flight.fetch_add(1, Ordering::AcqRel) + 1;
                most.fetch_max(now, Ordering::AcqRel);
                // Bounded wait for a peer, so a single worker cannot hang.
                for _ in 0..1_000_000 {
                    if most.load(Ordering::Acquire) > 1 {
                        break;
                    }
                    std::thread::yield_now();
                }
                in_flight.fetch_sub(1, Ordering::AcqRel);
            },
            |_| false,
        );
        most.load(Ordering::Acquire)
    };
    assert!(overlapped(4) > 1);
    assert_eq!(overlapped(1), 1);
}
