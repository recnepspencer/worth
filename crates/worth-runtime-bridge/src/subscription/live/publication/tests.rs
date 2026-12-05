use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use super::*;
use crate::facade::{BackpressurePosture, DeliveryCoalescing};

#[derive(Default)]
struct WakeCount(AtomicUsize);

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn commits_wake_registered_tasks_and_changes_before_registration_are_observed() {
    let source = BridgeLivePublicationWindow::new(BridgeLiveSubscriptionOptions {
        coalescing: DeliveryCoalescing::KeepLatest,
        backpressure: BackpressurePosture::OverflowMarker,
    })
    .unwrap();
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let consumer = source.add_consumer(Some(wake.clone())).unwrap();
    let generation = wake.generation();
    let counter = Arc::new(WakeCount::default());
    let waker = Waker::from(counter.clone());
    let mut context = Context::from_waker(&waker);
    let mut parked = pin!(wake.changed_since(generation));
    assert_eq!(parked.as_mut().poll(&mut context), Poll::Pending);
    assert_eq!(counter.0.load(Ordering::Relaxed), 0);
    assert!(consumer.read().is_none());

    source.publish(Arc::new(10), None);
    assert_eq!(counter.0.load(Ordering::Relaxed), 1);
    assert_eq!(
        parked.as_mut().poll(&mut context),
        Poll::Ready(wake.generation())
    );
    source.publish(Arc::new(11), None);
    let mut late = pin!(wake.changed_since(generation));
    assert_eq!(
        late.as_mut().poll(&mut context),
        Poll::Ready(wake.generation())
    );
    let batch = consumer.read_one().unwrap();
    assert_eq!(batch.missed().coalesced, 1);
    assert_eq!(**batch.deliveries()[0].cause(), 11);
    consumer.acknowledge(&batch).unwrap();
    assert!(consumer.read().is_none());
}

#[test]
fn rejected_publications_stay_quiet_and_selection_panics_wake_for_closure() {
    let source = BridgeLivePublicationWindow::new(BridgeLiveSubscriptionOptions {
        coalescing: DeliveryCoalescing::KeepLatest,
        backpressure: BackpressurePosture::OverflowMarker,
    })
    .unwrap()
    .with_selection(Box::new(|event| match event {
        0 => false,
        1 => true,
        _ => panic!("selection failed"),
    }));
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let consumer = source.add_consumer(Some(wake.clone())).unwrap();
    let generation = wake.generation();

    source.publish(Arc::new(0), None);
    assert!(consumer.read().is_none());
    assert_eq!(wake.generation(), generation);

    source.publish(Arc::new(1), None);
    assert_eq!(wake.generation(), generation + 1);
    let batch = consumer.read_one().unwrap();
    assert_eq!(**batch.deliveries()[0].cause(), 1);
    consumer.acknowledge(&batch).unwrap();

    source.publish(Arc::new(2), None);
    assert_eq!(wake.generation(), generation + 2);
    assert!(!source.has_consumers());
}

#[test]
fn a_stalled_cursor_cannot_evict_another_consumers_pending_delivery() {
    for backpressure in [
        BackpressurePosture::OverflowMarker,
        BackpressurePosture::DropOldest,
        BackpressurePosture::BlockOrReject,
    ] {
        let window = BridgeLivePublicationWindow::new(BridgeLiveSubscriptionOptions {
            coalescing: DeliveryCoalescing::BoundedBatch(2),
            backpressure,
        })
        .unwrap();
        let slow = window.add_consumer(None).unwrap();
        let fast = [
            window.add_consumer(None).unwrap(),
            window.add_consumer(None).unwrap(),
        ];
        window.publish(Arc::new(1), None);
        for consumer in &fast {
            consumer.acknowledge(&consumer.read_one().unwrap()).unwrap();
        }
        window.publish(Arc::new(2), None);
        window.publish(Arc::new(3), None);
        for consumer in &fast {
            for expected in [2, 3] {
                let delivery = consumer.read_one().unwrap();
                assert_eq!(delivery.missed(), Default::default());
                assert_eq!(**delivery.deliveries()[0].cause(), expected);
                consumer.acknowledge(&delivery).unwrap();
            }
            assert!(consumer.read_one().is_none());
        }
        let stalled = slow.read().unwrap();
        match backpressure {
            BackpressurePosture::OverflowMarker => {
                assert_eq!(stalled.missed().overflowed, 2);
                assert_eq!(**stalled.deliveries()[0].cause(), 3);
            }
            BackpressurePosture::DropOldest => {
                assert_eq!(stalled.missed().dropped_oldest, 1);
                assert_eq!(**stalled.deliveries()[0].cause(), 2);
            }
            BackpressurePosture::BlockOrReject => {
                assert_eq!(stalled.missed().rejected, 1);
                assert_eq!(
                    stalled
                        .deliveries()
                        .iter()
                        .map(|entry| **entry.cause())
                        .collect::<Vec<_>>(),
                    [1, 2]
                );
            }
        }
        slow.acknowledge(&stalled).unwrap();
        window.publish(Arc::new(4), None);
        let recovered = slow.read_one().unwrap();
        assert_eq!(recovered.missed(), Default::default());
        assert_eq!(**recovered.deliveries()[0].cause(), 4);
        drop(fast);
        drop(slow);
        assert!(!window.has_consumers());
        assert!(window.retained_events().is_empty());
    }
}
