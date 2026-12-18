//! Nested operations share one request's workers: they never run more
//! pieces at once than the policy allows, never wait for a worker, and
//! answer exactly as serial.
use std::sync::atomic::{AtomicUsize, Ordering};

use worth_exec::{
    CancellationToken, ChargedBytes, Error, ExecutionBudget, ExecutionRequestPolicy, Work,
};

use crate::policies;

/// Pieces running right now, and the most that ever ran at once.
#[derive(Default)]
struct Concurrency {
    running: AtomicUsize,
    peak: AtomicUsize,
}

impl Concurrency {
    fn leaf(&self, work: &Work, value: u64) -> Result<u64, Error> {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        let mixed = (0..2_000u64).fold(value, |acc, step| acc.wrapping_mul(31).wrapping_add(step));
        self.running.fetch_sub(1, Ordering::SeqCst);
        work.charge(1, ChargedBytes::ZERO)?;
        Ok(mixed % 1_000)
    }
}

fn nested_maps(work: &Work, concurrency: &Concurrency) -> Result<Vec<u64>, Error> {
    let outer: Vec<u64> = (0..6).collect();
    work.map_ordered(&outer, |work, &a| {
        let middle: Vec<u64> = (0..5).map(|b| a * 10 + b).collect();
        let sums = work.map_ordered(&middle, |work, &b| {
            let inner: Vec<u64> = (0..4).map(|c| b * 10 + c).collect();
            let leaves = work.map_ordered(&inner, |work, &c| concurrency.leaf(work, c))?;
            Ok::<_, Error>(leaves.iter().sum::<u64>())
        })?;
        Ok(sums.iter().sum())
    })
}

#[test]
fn nested_maps_never_run_more_pieces_at_once_than_the_policy_allows() {
    let serial = {
        let work = Work::new(
            policies()[0],
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        (nested_maps(&work, &Concurrency::default()), work.ledger())
    };
    for policy in policies() {
        let concurrency = Concurrency::default();
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        assert_eq!(
            (nested_maps(&work, &concurrency), work.ledger()),
            serial,
            "{policy:?}"
        );
        let peak = concurrency.peak.load(Ordering::SeqCst);
        assert!(
            peak <= policy.max_workers().get(),
            "{policy:?} ran {peak} at once"
        );
    }
}

#[test]
fn deeply_nested_forks_and_maps_finish_with_one_or_two_workers() {
    fn tree(work: &Work, depth: u32) -> Result<u64, Error> {
        if depth == 0 {
            work.charge(1, ChargedBytes::ZERO)?;
            return Ok(1);
        }
        let (left, right) = work.fork_join(|w| tree(w, depth - 1), |w| tree(w, depth - 1))?;
        let spread = work.map_ordered(&[depth, depth], |w, &d| tree(w, d - 1))?;
        Ok(left + right + spread.iter().sum::<u64>())
    }
    for workers in [1, 2] {
        let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        assert_eq!(tree(&work, 6), Ok(4_096), "{workers} workers");
        assert_eq!(work.ledger().work_units(), 4_096);
        // Each level's fork and map run their sides side by side, one after
        // the other: the span doubles per level while the work quadruples.
        assert_eq!(work.ledger().span_units(), 64);
    }
}

#[test]
fn a_ceiling_met_inside_a_nested_map_answers_the_serial_refusal() {
    // A serial run reaches the second item with five units left, so the
    // inner charge passes the work ceiling first. A speculative run of the
    // second item started with the whole budget, where only the byte
    // ceiling refuses; that answer must not be kept.
    let budget = ExecutionBudget::new(Some(100), Some(ChargedBytes::new(5)));
    for policy in policies() {
        let work = Work::new(policy, budget, CancellationToken::never());
        let answer = work.map_ordered(&[0u8, 1], |work, &item| {
            if item == 0 {
                return work.charge(95, ChargedBytes::ZERO);
            }
            work.map_ordered(&[()], |work, ()| work.charge(10, ChargedBytes::new(10)))
                .map(drop)
        });
        assert_eq!(
            answer,
            Err(Error::WorkCeilingReached { ceiling: 100 }),
            "{policy:?}"
        );
        assert_eq!(work.ledger().work_units(), 95);
    }
}

#[test]
fn nested_kernel_maps_stay_on_the_dispatching_worker_in_order() {
    let work = Work::new(
        ExecutionRequestPolicy::Automatic(8.try_into().unwrap()),
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
    );
    let pair = std::sync::Barrier::new(2);
    let output = work
        .map_ordered(&[2, 1], |child, &a| {
            let worker = std::thread::current().id();
            pair.wait();
            let values = child.map_ordered(&[3, 2, 1], |_, &b| {
                assert_eq!(std::thread::current().id(), worker);
                Ok::<_, Error>(10 * a + b)
            })?;
            Ok::<_, Error>((worker, values))
        })
        .unwrap();
    assert_ne!(output[0].0, output[1].0);
    assert_eq!(output[0].1, [23, 22, 21]);
    assert_eq!(output[1].1, [13, 12, 11]);
}
