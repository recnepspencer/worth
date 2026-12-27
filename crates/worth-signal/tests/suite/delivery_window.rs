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
fn a_large_logical_window_needs_only_the_slots_published() {
    let mut window = window(usize::MAX);
    let reader = window.subscribe();
    assert_eq!(window.capacity(), usize::MAX);
    window.publish(7).notify();
    assert_eq!(items(window.poll(reader).expect("poll")), [7]);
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

#[test]
fn a_panicking_subscriber_cannot_consume_another_subscribers_wake() {
    let mut window = window(4);
    let first = window.subscribe();
    let second = window.subscribe();
    let last = window.subscribe();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    window.on_dirty(first, || panic!("first")).unwrap();
    window
        .on_dirty(second, move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    window.on_dirty(last, || panic!("last")).unwrap();
    let wakes = window.publish(1);
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wakes.notify()))
        .expect_err("the first callback panicked");
    assert_eq!(failure.downcast_ref::<&str>(), Some(&"first"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(items(window.poll(second).unwrap()), [1]);
}

/// A callback that unwinds must not leave its signal marked as running:
/// the next wake still runs it.
#[test]
fn unwinding_dirty_callback_still_runs_on_the_next_wake() {
    let mut window = window(4);
    let reader = window.subscribe();
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    window
        .on_dirty(reader, move || {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("first wake unwinds");
            }
        })
        .expect("on_dirty");
    let wakes = window.publish(1);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wakes.notify()));
    assert!(unwound.is_err());
    window.poll(reader).expect("poll");
    window.publish(2).notify();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

/// Four threads publish 2,000 items each while the subscriber's callback,
/// run on whichever thread delivers the wake, drains the window. Every item
/// must reach the subscriber: a lost wake would strand the last ones.
#[test]
fn concurrent_publishers_never_lose_a_dirty_wake() {
    const PER_THREAD: u64 = 2_000;
    let shared = Arc::new(Mutex::new(DeliveryWindow::new(
        NonZeroUsize::new(1 << 14).expect("nonzero"),
    )));
    let reader = shared.lock().expect("lock").subscribe();
    let received = Arc::new(AtomicUsize::new(0));
    let (inner, count) = (Arc::clone(&shared), Arc::clone(&received));
    let drain = move || {
        let delivery = inner.lock().expect("lock").poll(reader).expect("poll");
        match delivery {
            Delivery::Items(items) => count.fetch_add(items.len(), Ordering::SeqCst),
            Delivery::Lagged { missed } => panic!("lagged by {missed}"),
        };
    };
    shared
        .lock()
        .expect("lock")
        .on_dirty(reader, drain)
        .expect("on_dirty");
    let publishers: Vec<_> = (0..4)
        .map(|_| {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                for item in 0..PER_THREAD {
                    let wakes = shared.lock().expect("lock").publish(item);
                    wakes.notify();
                }
            })
        })
        .collect();
    for publisher in publishers {
        publisher.join().expect("publisher");
    }
    assert_eq!(received.load(Ordering::SeqCst), 4 * PER_THREAD as usize);
}

#[test]
fn interrupts_preserve_retained_items_and_the_next_publish_arm() {
    let mut log = window(1);
    let id = log.subscribe();
    assert!(log.wake(id).unwrap().is_empty());
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    log.on_dirty(id, move || {
        observed.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    log.wake(id).unwrap().notify();
    assert_eq!(log.next_sequence(), 0);
    log.publish(7).notify();
    log.wake(id).unwrap().notify();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert!(log.publish(8).is_empty());
    assert_eq!(log.poll(id).unwrap(), Delivery::Lagged { missed: 1 });
    log.wake(id).unwrap().notify();
    assert_eq!(items(log.poll(id).unwrap()), [8]);
    let captured = log.wake(id).unwrap();
    log.on_dirty(id, || panic!("retired signal reached a replacement"))
        .unwrap();
    log.unsubscribe(id).unwrap();
    assert!(matches!(log.wake(id), Err(Error::UnknownSubscriber { .. })));
    captured.notify();
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert!(log.publish(9).is_empty());
}

#[test]
fn concurrent_interrupts_coalesce_while_a_data_callback_is_running() {
    use std::sync::Barrier;
    let mut log = window(1);
    let id = log.subscribe();
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Barrier::new(2));
    let observed = calls.clone();
    let hold = gate.clone();
    log.on_dirty(id, move || {
        if observed.fetch_add(1, Ordering::SeqCst) == 0 {
            hold.wait();
            hold.wait();
        }
    })
    .unwrap();
    let data = log.publish(1);
    std::thread::scope(|scope| {
        scope.spawn(move || data.notify());
        gate.wait();
        log.wake(id).unwrap().notify();
        log.wake(id).unwrap().notify();
        let during = calls.load(Ordering::SeqCst);
        gate.wait();
        assert_eq!(during, 1);
    });
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(items(log.poll(id).unwrap()), [1]);
}

#[test]
fn a_captured_invalidation_can_run_after_its_registration_is_gone() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let mut window = window(1);
    let reader = window.subscribe();
    window
        .on_dirty(reader, move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let wake = window.wake(reader).unwrap();
    window.unsubscribe(reader).unwrap();
    drop(window);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    wake.notify();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(Arc::strong_count(&calls), 1);
}

#[test]
fn exact_and_rebuilding_cursors_rearm_independently_after_lag() {
    let window = worth_signal::SharedWindow::new(NonZeroUsize::MIN);
    let exact = window.cursor();
    let latest = window.cursor();
    let wakes = Arc::new(AtomicUsize::new(0));
    let seen = wakes.clone();
    latest
        .listen(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    for value in 1..=3 {
        window.publish(value).notify();
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(exact.poll().unwrap(), (Vec::new(), 2));
    assert!(latest.changed().unwrap());
    assert!(!latest.changed().unwrap());
    window.publish(4).notify();
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert_eq!(exact.poll().unwrap(), (Vec::new(), 1));
    assert_eq!(exact.poll().unwrap(), (vec![Arc::new(4)], 0));
    assert!(latest.changed().unwrap());
    drop(exact);
    drop(latest);
    assert!(!window.observed());
}

#[test]
fn a_cursor_is_pending_until_it_has_read_past_every_gap_and_item() {
    let window = worth_signal::SharedWindow::new(NonZeroUsize::MIN);
    window.publish(0).notify();
    let reader = window.cursor();
    let wakes = Arc::new(AtomicUsize::new(0));
    let seen = wakes.clone();
    reader
        .listen(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    assert!(!reader.pending());
    window.publish(1).notify();
    assert!(reader.pending() && reader.pending());
    window.publish(2).notify();
    // Asking neither reads the items nor rearms the wake.
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(reader.poll().unwrap(), (Vec::new(), 1));
    assert!(reader.pending());
    assert_eq!(reader.poll().unwrap(), (vec![Arc::new(2)], 0));
    assert!(!reader.pending());
}

#[test]
fn eviction_can_retire_a_cursor_on_the_same_shared_window() {
    struct Payload {
        _reader: Option<worth_signal::DeliveryCursor<Payload>>,
    }
    let window = worth_signal::SharedWindow::new(NonZeroUsize::MIN);
    window
        .publish(Payload {
            _reader: Some(window.cursor()),
        })
        .notify();
    assert!(window.observed());
    window.publish(Payload { _reader: None }).notify();
    assert!(!window.observed());
}
