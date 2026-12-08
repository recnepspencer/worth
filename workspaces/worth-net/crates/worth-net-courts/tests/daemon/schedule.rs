use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use tokio::{
    sync::Notify,
    time::{advance, resume, Instant},
};
use worth_http::facade::{WorthHttpRouter, WorthHttpServer};
use worth_net::facade::{DaemonAftermathDispatch, DaemonPumpPolicy, WorthNetDaemon};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionTimeController,
    domain::WorthQueryClockCoordinate, temporal_contribution::WorthQueryTemporalCatchUpPolicy,
    SessionScheduleWake,
};

use super::{
    schedule_world::{open, principal, ReadRules, Recurrence},
    wait_for_pump,
};

#[tokio::test(start_paused = true)]
async fn recurring_schedule_wakes_the_daemon_at_its_deadline() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let home = open(time.clock());
    let clock_authority = home.desktop_clock::<Recurrence>().unwrap();
    let catch_up = WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap();
    let session = home.local_session(principal(), home.clock()).unwrap();
    session
        .schedule()
        .catch_up_until::<Recurrence>(
            &clock_authority,
            WorthQueryClockCoordinate::from_nanoseconds(0),
            catch_up,
        )
        .unwrap();
    let due = session
        .schedule()
        .next_wake_for::<Recurrence>()
        .unwrap()
        .expect("pending schedule wake");
    assert!(matches!(due, SessionScheduleWake::Logical(tick) if tick.nanoseconds() == 100_000_000));
    let monitor = session.into_owned();

    let start = Instant::now();
    let ran = Arc::new(Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let recovered = Arc::new(AtomicUsize::new(0));
    let fired = Arc::new(Notify::new());
    let policy = DaemonPumpPolicy::new(Duration::from_secs(2))
        .schedule::<Recurrence>(start, {
            let fired = fired.clone();
            move |session| {
                let nanos = start.elapsed().as_nanos().try_into().unwrap();
                let result = session.schedule().catch_up_until::<Recurrence>(
                    &clock_authority,
                    WorthQueryClockCoordinate::from_nanoseconds(nanos),
                    catch_up,
                )?;
                assert_eq!(result.fired(), 1);
                fired.notify_one();
                Ok(result.status().clone())
            }
        })
        .aftermath(NonZeroUsize::new(3).unwrap(), {
            let recovered = recovered.clone();
            move |_| {
                recovered.fetch_add(1, Ordering::Relaxed);
                Ok(DaemonAftermathDispatch::Processed)
            }
        })
        .staging_gc({
            let calls = calls.clone();
            let ran = ran.clone();
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                ran.notify_one();
                Ok(())
            }
        });
    let server = WorthHttpServer::builder(home, WorthHttpRouter::builder().build().unwrap())
        .build()
        .unwrap();
    let mut daemon = WorthNetDaemon::start(server, principal(), policy).unwrap();
    wait_for_pump(&ran).await;
    time.advance(Duration::from_millis(99)).unwrap();
    advance(Duration::from_millis(99)).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(recovered.load(Ordering::Relaxed), 3);
    time.advance(Duration::from_millis(1)).unwrap();
    advance(Duration::from_millis(1)).await;
    wait_for_pump(&fired).await;
    assert_eq!(Instant::now() - start, Duration::from_millis(100));
    let rows = monitor
        .try_with_session(|session| {
            session.query(ReadRules {
                hub: "hub".to_owned(),
            })
        })
        .unwrap();
    assert_eq!(rows[0].fired_count, 1);

    resume();
    let (report, pump) = daemon
        .graceful_shutdown(Duration::from_secs(2))
        .await
        .unwrap();
    pump.unwrap();
    assert_eq!(report.in_flight, 0);
}
