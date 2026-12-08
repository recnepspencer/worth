//! A bounded window never waits for its subscribers: laggards are told
//! exactly what they missed, and dirty callbacks never nest.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use worth_signal::{Delivery, DeliveryWindow, Error};

fn window(capacity: usize) -> DeliveryWindow<u64> {
    DeliveryWindow::new(NonZeroUsize::new(capacity).expect("nonzero"))
}

fn items(delivery: Delivery<u64>) -> Vec<u64> {
    match delivery {
        Delivery::Items(items) => items.iter().map(|item| **item).collect(),
        Delivery::Lagged { missed } => panic!("lagged by {missed}"),
    }
}

#[test]
fn burst_of_10_into_capacity_4_reports_exactly_6_missed_then_keeps_the_newest() {
    let mut window = window(4);
    let reader = window.subscribe();
    for item in 1..=10 {
        window.publish(item).notify();
    }
    assert_eq!(
        window.poll(reader).expect("poll"),
        Delivery::Lagged { missed: 6 }
    );
    assert_eq!(items(window.poll(reader).expect("poll")), [7, 8, 9, 10]);
    assert_eq!(items(window.poll(reader).expect("poll")), Vec::<u64>::new());
}

#[test]
fn publishing_stays_bounded_whatever_1000_idle_subscribers_lag() {
    let mut window = window(4);
    let readers: Vec<_> = (0..1000).map(|_| window.subscribe()).collect();
    for item in 0..10_000 {
        assert!(window.publish(item).is_empty());
    }
    assert_eq!(
        (window.len(), window.capacity(), window.next_sequence()),
        (4, 4, 10_000)
    );
    for reader in readers {
        assert_eq!(
            window.poll(reader).expect("poll"),
            Delivery::Lagged { missed: 9_996 }
        );
    }
}

#[test]
fn dirty_callback_wakes_once_per_catch_up_not_once_per_item() {
    let mut window = window(8);
    let reader = window.subscribe();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    window
        .on_dirty(reader, move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .expect("on_dirty");
    for item in 0..3 {
        window.publish(item).notify();
    }
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert_eq!(items(window.poll(reader).expect("poll")), [0, 1, 2]);
    window.publish(3).notify();
    assert_eq!(wakes.load(Ordering::Relaxed), 2);
}

/// The callback polls and publishes again through the shared window; the
/// wake that raises re-runs the callback after it returns instead of
/// nesting inside it, and nothing deadlocks.
#[test]
fn re_entrant_publish_from_on_dirty_runs_the_callback_again_without_nesting() {
    let shared = Arc::new(Mutex::new(window(4)));
    let reader = shared.lock().expect("lock").subscribe();
    let (depth, deepest, calls) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (inner, depth_in, deepest_in, calls_in) = (
        Arc::clone(&shared),
        Arc::clone(&depth),
        Arc::clone(&deepest),
        Arc::clone(&calls),
    );
    let callback = move || {
        let now = depth_in.fetch_add(1, Ordering::SeqCst) + 1;
        deepest_in.fetch_max(now, Ordering::SeqCst);
        let call = calls_in.fetch_add(1, Ordering::SeqCst) + 1;
        let wakes = {
            let mut window = inner.lock().expect("lock");
            window.poll(reader).expect("poll");
            (call < 5).then(|| window.publish(100 + call as u64))
        };
        if let Some(wakes) = wakes {
            wakes.notify();
        }
        depth_in.fetch_sub(1, Ordering::SeqCst);
    };
    shared
        .lock()
        .expect("lock")
        .on_dirty(reader, callback)
        .expect("on_dirty");

    let wakes = shared.lock().expect("lock").publish(1);
    wakes.notify();
    assert_eq!(
        (calls.load(Ordering::SeqCst), deepest.load(Ordering::SeqCst)),
        (5, 1)
    );
    assert_eq!(shared.lock().expect("lock").next_sequence(), 5);
}

#[test]
fn unsubscribed_reader_is_refused_and_owed_no_wake() {
    let mut window = window(2);
    let reader = window.subscribe();
    window
        .on_dirty(reader, || panic!("an unsubscribed reader was woken"))
        .expect("on_dirty");
    window.unsubscribe(reader).expect("unsubscribe");
    assert!(window.publish(1).is_empty());
    assert_eq!(
        window.poll(reader),
        Err(Error::UnknownSubscriber { subscriber: 0 })
    );
}
