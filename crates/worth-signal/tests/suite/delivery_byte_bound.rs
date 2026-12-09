//! A byte-bounded window retires its oldest items before it would hold more
//! charged bytes than its bound, so a stalled subscriber pins neither more
//! items nor more bytes than the window allows, and is told exactly what it
//! missed.

use std::num::NonZeroUsize;

use worth_exec::ChargedBytes;
use worth_signal::{Delivery, DeliveryWindow};

fn window(capacity: usize, max_bytes: u64) -> DeliveryWindow<u64> {
    DeliveryWindow::new(NonZeroUsize::new(capacity).expect("nonzero"))
        .with_max_bytes(ChargedBytes::new(max_bytes))
}

fn items(delivery: Delivery<u64>) -> Vec<u64> {
    match delivery {
        Delivery::Items(items) => items.iter().map(|item| **item).collect(),
        Delivery::Lagged { missed } => panic!("lagged by {missed}"),
    }
}

#[test]
fn five_4_byte_batches_under_a_10_byte_bound_keep_the_newest_two() {
    let mut window = window(100, 10);
    let reader = window.subscribe();
    for item in 1..=5 {
        window.publish_charged(item, ChargedBytes::new(4)).notify();
    }
    assert_eq!(window.len(), 2, "the item bound of 100 never applied");
    assert_eq!(window.retained_bytes(), ChargedBytes::new(8));
    assert_eq!(
        window.poll(reader).expect("poll"),
        Delivery::Lagged { missed: 3 }
    );
    assert_eq!(items(window.poll(reader).expect("poll")), [4, 5]);
}

#[test]
fn a_batch_larger_than_the_byte_bound_is_retired_as_it_is_published() {
    let mut window = window(8, 10);
    let reader = window.subscribe();
    window.publish_charged(1, ChargedBytes::new(3)).notify();
    window.publish_charged(2, ChargedBytes::new(11)).notify();
    assert_eq!((window.len(), window.next_sequence()), (0, 2));
    assert_eq!(window.retained_bytes(), ChargedBytes::ZERO);
    assert_eq!(
        window.poll(reader).expect("poll"),
        Delivery::Lagged { missed: 2 }
    );
    window.publish_charged(3, ChargedBytes::new(10)).notify();
    assert_eq!(items(window.poll(reader).expect("poll")), [3]);
}

#[test]
fn the_item_bound_still_evicts_when_the_bytes_fit() {
    let mut window = window(2, 1_000);
    let reader = window.subscribe();
    for item in 1..=5 {
        window.publish_charged(item, ChargedBytes::new(1)).notify();
    }
    assert_eq!(window.retained_bytes(), ChargedBytes::new(2));
    assert_eq!(
        window.poll(reader).expect("poll"),
        Delivery::Lagged { missed: 3 }
    );
    assert_eq!(items(window.poll(reader).expect("poll")), [4, 5]);
}

#[test]
fn a_stalled_subscriber_never_pins_more_than_either_bound() {
    let (capacity, max_bytes) = (16, 100);
    let mut window = window(capacity, max_bytes);
    let stalled = window.subscribe();
    let reader = window.subscribe();
    let mut received = 0u64;
    for item in 0..10_000u64 {
        window
            .publish_charged(item, ChargedBytes::new(item % 37))
            .notify();
        assert!(window.len() <= capacity, "item bound at {item}");
        assert!(
            window.retained_bytes().get() <= max_bytes,
            "byte bound at {item}"
        );
        if item % 3 == 0 {
            match window.poll(reader).expect("poll") {
                Delivery::Items(items) => received += items.len() as u64,
                Delivery::Lagged { missed } => received += missed,
            }
        }
    }
    let Delivery::Lagged { missed } = window.poll(stalled).expect("poll") else {
        panic!("the stalled subscriber lagged");
    };
    let rest = items(window.poll(stalled).expect("poll")).len() as u64;
    assert_eq!(
        missed + rest,
        10_000,
        "every item is missed or delivered once"
    );
    let rest = match window.poll(reader).expect("poll") {
        Delivery::Items(items) => items.len() as u64,
        Delivery::Lagged { missed } => {
            missed + items(window.poll(reader).expect("poll")).len() as u64
        }
    };
    assert_eq!(received + rest, 10_000);
}

#[test]
fn a_window_without_a_byte_bound_ignores_charged_bytes() {
    let mut window = DeliveryWindow::new(NonZeroUsize::new(3).expect("nonzero"));
    let reader = window.subscribe();
    for item in 1..=3u64 {
        window
            .publish_charged(item, ChargedBytes::new(u64::MAX / 2))
            .notify();
    }
    assert_eq!(window.max_bytes(), None);
    assert_eq!(items(window.poll(reader).expect("poll")), [1, 2, 3]);
}

#[test]
fn a_bound_near_u64_max_holds_when_the_charged_sum_overflows_u64() {
    let max = u64::MAX - 100;
    let mut window = window(8, max);
    let reader = window.subscribe();
    window.publish_charged(1, ChargedBytes::new(100)).notify();
    window
        .publish_charged(2, ChargedBytes::new(u64::MAX - 300))
        .notify();
    window.publish_charged(3, ChargedBytes::new(250)).notify();
    assert_eq!(
        window.retained_bytes(),
        ChargedBytes::new(250),
        "keeping item 2 too would hold u64::MAX - 50 bytes"
    );
    assert_eq!(
        window.poll(reader).expect("poll"),
        Delivery::Lagged { missed: 2 }
    );
    assert_eq!(items(window.poll(reader).expect("poll")), [3]);
}

#[test]
fn an_unbounded_window_counts_bytes_past_u64_max_without_drifting() {
    let mut window = DeliveryWindow::new(NonZeroUsize::new(2).expect("nonzero"));
    window
        .publish_charged(1, ChargedBytes::new(u64::MAX))
        .notify();
    window.publish_charged(2, ChargedBytes::new(10)).notify();
    assert_eq!(
        window.retained_bytes(),
        ChargedBytes::new(u64::MAX),
        "the report saturates"
    );
    window.publish_charged(3, ChargedBytes::new(5)).notify();
    assert_eq!(
        window.retained_bytes(),
        ChargedBytes::new(15),
        "evicting item 1 leaves exactly items 2 and 3"
    );
}
