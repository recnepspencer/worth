use super::{
    clock, opened_with_hooks, schedule, text, Duration, Edit, Error, Notify, NotifyScheduleMode,
    Ops, OpsEditOp, OpsHooks, ScheduleActionKind, Temporal, TemporalSpec, Tick, MAIN,
};
use std::sync::{atomic::AtomicBool, mpsc, Arc};
use worth_query_decl::EntityId;
use worth_query_host::Session;

fn simultaneous(session: &Session<Ops>) -> [EntityId; 4] {
    let mut ids = session
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(
                ["a", "b", "c", "d"]
                    .into_iter()
                    .map(|name| OpsEditOp::DefineSchedule {
                        kind: ScheduleActionKind::Notify,
                        name: text(name),
                        temporal: TemporalSpec::from_temporal(Temporal::AtOrAfter(Tick::ZERO)),
                    })
                    .collect(),
            )
            .unwrap(),
        })
        .unwrap()
        .schedules;
    ids.sort_by_key(|key| key.id());
    ids.into_iter()
        .map(|key| key.id())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

#[test]
fn each_failure_is_identified_and_healthy_siblings_land_before_backoff() {
    let time = clock();
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    let [first, second, third, fourth] = simultaneous(&session);
    let (errors, reported) = mpsc::channel();
    let (ran, healthy) = mpsc::channel();
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::PerSchedule { first, third, ran };
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    schedule(&session);
    time.advance(Duration::from_secs(1)).unwrap();
    let (errors, failed) = mpsc::channel();
    let (ran, retry) = mpsc::channel();
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::PanicOnceThenRecord {
        first: Arc::new(AtomicBool::new(true)),
        ran,
    };
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    let [first, fatal, _, _] = simultaneous(&session);
    let (errors, failed) = mpsc::channel();
    let (started, calls) = mpsc::channel();
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::FailThenFatal { first, started };
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    schedule(&session);
    time.advance(Duration::from_secs(1)).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        worth_query_ops::OpsHome::new(&home).tick_schedules(worth_query_ops::ScheduleTick {
            branch: MAIN,
            on_error: Some(&mut |_, _| panic!("observer failed")),
        })
    }));
    assert!(panic.is_err());
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::Noop;
    let _registration = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let ((home, session), _) = opened_with_hooks(&clock(), OpsHooks::default());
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
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&clock(), hooks.clone());
    let [first, second, _, _] = simultaneous(&session);
    let (started, calls) = mpsc::channel();
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::Crash {
        nested: nested.then_some(second),
        started,
    };
    let _registered = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    let preview = session.branches().create("preview").unwrap();
    schedule(&session);
    let (sent, received) = mpsc::channel();
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::TickOtherBranch {
        home: home.clone(),
        branch: preview,
        sent,
    };
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(worker.drain_due().unwrap(), 1);
    let inner = received.try_recv().unwrap();
    assert!(matches!(inner, Ok(0)), "{inner:?}");
}
