//! Leader linger bounds: early wake on cohort fill, non-self-expiry under
//! short deadlines, and immediate exit on cancellation.
use super::queue::{CohortAdmission, CohortQueue, WaitControls};
use super::WalGroupCommitPolicy;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use worth_execution::MonotonicClock;

type Queue = CohortQueue<u32, u32>;

fn controls<'a>(now: &'a dyn Fn() -> Instant) -> WaitControls<'a> {
    WaitControls {
        now,
        stopped: &|| None,
        poll: None,
    }
}

#[test]
fn leader_linger_wakes_early_when_a_follower_fills_the_cohort() {
    let queue = Queue::default();
    queue.set_policy(WalGroupCommitPolicy {
        max_batch_bundles: NonZeroUsize::new(2).unwrap(),
        max_leader_linger_us: 2_000_000,
        ..WalGroupCommitPolicy::default()
    });
    let clock = MonotonicClock::system();
    let now = || clock.now();
    let expiry = now() + Duration::from_secs(10);
    let CohortAdmission::Lead(mut tenure) = queue.submit(0, 1, expiry, &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    let start = now();
    std::thread::scope(|threads| {
        threads.spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            let now = || clock.now();
            let _ = queue.submit(1, 1, now() + Duration::from_secs(10), &controls(&now));
        });
        tenure.linger(expiry, &controls(&now));
        let elapsed = now().saturating_duration_since(start);
        assert!(
            elapsed < Duration::from_millis(500),
            "filling the cohort must wake the lingering leader early (elapsed {elapsed:?})"
        );
        for member in tenure.take_cohort() {
            tenure.settle(member.ticket, member.item);
        }
    });
}

#[test]
fn leader_linger_never_self_expires_a_short_deadline_and_stops_on_cancellation() {
    let queue = Queue::default();
    queue.set_policy(WalGroupCommitPolicy {
        max_batch_bundles: NonZeroUsize::new(4).unwrap(),
        max_leader_linger_us: 2_000_000,
        ..WalGroupCommitPolicy::default()
    });
    let clock = MonotonicClock::system();
    let now = || clock.now();
    let expiry = now() + Duration::from_millis(60);
    let CohortAdmission::Lead(mut tenure) = queue.submit(0, 1, expiry, &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    tenure.linger(expiry, &controls(&now));
    assert!(
        now() < expiry,
        "linger must cap below the leader's own deadline so it never self-expires"
    );
    let stop = AtomicBool::new(false);
    let stopped = || {
        stop.load(Ordering::SeqCst)
            .then_some(worth_execution::MapKernelStop::Cancelled)
    };
    let cancelling = WaitControls {
        now: &now,
        stopped: &stopped,
        poll: Some(Duration::from_millis(10)),
    };
    let far_expiry = now() + Duration::from_secs(10);
    let start = now();
    std::thread::scope(|threads| {
        threads.spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            stop.store(true, Ordering::SeqCst);
        });
        tenure.linger(far_expiry, &cancelling);
    });
    let elapsed = now().saturating_duration_since(start);
    assert!(
        elapsed < Duration::from_millis(500),
        "cancellation must end linger promptly (elapsed {elapsed:?})"
    );
    for member in tenure.take_cohort() {
        tenure.settle(member.ticket, member.item);
    }
}
