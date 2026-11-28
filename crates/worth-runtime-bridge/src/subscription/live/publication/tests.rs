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
