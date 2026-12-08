use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use tokio::{
    sync::{oneshot, Notify},
    time::{advance, resume, timeout, Instant},
};
use worth_http::facade::{HttpLimits, HttpServerHandle, JsonBodyExtractor};
use worth_net::facade::{DaemonPumpPolicy, WorthNetDaemon};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionTimeController,
    observed::{ObservedPublication, ObservedValue},
};

use super::world;

mod schedule;
mod schedule_world;

#[tokio::test]
async fn drain_holds_daemon_admission_through_discarded_blocking_work() {
    let server = world::config(
        world::home(None, false),
        HttpLimits::default(),
        JsonBodyExtractor,
    )
    .build()
    .unwrap();
    let handle = server.handle();
    let entered = Arc::new(Notify::new());
    let (release, blocked) = std::sync::mpsc::channel();
    let (report, dropped) = oneshot::channel();
    let probe = PolicyDropProbe {
        handle: handle.clone(),
        report: Some(report),
    };
    let mut daemon = WorthNetDaemon::start(
        server,
        world::local_principal(),
        DaemonPumpPolicy::new(Duration::from_secs(10)).staging_gc({
            let entered = entered.clone();
            move |_| {
                let _probe = &probe;
                entered.notify_one();
                blocked.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(())
            }
        }),
    )
    .unwrap();
    timeout(Duration::from_secs(5), entered.notified())
        .await
        .unwrap();

    let mut shutdown = Box::pin(daemon.graceful_shutdown(Duration::from_secs(10)));
    tokio::select! {
        biased;
        result = &mut shutdown => panic!("drain finished while maintenance was blocked: {result:?}"),
        _ = tokio::task::yield_now() => {}
    }
    assert_eq!(handle.in_flight(), 1);
    release.send(()).unwrap();
    assert_eq!(
        timeout(Duration::from_secs(5), dropped)
            .await
            .unwrap()
            .unwrap(),
        1
    );
    let (report, worker) = shutdown.await.unwrap();
    worker.unwrap();
    assert_eq!(report.in_flight, 0);
}

struct PolicyDropProbe {
    handle: HttpServerHandle<world::DocumentSchema, world::Documents>,
    report: Option<oneshot::Sender<usize>>,
}

impl Drop for PolicyDropProbe {
    fn drop(&mut self) {
        let _ = self.report.take().unwrap().send(self.handle.in_flight());
    }
}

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

    wait_for_pump(&ran).await;
    assert_eq!(handle.in_flight(), 1);
    advance(Duration::from_millis(100)).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    daemon.wake();
    wait_for_pump(&ran).await;
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    resume();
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
    let start = Instant::now();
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
    wait_for_pump(&ran).await;
    time.advance(Duration::from_millis(89)).unwrap();
    advance(Duration::from_millis(89)).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    time.advance(Duration::from_millis(1)).unwrap();
    advance(Duration::from_millis(1)).await;
    wait_for_pump(&ran).await;
    assert_eq!(Instant::now() - start, Duration::from_millis(150));
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    let sample = observer
        .try_with_session(|session| session.observed().read::<world::DocumentObserved>(1))
        .unwrap();
    assert!(matches!(sample, ObservedValue::Stale { last_value: 7, .. }));

    resume();
    let (report, pump) = daemon
        .graceful_shutdown(Duration::from_secs(2))
        .await
        .unwrap();
    pump.unwrap();
    assert_eq!(report.in_flight, 0);
}

// The blocking watchdog keeps paused Tokio time under test control and bounds
// a missed notification using wall time.
async fn wait_for_pump(notice: &Notify) {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let mut watchdog =
        tokio::task::spawn_blocking(move || wait.recv_timeout(Duration::from_secs(5)));
    tokio::select! {
        _ = notice.notified() => {
            done.send(()).unwrap();
            watchdog.await.unwrap().unwrap();
        }
        result = &mut watchdog => panic!("daemon wake was missed: {result:?}"),
    }
}
