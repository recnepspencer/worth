//! The cohort queue's election, FIFO coalescing, pre-admission refusal and
//! unwinding leader, driven by real threads. Each scenario orders arrivals by
//! observing the queue itself, so cohort membership is deterministic.
use super::queue::{CohortAdmission, CohortQueue, LeaderTenure, MemberExit, QueueRefusal};
use super::{WaitControls, WalGroupCommitPolicy};
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use worth_execution::MonotonicClock;

type Queue = CohortQueue<u64, u64>;

fn clock() -> MonotonicClock {
    MonotonicClock::system()
}

fn never_stopped() -> Option<worth_execution::MapKernelStop> {
    None
}

fn controls<'a>(now: &'a dyn Fn() -> Instant) -> WaitControls<'a> {
    WaitControls {
        now,
        stopped: &never_stopped,
        poll: None,
    }
}

fn far(now: &dyn Fn() -> Instant) -> Instant {
    now() + Duration::from_secs(60)
}

/// Waits until `queued` members are queued and not yet taken.
fn await_queued(queue: &Queue, queued: usize) {
    while queue.queued() != queued {
        std::thread::yield_now();
    }
}

/// A leader that settles its cohort with each member's own item, counting
/// one shared sync per cohort and recording the cohort's members in order.
fn lead_and_settle(
    mut tenure: LeaderTenure<'_, u64, u64>,
    syncs: &AtomicUsize,
    cohorts: &Mutex<Vec<Vec<u64>>>,
) -> u64 {
    let queue = tenure.queue();
    let ticket = tenure.ticket();
    let cohort = tenure.take_cohort();
    syncs.fetch_add(1, Ordering::SeqCst);
    cohorts
        .lock()
        .unwrap()
        .push(cohort.iter().map(|member| member.item).collect());
    for member in cohort {
        tenure.settle(member.ticket, member.item);
    }
    drop(tenure);
    match queue.collect(ticket) {
        MemberExit::Settled(item) => item,
        _ => panic!("a leader settles its own member"),
    }
}

fn settled_or_lead(
    queue: &Queue,
    item: u64,
    syncs: &AtomicUsize,
    cohorts: &Mutex<Vec<Vec<u64>>>,
) -> u64 {
    let clock = clock();
    let now = || clock.now();
    match queue.submit(item, 1, far(&now), &controls(&now)) {
        CohortAdmission::Lead(tenure) => lead_and_settle(tenure, syncs, cohorts),
        CohortAdmission::Left(MemberExit::Settled(item)) => item,
        CohortAdmission::Left(_) => panic!("a live follower is settled"),
    }
}

#[test]
fn an_uncontended_submitter_leads_at_once_and_a_zero_linger_never_waits() {
    let queue = Queue::default();
    let clock = clock();
    let now = || clock.now();
    let CohortAdmission::Lead(mut tenure) = queue.submit(7, 1, far(&now), &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    // The default zero linger returns before it can sample a clock or wait.
    let panic_clock = || panic!("a zero linger never consults the clock");
    tenure.linger(far(&now), &controls(&panic_clock));
    let cohort = tenure.take_cohort();
    assert_eq!(cohort.iter().map(|m| m.item).collect::<Vec<_>>(), [7]);
    tenure.settle(cohort[0].ticket, 70);
    let ticket = tenure.ticket();
    drop(tenure);
    assert!(matches!(queue.collect(ticket), MemberExit::Settled(70)));
    assert!(
        matches!(
            queue.submit(8, 1, far(&now), &controls(&now)),
            CohortAdmission::Lead(_)
        ),
        "a released queue elects the next submitter at once"
    );
}

#[test]
fn a_configured_linger_waits_for_followers_at_least_its_window() {
    let queue = Queue::default();
    queue.set_policy(WalGroupCommitPolicy {
        max_leader_linger_us: 30_000,
        ..WalGroupCommitPolicy::default()
    });
    let clock = clock();
    let now = || clock.now();
    let CohortAdmission::Lead(tenure) = queue.submit(1, 1, far(&now), &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    let started = now();
    tenure.linger(far(&now), &controls(&now));
    assert!(now() - started >= Duration::from_millis(30));
}

#[test]
fn followers_arriving_during_a_leaders_write_coalesce_into_one_fifo_cohort() {
    let queue = Queue::default();
    let (syncs, cohorts) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let writing = AtomicBool::new(true);
    let clock = clock();
    let now = || clock.now();
    std::thread::scope(|threads| {
        let CohortAdmission::Lead(mut first) = queue.submit(0, 1, far(&now), &controls(&now))
        else {
            panic!("an empty queue elects its first submitter");
        };
        let mut followers = Vec::new();
        let (syncs_ref, cohorts_ref, writing_ref) = (&syncs, &cohorts, &writing);
        let leader = threads.spawn(move || {
            // Writer 0's write and sync are in flight until every follower
            // has queued behind it.
            let cohort = first.take_cohort();
            syncs_ref.fetch_add(1, Ordering::SeqCst);
            while writing_ref.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            cohorts_ref.lock().unwrap().push(vec![cohort[0].item]);
            first.settle(cohort[0].ticket, cohort[0].item);
            drop(first);
        });
        for item in 1..8 {
            await_queued(&queue, item as usize - 1);
            let (queue, syncs, cohorts) = (&queue, &syncs, &cohorts);
            followers.push(threads.spawn(move || settled_or_lead(queue, item, syncs, cohorts)));
        }
        await_queued(&queue, 7);
        writing.store(false, Ordering::SeqCst);
        leader.join().unwrap();
        let answers: Vec<u64> = followers.into_iter().map(|f| f.join().unwrap()).collect();
        assert_eq!(
            answers,
            (1..8).collect::<Vec<_>>(),
            "each member gets its own answer"
        );
    });
    assert_eq!(
        *cohorts.lock().unwrap(),
        [vec![0], (1..8).collect::<Vec<_>>()],
        "the seven followers form one cohort in arrival order"
    );
    let syncs = syncs.load(Ordering::SeqCst);
    assert!(syncs * 3 <= 8, "8 commits share {syncs} syncs");
}

#[test]
fn a_leader_that_unwinds_answers_every_taken_member_and_promotes_the_queue() {
    let queue = Queue::default();
    let clock = clock();
    let now = || clock.now();
    let (syncs, cohorts) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|threads| {
        let CohortAdmission::Lead(mut tenure) = queue.submit(0, 1, far(&now), &controls(&now))
        else {
            panic!("an empty queue elects its first submitter");
        };
        let mut taken = Vec::new();
        for item in 1..5 {
            await_queued(&queue, item as usize);
            let queue = &queue;
            taken.push(threads.spawn(move || {
                let now = || MonotonicClock::system().now();
                match queue.submit(item, 1, far(&now), &controls(&now)) {
                    CohortAdmission::Left(exit) => exit,
                    CohortAdmission::Lead(_) => panic!("a queued member waits for the leader"),
                }
            }));
        }
        await_queued(&queue, 5);
        let (allow_unwind, wait_to_unwind) = std::sync::mpsc::channel();
        let leader = threads.spawn(move || {
            let cohort = tenure.take_cohort();
            assert_eq!(cohort.len(), 5);
            wait_to_unwind.recv().unwrap();
            tenure.begin_shared_write();
            panic!("the leader unwinds inside the shared write");
        });
        // A member that queues after the cohort was taken is not stranded:
        // the unwinding leader's release promotes it to lead.
        await_queued(&queue, 0);
        let (queue_ref, syncs_ref, cohorts_ref) = (&queue, &syncs, &cohorts);
        let late = threads.spawn(move || settled_or_lead(queue_ref, 9, syncs_ref, cohorts_ref));
        await_queued(&queue, 1);
        allow_unwind.send(()).unwrap();
        assert!(
            leader.join().is_err(),
            "the leader's panic propagates to it"
        );
        for member in taken {
            assert!(matches!(
                member.join().unwrap(),
                MemberExit::LeaderLost {
                    effect_possible: true
                }
            ));
        }
        assert_eq!(late.join().unwrap(), 9);
    });
    assert_eq!(*cohorts.lock().unwrap(), [vec![9]]);
}

#[test]
fn a_queued_member_whose_deadline_elapses_leaves_before_admission() {
    let queue = Queue::default();
    let clock = clock();
    let now = || clock.now();
    let CohortAdmission::Lead(mut tenure) = queue.submit(0, 1, far(&now), &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    std::thread::scope(|threads| {
        let expired = threads.spawn(|| {
            let now = || clock.now();
            let expiry = now() + Duration::from_millis(20);
            match queue.submit(1, 1, expiry, &controls(&now)) {
                CohortAdmission::Left(exit) => exit,
                CohortAdmission::Lead(_) => panic!("a leader is active"),
            }
        });
        assert!(matches!(
            expired.join().unwrap(),
            MemberExit::Refused(QueueRefusal::DeadlineElapsed)
        ));
    });
    let cohort = tenure.take_cohort();
    assert_eq!(
        cohort.iter().map(|m| m.item).collect::<Vec<_>>(),
        [0],
        "the expired member never reaches a cohort"
    );
    tenure.settle(cohort[0].ticket, 0);
}

#[test]
fn a_stopped_request_leaves_the_queue_with_its_stop() {
    let queue = Queue::default();
    let clock = clock();
    let now = || clock.now();
    let _tenure = match queue.submit(0, 1, far(&now), &controls(&now)) {
        CohortAdmission::Lead(tenure) => tenure,
        CohortAdmission::Left(_) => panic!("an empty queue elects its first submitter"),
    };
    let stop = AtomicBool::new(false);
    std::thread::scope(|threads| {
        let stopped = threads.spawn(|| {
            let now = || clock.now();
            let check = || {
                stop.load(Ordering::SeqCst)
                    .then_some(worth_execution::MapKernelStop::Cancelled)
            };
            let controls = WaitControls {
                now: &now,
                stopped: &check,
                poll: Some(Duration::from_millis(5)),
            };
            match queue.submit(1, 1, far(&now), &controls) {
                CohortAdmission::Left(exit) => exit,
                CohortAdmission::Lead(_) => panic!("a leader is active"),
            }
        });
        await_queued(&queue, 2);
        stop.store(true, Ordering::SeqCst);
        assert!(matches!(
            stopped.join().unwrap(),
            MemberExit::Refused(QueueRefusal::Stopped(
                worth_execution::MapKernelStop::Cancelled
            ))
        ));
    });
    assert_eq!(queue.queued(), 1, "only the leader's own member remains");
}

#[test]
fn a_full_queue_refuses_a_submitter_whose_deadline_elapses_waiting_for_room() {
    let queue = Queue::default();
    queue.set_policy(WalGroupCommitPolicy {
        max_batch_bundles: NonZeroUsize::new(2).unwrap(),
        ..WalGroupCommitPolicy::default()
    });
    let clock = clock();
    let now = || clock.now();
    let CohortAdmission::Lead(mut tenure) = queue.submit(0, 1, far(&now), &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    std::thread::scope(|threads| {
        threads.spawn(|| {
            let now = || clock.now();
            let _ = queue.submit(1, 1, far(&now), &controls(&now));
        });
        await_queued(&queue, 2);
        let short = now() + Duration::from_millis(20);
        assert!(matches!(
            queue.submit(2, 1, short, &controls(&now)),
            CohortAdmission::Left(MemberExit::Refused(QueueRefusal::DeadlineElapsed))
        ));
        assert!(queue.queued() <= 2, "the refused submitter never queued");
        for member in tenure.take_cohort() {
            tenure.settle(member.ticket, member.item);
        }
    });
}

#[test]
fn a_cohort_takes_fifo_members_within_its_bundle_and_byte_caps() {
    let queue = Queue::default();
    queue.set_policy(WalGroupCommitPolicy {
        max_batch_bundles: NonZeroUsize::new(3).unwrap(),
        max_batch_bytes: NonZeroU64::new(100).unwrap(),
        max_leader_linger_us: 0,
    });
    let clock = clock();
    let now = || clock.now();
    // The head always rides, even past the byte cap.
    let CohortAdmission::Lead(mut tenure) = queue.submit(0, 150, far(&now), &controls(&now)) else {
        panic!("an empty queue elects its first submitter");
    };
    std::thread::scope(|threads| {
        for (item, bytes) in [(1, 40), (2, 40)] {
            await_queued(&queue, item as usize);
            let queue = &queue;
            threads.spawn(move || {
                let now = || MonotonicClock::system().now();
                let _ = queue.submit(item, bytes, far(&now), &controls(&now));
            });
        }
        await_queued(&queue, 3);
        let first = tenure.take_cohort();
        assert_eq!(first.iter().map(|m| m.item).collect::<Vec<_>>(), [0]);
        let mut second = tenure.take_cohort();
        assert_eq!(second.iter().map(|m| m.item).collect::<Vec<_>>(), [1, 2]);
        // A deferred member returns ahead of the queue and rides next.
        let deferred = second.split_off(1);
        tenure.defer_to_next_cohort(deferred);
        assert_eq!(queue.queued(), 1);
        for member in first.into_iter().chain(second) {
            tenure.settle(member.ticket, member.item);
        }
        let next = tenure.take_cohort();
        assert_eq!(next.iter().map(|m| m.item).collect::<Vec<_>>(), [2]);
        tenure.settle(next[0].ticket, 2);
    });
}
