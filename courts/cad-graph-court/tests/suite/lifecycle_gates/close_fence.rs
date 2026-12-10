//! The close fence comes first: an operation a closing or closed home
//! refuses is refused before it does any work — before it lists schedules,
//! runs a memo producer or claims an idempotency key — so it answers
//! `HomeClosed` whatever it would have found.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;

use cad_graph_court::READER;
use worth_relational::{
    Error, HomeLifecycle, KeyedOutcome, KeyedRun, MemoRequest, MemoTag, Reproducibility, MAIN,
};
use worth_value::Value;

use super::world::{World, GRANTED, VALUE};

#[test]
fn firing_a_branch_without_schedules_is_refused_once_the_home_began_closing() {
    for &state in HomeLifecycle::ALL {
        let world = World::new(state, GRANTED);
        // `spare` was forked before any schedule was defined on `MAIN`.
        let fired = world.home.fire_due(world.spare);
        match state {
            HomeLifecycle::Open => assert!(fired.expect("fires nothing").is_empty()),
            HomeLifecycle::Closing | HomeLifecycle::Sealed | HomeLifecycle::Closed => {
                assert!(
                    matches!(fired, Err(Error::HomeClosed)),
                    "{state:?} {fired:?}"
                );
            }
        }
    }
}

#[test]
fn a_closing_home_refuses_a_memo_miss_before_running_its_producer_and_still_answers_a_recorded_entry(
) {
    let world = World::new(HomeLifecycle::Open, GRANTED);
    let view = world.home.view(MAIN, READER, None).expect("pins");
    let recorded = MemoRequest::new(1, [1; 32], Reproducibility::Exact);
    let (_, tag) = world
        .home
        .memoized(&view, recorded, |_| {
            Ok::<_, worth_relational::Error>(vec![Value::Int(1)])
        })
        .expect("records");
    assert_eq!(tag, MemoTag::Produced);
    assert!(matches!(world.home.close(), Err(Error::HoldersRemain(_))));
    assert_eq!(world.home.lifecycle(), HomeLifecycle::Closing);

    let ran = AtomicBool::new(false);
    let missed = MemoRequest::new(1, [2; 32], Reproducibility::Exact);
    let refused = world.home.memoized(&view, missed, |_| {
        ran.store(true, Ordering::SeqCst);
        Ok(vec![Value::Int(2)])
    });
    assert!(matches!(refused, Err(Error::HomeClosed)), "{refused:?}");
    assert!(
        !ran.load(Ordering::SeqCst),
        "the producer ran for a closing home"
    );

    let again = MemoRequest::new(1, [1; 32], Reproducibility::Exact);
    let (answer, tag) = world
        .home
        .memoized(&view, again, |_| Err(Error::HomeClosed))
        .expect("a recorded entry publishes nothing, so it still answers");
    assert_eq!((answer, tag), (vec![Value::Int(1)], MemoTag::Reused));
}

#[test]
fn a_closing_home_refuses_a_keyed_run_as_closed_rather_than_in_flight() {
    let world = World::new(HomeLifecycle::Open, GRANTED);
    let issued = world.home.clock().expect("reads the clock");
    let run = move || KeyedRun::new(MAIN, GRANTED, [7; 32], [8; 32], issued);
    let (started, start) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (home, item) = (world.home.clone(), world.item);
    let first = thread::spawn(move || {
        home.run_with_key(run(), |tx| {
            started.send(()).expect("signals");
            released.recv().expect("is released");
            tx.put(item, VALUE, vec![Value::Int(8)])
        })
        .map(drop)
    });
    start.recv().expect("the first run holds the key");
    assert!(matches!(world.home.close(), Err(Error::HoldersRemain(_))));

    let ran = AtomicBool::new(false);
    let second = world.home.run_with_key(run(), |_| {
        ran.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert!(
        matches!(second, Err(Error::HomeClosed)),
        "{:?}",
        second.map(|outcome| matches!(outcome, KeyedOutcome::InFlight))
    );
    assert!(!ran.load(Ordering::SeqCst));
    release.send(()).expect("releases");
    let _first = first.join().expect("the first run returns");
}
