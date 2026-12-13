use super::Ops;
use super::{
    clock, opened, schedule, Acted, Duration, Error, File, Notify, Run, Temporal, Tick, MAIN,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use worth_query_host::{EntityId, Session};

fn simultaneous(session: &Session<Ops>) -> [EntityId; 4] {
    let (mut ids, _) = session
        .act::<File, _>(Run::Fresh, session.principal(), None, |w| {
            let mut define = |name| w.schedule::<Notify>(name, Temporal::AtOrAfter(Tick::ZERO));
            Ok([define(b"a")?, define(b"b")?, define(b"c")?, define(b"d")?])
        })
        .and_then(Acted::executed)
        .unwrap();
    ids.sort();
    ids
}

#[test]
fn each_failure_is_identified_and_healthy_siblings_land_before_backoff() {
    let time = clock();
    let (home, session) = opened(&time);
    let [first, second, third, fourth] = simultaneous(&session);
    let (errors, reported) = mpsc::channel();
    let (ran, healthy) = mpsc::channel();
    let mut worker = home
        .worker()
        .on_schedule::<Notify>(move |_, occurrence| {
            let id = occurrence.schedule();
            if id == first {
                return Err(Error::ObservationUnavailable);
            }
            if id == third {
                return Err(Error::InvalidReport);
            }
            ran.send(id).unwrap();
            Ok(())
        })
        .on_error(move |error| {
            let Error::ScheduleFailures(failures) = error else {
                panic!("{error}")
            };
            let [(id, cause)] = failures.as_slice() else {
                panic!("{error}")
            };
            errors.send((*id, cause.spec().code)).unwrap();
        })
        .build()
        .unwrap();
    assert_eq!(worker.step().unwrap(), 1);
    assert_eq!(healthy.try_iter().collect::<Vec<_>>(), [second, fourth]);
    assert_eq!(
        reported.try_iter().collect::<Vec<_>>(),
        [
            (first, Error::ObservationUnavailable.spec().code),
            (third, Error::InvalidReport.spec().code),
        ]
    );
    assert_eq!(worker.drain_due().unwrap(), 0);
    assert_eq!(worker.next_wake(), Some(Tick::new(1_250_000)));
    time.advance(Duration::from_millis(250)).unwrap();
    assert_eq!(worker.step().unwrap(), 1);
    assert_eq!(reported.try_iter().count(), 2);
    assert!(healthy.try_recv().is_err());
}

#[test]
fn a_panicking_handler_is_reported_and_the_worker_retries_after_backoff() {
    let time = clock();
    let (home, session) = opened(&time);
    schedule(&session);
    time.advance(Duration::from_secs(1)).unwrap();
    let first = AtomicBool::new(true);
    let (errors, failed) = mpsc::channel();
    let (ran, retry) = mpsc::channel();
    let worker = home
        .worker()
        .on_schedule::<Notify>(move |_, occurrence| {
            assert!(!first.swap(false, Ordering::SeqCst), "handler panic");
            ran.send(occurrence.ordinal()).unwrap();
            Ok(())
        })
        .on_error(move |error| {
            let Error::ScheduleFailures(failures) = error else {
                panic!("{error}")
            };
            let panicked = matches!(
                failures.as_slice(),
                [(_, Error::Exec(worth_exec::Error::WorkerPanicked { .. }))]
            );
            errors.send(panicked).unwrap();
        })
        .spawn()
        .unwrap();
    let wait = Duration::from_secs(5);
    assert!(failed.recv_timeout(wait).unwrap());
    assert!(worker.is_running());
    time.advance(Duration::from_millis(250)).unwrap();
    worker.wake();
    assert_eq!(retry.recv_timeout(wait).unwrap(), 1);
    worker.stop().unwrap();
    assert!(home.tick_schedules(MAIN).unwrap().is_empty());
}

#[test]
fn a_fatal_handler_error_stops_the_worker_and_remains_joinable() {
    let time = clock();
    let (home, session) = opened(&time);
    let [first, fatal, _, _] = simultaneous(&session);
    let (errors, failed) = mpsc::channel();
    let (started, calls) = mpsc::channel();
    let worker = home
        .worker()
        .on_schedule::<Notify>(move |_, occurrence| {
            let id = occurrence.schedule();
            started.send(id).unwrap();
            if id == first {
                return Err(Error::ObservationUnavailable);
            }
            Err(worth_store::Error::Crashed.into())
        })
        .on_error(move |error| {
            let Error::ScheduleFailures(failures) = error else {
                panic!("{error}")
            };
            let [(id, _)] = failures.as_slice() else {
                panic!("{error}")
            };
            errors.send((*id, error.is_fatal())).unwrap();
        })
        .spawn()
        .unwrap();
    let wait = Duration::from_secs(5);
    assert_eq!(failed.recv_timeout(wait).unwrap(), (first, false));
    assert_eq!(failed.recv_timeout(wait).unwrap(), (fatal, true));
    assert_eq!(
        failed.recv_timeout(wait),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [first, fatal]);
    while worker.is_running() {
        std::thread::yield_now();
    }
    assert!(worker.stop().unwrap_err().is_fatal());
}

#[test]
fn an_unwinding_tick_observer_cannot_poison_the_next_turn() {
    let time = clock();
    let (home, session) = opened(&time);
    schedule(&session);
    time.advance(Duration::from_secs(1)).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        home.tick_schedules(worth_query_host::ScheduleTick {
            branch: MAIN,
            on_error: Some(&mut |_, _| panic!("observer failed")),
        })
    }));
    assert!(panic.is_err());
    let _registration = home
        .worker()
        .on_schedule::<Notify>(|_, _| Ok(()))
        .build()
        .unwrap();
    assert_eq!(home.tick_schedules(MAIN).unwrap().len(), 1);
}

#[test]
fn an_operation_panic_completes_the_worker_ticket_and_reports_the_failure() {
    let (home, session) = opened(&clock());
    super::notify(&session, 7);
    let (errors, reported) = mpsc::channel();
    let mut worker = home
        .worker()
        .on_effect::<super::Notice>(|_, _| panic!("driver failed"))
        .on_error(move |error| {
            errors
                .send(matches!(
                    error,
                    Error::Exec(worth_exec::Error::WorkerPanicked { .. })
                ))
                .unwrap()
        })
        .build()
        .unwrap();
    assert_eq!(worker.step().unwrap(), 1);
    assert!(reported.try_recv().unwrap());
    assert_eq!(worker.step().unwrap(), 0);
}
