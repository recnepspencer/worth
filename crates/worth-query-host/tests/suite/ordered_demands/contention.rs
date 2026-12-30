//! Demands waiting on each other across requests and workers: a cycle is
//! refused, never slept on.
use crate::suite::one_job::DemandOnce;
use std::thread;
use std::time::Duration;

use worth_query_host::{Error, Reading};

use super::program::{assembly, report, request, workers, Measure, Report};
use super::scheduling::Meeting;

const SHARED: &[u8] = b"shared";

#[test]
fn a_wait_cycle_through_another_worker_is_refused_instead_of_deadlocking() {
    // One worker runs the holder's request and two the parent's.
    let (_home, s) = assembly(workers(3));
    let (held, asked) = (Meeting::default(), Meeting::default());
    let shared = Reading::for_rows(SHARED, &[]);
    let (parent, holder) = thread::scope(|scope| {
        let holder = scope.spawn(|| {
            // Holds the shared child, then demands the parent whose worker
            // waits for it.
            s.pin()?.ask_once::<Measure>(shared, |c, _| {
                held.join(2);
                asked.join(2);
                thread::sleep(Duration::from_millis(100));
                c.produce::<Report>(report(), |_, _| Ok(1))
            })
        });
        held.join(2);
        let meeting = Meeting::default();
        let caller = thread::current().id();
        let parent = request(&s, |ctx| {
            Ok(ctx.produce::<Report>(report(), |c, _| {
                let answers = c.produce_ordered::<Measure, _>(
                    ctx.work(),
                    &[[0u8], [1]],
                    |key| Reading::for_rows(key, &[]),
                    |c, _, _| {
                        meeting.join(2);
                        if thread::current().id() == caller {
                            return Ok(0);
                        }
                        // Only this worker waits. The caller, who owns the
                        // parent, sleeps in the batch.
                        asked.join(2);
                        c.produce::<Measure>(shared, |_, _| Ok(7))
                    },
                )?;
                Ok(answers.iter().sum())
            })?)
        });
        (parent, holder.join().unwrap())
    });
    let cyclic = |r: &Result<u64, Error>| matches!(r, Err(Error::CyclicProducerDependency));
    assert!(
        cyclic(&parent) != cyclic(&holder),
        "one side closes the cycle: {parent:?} {holder:?}"
    );
    match (parent, holder) {
        (Ok(sum), Err(_)) => assert_eq!(sum, 7, "the worker retried on its own"),
        (Err(_), Ok(answer)) => assert_eq!(answer, 1),
        both => panic!("{both:?}"),
    }
}

#[test]
fn a_child_demanding_its_own_ancestor_is_refused_on_any_worker() {
    for count in [0, 2] {
        let (home, s) = assembly(workers(count));
        let refused = request(&s, |ctx| {
            Ok(ctx.produce::<Report>(report(), |c, _| {
                let answers = c.produce_ordered::<Measure, _>(
                    ctx.work(),
                    &[[0u8], [1]],
                    |key| Reading::for_rows(key, &[]),
                    |c, _, _| c.produce::<Report>(report(), |_, _| Ok(1)),
                )?;
                Ok(answers.iter().sum())
            })?)
        });
        assert!(
            matches!(refused, Err(Error::CyclicProducerDependency)),
            "{refused:?}"
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
    }
}

#[test]
fn a_fallback_for_a_cycle_that_can_open_is_not_kept() {
    let (_home, s) = assembly(workers(0));
    let own = Reading::for_rows(b"own", &[]);
    let pin = s.pin().unwrap();
    let fallback = pin.ask_once::<Report>(report(), |c, _| {
        // The child asks for the parent that is still computing.
        c.produce::<Measure>(own, |c, _| {
            c.produce::<Report>(report(), |_, _| Ok(1)).or(Ok(0))
        })
    });
    assert_eq!(fallback.unwrap(), 0);
    // On its own the same child has no ancestor to wait for.
    let alone = pin.ask_once::<Measure>(own, |c, _| c.produce::<Report>(report(), |_, _| Ok(1)));
    assert_eq!(alone.unwrap(), 1);
}
