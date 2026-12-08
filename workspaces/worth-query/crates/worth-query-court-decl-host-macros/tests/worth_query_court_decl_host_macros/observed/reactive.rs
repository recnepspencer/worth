use std::{
    future::Future,
    pin::pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

use super::{
    open, session, ObservedPublication, ObservedValue, Sample, Status,
    WorthQueryAdmissionTimeController,
};

#[derive(Default)]
struct WakeCount(AtomicUsize);

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn same_tick_duplicate_is_cut_off_and_changed_payload_and_expiry_wake() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let home = open(None, &clock, 1);
    let session = session(&home, &clock, "first");
    let observed = session.observed();
    let watch = observed.watch::<Status<1>>(0).unwrap();
    let sample = ObservedPublication {
        key: 0,
        value: Sample { pending: 7 },
    };
    observed.publish::<Status<1>>(sample).unwrap();

    let wakes = Arc::new(WakeCount::default());
    let waker = Waker::from(Arc::clone(&wakes));
    let mut context = Context::from_waker(&waker);
    let generation = watch.generation();
    let mut changed = pin!(watch.changed_since(generation));
    assert!(changed.as_mut().poll(&mut context).is_pending());
    observed.publish::<Status<1>>(sample).unwrap();
    assert_eq!(wakes.0.load(Ordering::Relaxed), 0);
    assert_eq!(watch.generation(), generation);

    let changed_sample = Sample { pending: 8 };
    observed
        .publish::<Status<1>>(ObservedPublication {
            key: 0,
            value: changed_sample,
        })
        .unwrap();
    assert!(wakes.0.load(Ordering::Relaxed) > 0);
    assert!(
        matches!(changed.as_mut().poll(&mut context), Poll::Ready(Ok(ObservedValue::Fresh { value, .. })) if value == changed_sample)
    );

    let mut expired = pin!(watch.changed_since(watch.generation()));
    assert!(expired.as_mut().poll(&mut context).is_pending());
    let before = wakes.0.load(Ordering::Relaxed);
    time.advance(Duration::from_secs(14)).unwrap();
    assert_eq!(wakes.0.load(Ordering::Relaxed), before);
    time.advance(Duration::from_secs(2)).unwrap();
    assert!(wakes.0.load(Ordering::Relaxed) > before);
    assert!(
        matches!(expired.as_mut().poll(&mut context), Poll::Ready(Ok(ObservedValue::Stale { last_value, expired_at })) if last_value == changed_sample && expired_at == Duration::from_secs(15))
    );
}
