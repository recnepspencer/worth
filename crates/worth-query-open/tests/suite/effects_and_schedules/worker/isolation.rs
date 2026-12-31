use super::Ops;
use super::{
    clock, opened, schedule, Acted, Duration, Error, File, Notify, Run, Temporal, Tick, MAIN,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use worth_query_decl::EntityId;
use worth_query_host::Session;
use worth_query_ops::OpsDraftExt;

fn simultaneous(session: &Session<Ops>) -> [EntityId; 4] {
    let (mut ids, _) = session
        .act(Run::fresh(session.principal(), File {}), |w, _| {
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
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, occurrence| {
            let id = occurrence.schedule();
            if id == first {
                return Err(worth_query_host::Error::observation_unavailable());
            }
            if id == third {
                return Err(worth_query_host::Error::invalid_report());
            }
            ran.send(id).unwrap();
            Ok(())
        })
        .on_error(move |error| {
            let Some(failures) = worth_query_ops::OpsErrorExt::schedule_failures(error) else {
                panic!("{error}")
            };
            let [(id, cause)] = failures else {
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
            (first, Error::observation_unavailable().spec().code),
            (third, Error::invalid_report().spec().code),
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
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, occurrence| {
            assert!(!first.swap(false, Ordering::SeqCst), "handler panic");
            ran.send(occurrence.ordinal()).unwrap();
            Ok(())
        })
        .on_error(move |error| {
            let Some(failures) = worth_query_ops::OpsErrorExt::schedule_failures(error) else {
                panic!("{error}")
            };
            let panicked = matches!(
                failures,
                [(_, cause)] if cause.interruption() == Some(worth_query_host::Interruption::WorkerPanicked)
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
    assert!(worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
}

#[test]
fn a_fatal_handler_error_stops_the_worker_and_remains_joinable() {
    let time = clock();
    let (home, session) = opened(&time);
    let [first, fatal, _, _] = simultaneous(&session);
    let (errors, failed) = mpsc::channel();
    let (started, calls) = mpsc::channel();
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, occurrence| {
            let id = occurrence.schedule();
            started.send(id).unwrap();
            if id == first {
                return Err(worth_query_host::Error::observation_unavailable());
            }
            Err(worth_store::Error::Crashed.into())
        })
        .on_error(move |error| {
            let Some(failures) = worth_query_ops::OpsErrorExt::schedule_failures(error) else {
                panic!("{error}")
            };
            let [(id, _)] = failures else {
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
        worth_query_ops::OpsHome::new(&home).tick_schedules(worth_query_ops::ScheduleTick {
            branch: MAIN,
            on_error: Some(&mut |_, _| panic!("observer failed")),
        })
    }));
    assert!(panic.is_err());
    let _registration = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(|_, _| Ok(()))
        .build()
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn an_operation_panic_completes_the_worker_ticket_and_reports_the_failure() {
    let (home, session) = opened(&clock());
    super::notify(&session, 7);
    let (errors, reported) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_effect::<super::Notice>(|_, _| panic!("driver failed"))
        .on_error(move |error| {
            errors
                .send(error.interruption() == Some(worth_query_host::Interruption::WorkerPanicked))
                .unwrap()
        })
        .build()
        .unwrap();
    assert_eq!(worker.step().unwrap(), 1);
    assert!(reported.try_recv().unwrap());
    assert_eq!(worker.step().unwrap(), 0);
}

fn check_fatal_variant(nested: bool) {
    let (home, session) = opened(&clock());
    let [first, second, _, _] = simultaneous(&session);
    let (started, calls) = mpsc::channel();
    let _registered = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, occurrence| {
            started.send(occurrence.schedule()).unwrap();
            let crash = Error::from(worth_store::Error::Crashed);
            Err(if nested {
                worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::ScheduleFailures(vec![(second, crash)]),
                )
            } else {
                crash
            })
        })
        .build()
        .unwrap();
    let check = |error: Error| {
        let cause = if nested {
            let Some(failures) = worth_query_ops::OpsErrorExt::schedule_failures(&error) else {
                panic!("{error:?}")
            };
            assert_eq!(failures.len(), 1);
            let (id, error) = &failures[0];
            assert_eq!(*id, second);
            error.clone()
        } else {
            error
        };
        assert!(
            matches!(cause, ref __e if __e.code() == "STORE_CRASHED"),
            "{cause:?}"
        );
    };
    let result = worth_query_ops::OpsHome::new(&home).tick_schedules(MAIN);
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [first]);
    check(result.unwrap_err());
    let mut seen = Vec::new();
    let result =
        worth_query_ops::OpsHome::new(&home).tick_schedules(worth_query_ops::ScheduleTick {
            branch: MAIN,
            on_error: Some(&mut |id, error| {
                seen.push(id);
                check(error);
            }),
        });
    assert_eq!(seen, [first]);
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [first]);
    check(result.unwrap_err());
}

#[test]
fn a_store_crash_preserves_the_fatal_variant_and_stops_siblings() {
    check_fatal_variant(false);
}

#[test]
fn a_nested_crash_preserves_the_fatal_variant_and_stops_siblings() {
    check_fatal_variant(true);
}

#[test]
fn a_tick_of_one_branch_never_contends_with_a_tick_of_another() {
    let time = clock();
    let (home, session) = opened(&time);
    let preview = session.branches().create("preview").unwrap();
    schedule(&session);
    let (inner, (sent, received)) = (home.clone(), mpsc::channel());
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, _| {
            // MAIN's tick is running on this very call stack.
            let fired = worth_query_ops::OpsHome::new(&inner)
                .tick_schedules(preview)
                .map(|fired| fired.len());
            sent.send(fired).unwrap();
            Ok(())
        })
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(worker.drain_due().unwrap(), 1);
    let inner = received.try_recv().unwrap();
    assert!(matches!(inner, Ok(0)), "{inner:?}");
}
