//! Questions waiting on each other across requests and workers: a cycle is
//! refused, never slept on.
use crate::suite::one_job::AskOnce;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_host::Confined;

use super::program::{
    each, report, request, rigged, summed, Assembly, Fan, Gauge, Measure, Report,
};
use super::scheduling::Meeting;
use crate::suite::fixture::answered;

const SHARED: Gauge = Gauge::Key(9);

#[test]
fn a_wait_cycle_through_another_worker_is_refused_instead_of_deadlocking() {
    let (held, asked) = <(Arc<Meeting>, Arc<Meeting>)>::default();
    let (holding, asking, meeting) = (held.clone(), asked.clone(), Meeting::default());
    let caller = thread::current().id();
    // One worker runs the holder's request and two the parent's.
    let (_home, s) = rigged(
        3,
        move |c, gauge| {
            if *gauge == SHARED {
                // Holds the shared child, then asks for the parent whose
                // worker waits for it.
                holding.join(2);
                asking.join(2);
                thread::sleep(Duration::from_millis(100));
                return Ok(answered(c.ask::<Report>(&Fan::keys([0, 1]))?));
            }
            meeting.join(2);
            if thread::current().id() == caller {
                return Ok(0);
            }
            // Only this worker waits. The caller, who owns the parent,
            // sleeps in the batch.
            asking.join(2);
            Ok(each(c, &[SHARED], false)?[0])
        },
        summed,
    );
    let (parent, holder) = thread::scope(|scope| {
        let holder = scope.spawn(|| s.pin()?.once::<Measure>(SHARED));
        held.join(2);
        let parent = request(&s, |ctx| report(ctx, &Fan::keys([0, 1])));
        (parent, holder.join().unwrap())
    });
    // Whichever side closes the cycle, neither can be answered.
    for refused in [parent, holder] {
        assert!(
            matches!(refused, Err(ref e) if e.code() == "HOST_MEMO_CYCLE"),
            "{refused:?}"
        );
    }
}

#[test]
fn a_child_asking_for_its_own_ancestor_is_refused_on_any_worker() {
    for count in [0, 2] {
        let ancestor = |c: &Confined<'_, Assembly, Measure>, _: &Gauge| {
            Ok(answered(c.ask::<Report>(&Fan::keys([0, 1]))?))
        };
        let (home, s) = rigged(count, ancestor, summed);
        let refused = request(&s, |ctx| report(ctx, &Fan::keys([0, 1])));
        assert!(
            matches!(refused, Err(ref e) if e.code() == "HOST_MEMO_CYCLE"),
            "{refused:?}"
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
    }
}

#[test]
fn a_fallback_for_a_cycle_that_can_open_is_not_kept() {
    let parent = Fan::keys([1]);
    let above = parent.clone();
    // The child asks for its parent, and answers one more than the parent
    // or nothing at all.
    let (_home, s) = rigged(
        0,
        move |c, _| Ok(c.ask::<Report>(&above).map_or(0, |sum| 1 + answered(sum))),
        summed,
    );
    let pin = s.pin().unwrap();
    // While the parent computes, the child can only fall back.
    assert_eq!(pin.once::<Report>(parent.clone()).unwrap(), 0);
    // On its own the same child is asked again below its parent instead.
    assert_eq!(pin.once::<Measure>(Gauge::Key(1)).unwrap(), 0);
    let stats = s.pin().unwrap();
    assert_eq!(stats.once::<Report>(parent).unwrap(), 0);
}

#[test]
fn cancelling_a_waiter_releases_its_worker_before_the_leader_lands() {
    use crate::suite::fixture::budget;
    use std::sync::{mpsc, Mutex};
    use worth_query_ops::CancellationSource;
    let (started, ready) = mpsc::channel();
    let (release, go) = mpsc::channel();
    let go = Mutex::new(go);
    let (_home, s) = rigged(
        2,
        move |_, gauge| {
            if *gauge == SHARED {
                started.send(()).unwrap();
                go.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(15))
                    .unwrap();
            }
            Ok(7)
        },
        summed,
    );
    let source = CancellationSource::new();
    let waiter = s
        .pin()
        .unwrap()
        .compute_job(budget(1000, 1 << 20), source.token())
        .unwrap();
    let (enter, entered) = mpsc::channel();
    let (done, completed) = mpsc::channel();
    thread::scope(|scope| {
        let leader = scope.spawn(|| s.pin()?.once::<Measure>(SHARED));
        ready.recv_timeout(Duration::from_secs(10)).unwrap();
        let session = &s;
        scope.spawn(move || {
            let result = waiter.run(|ctx| {
                enter.send(()).unwrap();
                ctx.ask::<Measure>(&SHARED)
            });
            let stop = result.unwrap_err().interruption();
            let other = session
                .pin()
                .unwrap()
                .once::<Measure>(Gauge::Key(3))
                .unwrap();
            done.send((stop, other)).unwrap();
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            completed.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        source.cancel();
        let outcome = completed.recv_timeout(Duration::from_secs(5));
        release.send(()).unwrap();
        assert_eq!(leader.join().unwrap().unwrap(), 7);
        assert_eq!(
            outcome.unwrap(),
            (Some(worth_query_host::Interruption::Cancelled), 7)
        );
    });
}
