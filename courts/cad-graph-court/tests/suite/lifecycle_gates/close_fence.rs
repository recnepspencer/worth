//! The close fence comes first: an operation a closing or closed home
//! refuses is refused before it does any work — before it lists schedules
//! or claims an idempotency key — so it answers `HomeClosed` whatever it
//! would have found.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;

use worth_relational::{Error, HomeLifecycle, KeyedOutcome, KeyedRun, MAIN};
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
    assert!(matches!(
        world.home.close(worth_relational::no_record),
        Err(Error::HoldersRemain(_))
    ));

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
