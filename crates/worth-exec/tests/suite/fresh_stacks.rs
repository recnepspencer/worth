//! A piece carried on by another thread spends and stops as if called here.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread;

use super::super::{budget, policies};
use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, CancellationSource, ChargedBytes,
    Error, ExecutionRequestPolicy, HelperThreads, SharedWorkers, Work,
};

const STACK: usize = 1 << 20;

fn descend(work: &Work, depth: u32) -> Result<u32, Error> {
    // Well over what one test thread could hold at this depth.
    let frame = std::hint::black_box([depth; 16 << 10]);
    work.charge(1, ChargedBytes::ZERO)?;
    match depth {
        0 => Ok(0),
        _ => work
            .on_fresh_stack(STACK, |work| descend(work, depth - 1))
            .map(|below| below + frame[7] / depth),
    }
}

#[test]
fn a_descent_deeper_than_one_stack_charges_every_level_once() {
    for policy in policies() {
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        assert_eq!(descend(&work, 200), Ok(200));
        assert_eq!(work.ledger().work_units(), 201);
    }
}

#[test]
fn a_refusal_below_ends_the_request_and_is_seen_above() {
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        budget(Some(3), None),
        uncancellable_token(),
    );
    let refusals = work.refusals();
    let before = refusals.seen();
    let ignored: Result<(), Error> = work.on_fresh_stack(STACK, |work| {
        assert!(work.charge(4, ChargedBytes::ZERO).is_err());
        Ok(())
    });
    assert_eq!(ignored, Ok(()));
    assert_eq!(
        work.exceeded(),
        Some(Error::WorkCeilingReached { ceiling: 3 })
    );
    assert!(refusals.seen() > before);

    let source = CancellationSource::new();
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        source.token(),
    );
    let swallowed = work.on_fresh_stack(STACK, |work| {
        source.cancel();
        assert_eq!(work.checkpoint(), Err(Error::Cancelled));
        Ok::<_, Error>(())
    });
    assert_eq!(swallowed, Err(Error::Cancelled));
    assert_eq!(work.check_stop(), Err(Error::Cancelled));
}

#[test]
fn a_piece_keeps_the_callers_slot_and_scope() {
    let threads = HelperThreads::default();
    let team = SharedWorkers::new(ExecutionRequestPolicy::Automatic(2.try_into().unwrap()));
    let work = team
        .issue_root_work(unbounded_budget(), uncancellable_token())
        .reporting(&threads);
    let other = team.issue_root_work(unbounded_budget(), uncancellable_token());
    // Both slots are held. Waiting for a third would never return.
    let answer = work.run_admitted(|| {
        thread::scope(|scope| {
            let (held, release) = std::sync::mpsc::channel::<()>();
            let (ready, begun) = std::sync::mpsc::channel();
            let other = scope.spawn(move || {
                other.run_admitted(|| {
                    ready.send(()).unwrap();
                    release.recv().unwrap();
                    Ok::<_, Error>(())
                })
            });
            begun.recv().unwrap();
            let (answer, marked) = threads.scoped(|| {
                work.on_fresh_stack(STACK, |work| {
                    threads.mark_scope();
                    work.map_ordered(&[1, 2, 3], |_, n| Ok::<_, Error>(n * 2))
                })
            });
            held.send(()).unwrap();
            other.join().unwrap().unwrap();
            assert!(marked);
            answer
        })
    });
    assert_eq!(answer, Ok(vec![2, 4, 6]));
}

#[test]
fn a_panic_below_unwinds_through_the_caller_with_its_payload() {
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    );
    let caught = catch_unwind(AssertUnwindSafe(|| {
        work.on_fresh_stack(STACK, |work| -> Result<(), Error> {
            work.charge(5, ChargedBytes::ZERO)?;
            std::panic::resume_unwind(Box::new("below"))
        })
    }));
    assert_eq!(caught.unwrap_err().downcast_ref(), Some(&"below"));
    assert_eq!(work.ledger().work_units(), 5);
}

#[test]
fn a_stopped_descent_never_enters_the_continuation() {
    for latched in [false, true] {
        let source = CancellationSource::new();
        let work = issue_root_work(
            ExecutionRequestPolicy::Serial,
            unbounded_budget(),
            source.token(),
        );
        source.cancel();
        if latched {
            assert_eq!(work.checkpoint(), Err(Error::Cancelled));
        }
        let mut entered = false;
        let result = work.on_fresh_stack(STACK, |_| {
            entered = true;
            Ok::<_, Error>(42)
        });
        assert!(!entered);
        assert_eq!(result, Err(Error::Cancelled));
        assert_eq!(work.check_stop(), Err(Error::Cancelled));
    }
}
