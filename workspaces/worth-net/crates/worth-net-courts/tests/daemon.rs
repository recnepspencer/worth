use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use tokio::{
    sync::Notify,
    time::{advance, timeout},
};
use worth_http::facade::{HttpLimits, JsonBodyExtractor};
use worth_net::facade::{DaemonPumpPolicy, WorthNetDaemon};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionTimeController,
    observed::{ObservedPublication, ObservedValue},
};

use super::world;

mod schedule;
mod schedule_world;

#[tokio::test(start_paused = true)]
async fn daemon_parks_without_wakes_and_releases_its_worker_lease_when_drained() {
    let home = world::home(None, false);
    let server = world::config(home, HttpLimits::default(), JsonBodyExtractor)
        .build()
        .unwrap();
    let handle = server.handle();
    let calls = Arc::new(AtomicUsize::new(0));
    let ran = Arc::new(Notify::new());
    let mut daemon = WorthNetDaemon::start(
        server,
        world::local_principal(),
        DaemonPumpPolicy::new(Duration::from_secs(2)).staging_gc({
            let calls = calls.clone();
            let ran = ran.clone();
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                ran.notify_one();
                Ok(())
            }
        }),
    )
    .unwrap();

    ran.notified().await;
    assert_eq!(handle.in_flight(), 1);
    advance(Duration::from_millis(100)).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    daemon.wake();
    ran.notified().await;
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    let (report, pump) = timeout(
        Duration::from_secs(5),
        daemon.graceful_shutdown(Duration::from_secs(2)),
    )
    .await
    .unwrap()
    .unwrap();
    pump.unwrap();
    assert_eq!(report.in_flight_at_fence, 1);
    assert_eq!(report.cancelled_at_deadline, 0);
    assert_eq!(handle.in_flight(), 0);
    assert!(!handle.is_ready());
}

#[tokio::test(start_paused = true)]
async fn daemon_sweeps_observation_at_the_original_deadline_after_it_starts_late() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let home = world::observed_home(time.clock());
    let observer = home
        .local_session(world::local_principal(), home.clock())
        .unwrap();
    observer
        .observed()
        .publish::<world::DocumentObserved>(ObservedPublication { key: 1, value: 7 })
        .unwrap();
    let observer = observer.into_owned();
    time.advance(Duration::from_millis(60)).unwrap();
    advance(Duration::from_millis(60)).await;

    let server = world::config(home, HttpLimits::default(), JsonBodyExtractor)
        .build()
        .unwrap();
    let ran = Arc::new(Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let policy = DaemonPumpPolicy::new(Duration::from_secs(2))
        .observed::<world::DocumentObserved>(1)
        .staging_gc({
            let ran = ran.clone();
            let calls = calls.clone();
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                ran.notify_one();
                Ok(())
            }
        });
    let mut daemon = WorthNetDaemon::start(server, world::local_principal(), policy).unwrap();
    ran.notified().await;
    time.advance(Duration::from_millis(89)).unwrap();
    advance(Duration::from_millis(89)).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    time.advance(Duration::from_millis(1)).unwrap();
    advance(Duration::from_millis(1)).await;
    timeout(Duration::from_millis(1), ran.notified())
        .await
        .expect("observed TTL wakes at t=150ms");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    let sample = observer
        .try_with_session(|session| session.observed().read::<world::DocumentObserved>(1))
        .unwrap();
    assert!(matches!(sample, ObservedValue::Stale { last_value: 7, .. }));

    let (report, pump) = daemon
        .graceful_shutdown(Duration::from_secs(2))
        .await
        .unwrap();
    pump.unwrap();
    assert_eq!(report.in_flight, 0);
}
