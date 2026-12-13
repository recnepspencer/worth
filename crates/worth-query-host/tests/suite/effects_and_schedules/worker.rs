//! Local adapters use the durable ledger and the same graph as the daemon.
use super::{clock, enroll, intent, File, Notify, Ops, HOME};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Duration;
use worth_query_decl::{Declares, WorthBinaryValue};
use worth_query_host::{
    Acted, CursorKey, Dispatch, DriverOutcome, EffectDriver, EffectIntent, EffectState, Error,
    Home, HomeConfig, ManualClock, Probe, RamDisk, RamMedia, ReconcileOutcome, Run, Session,
    Temporal, Tick, WorthEffect, MAIN,
};

#[derive(WorthBinaryValue)]
#[worth(namespace = "ops.notice")]
struct Notice {
    ticket: u64,
}

impl WorthEffect for Notice {
    const DESTINATION: u64 = 7;
    const OPERATION: u64 = 11;
}
impl Declares<Notice> for Ops {}

fn opened(time: &Arc<ManualClock>) -> (Home<Ops>, Session<Ops>) {
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let (home, _) = Home::<Ops>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let session = home.session(enroll(&home, "watcher")).unwrap();
    (home, session)
}

fn schedule(session: &Session<Ops>) {
    session
        .act::<File, _>(Run::Fresh, session.principal(), None, |w| {
            w.schedule::<Notify>(b"page", Temporal::AtOrAfter(Tick::new(2_000_000)))
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn notify(session: &Session<Ops>, ticket: u64) -> u64 {
    session
        .act::<Notify, _>(Run::Fresh, session.principal(), None, |w| {
            w.send(&Notice { ticket })
        })
        .and_then(Acted::executed)
        .unwrap()
        .1
        .effects()[0]
}

#[test]
fn scheduled_message_is_decoded_again_for_a_probe_without_resending() {
    let time = clock();
    let (home, session) = opened(&time);
    let (tx, rx) = mpsc::channel();
    let mut worker = home
        .worker()
        .on_effect::<Notice>(move |send, message| {
            tx.send((
                send.pin().effect(),
                *send.key(),
                send.attempt().generation(),
                message.ticket,
            ))
            .unwrap();
            DriverOutcome::Uncertain
        })
        .on_reconcile::<Notice>(|probe, message| {
            assert_eq!(message.ticket, 42);
            assert_eq!(probe.intent().key(HOME), *probe.key());
            assert_eq!(probe.through_generation(), 1);
            ReconcileOutcome::Confirmed
        })
        .on_schedule::<Notify>(|w, occ| {
            w.send(&Notice {
                ticket: 41 + occ.ordinal(),
            })
        })
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    schedule(&session);
    worker.drain_due().unwrap();
    assert_eq!(worker.next_wake(), Some(Tick::new(2_000_000)));
    time.advance(Duration::from_secs(1)).unwrap();
    worker.wake();
    assert_eq!(worker.step().unwrap(), 1);
    assert!(rx.try_recv().is_err());
    worker.drain_due().unwrap();
    let (id, key, generation, ticket) = rx.try_recv().unwrap();
    assert_eq!(
        (key.destination, key.operation, generation, ticket),
        (7, 11, 1, 42)
    );
    let row = home.effects().effect(id).unwrap();
    assert_eq!(row.state(), EffectState::Uncertain);
    let due = row.next_due().unwrap().unix_micros();
    assert_eq!(
        worker.next_wake().unwrap().get(),
        u64::try_from(due).unwrap()
    );
    time.advance(Duration::from_micros(
        u64::try_from(due - 2_000_000).unwrap(),
    ))
    .unwrap();
    worker.drain_due().unwrap();
    let row = home.effects().effect(id).unwrap();
    assert_eq!(
        (row.state(), row.sends(), row.probes()),
        (EffectState::Completed, 1, 1)
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn threaded_worker_wakes_for_publication_retries_on_the_clock_and_joins() {
    let time = clock();
    let (home, session) = opened(&time);
    schedule(&session);
    home.tick_schedules(MAIN).unwrap();
    let fail = AtomicBool::new(true);
    let (sent, received) = mpsc::channel();
    let (errors, failed) = mpsc::channel();
    let worker = home
        .worker()
        .on_schedule::<Notify>(move |w, _| {
            if fail.swap(false, Ordering::SeqCst) {
                return Err(Error::ObservationUnavailable);
            }
            w.send(&Notice { ticket: 2 })
        })
        .on_effect::<Notice>(move |_, message| {
            sent.send(message.ticket).unwrap();
            DriverOutcome::Completed
        })
        .on_error(move |error| {
            errors
                .send(matches!(error, Error::ObservationUnavailable))
                .unwrap()
        })
        .spawn()
        .unwrap();
    let wait = Duration::from_secs(5);
    notify(&session, 1);
    assert_eq!(received.recv_timeout(wait).unwrap(), 1);
    time.advance(Duration::from_secs(1)).unwrap();
    worker.wake();
    assert!(failed.recv_timeout(wait).unwrap());
    time.advance(Duration::from_micros(249_999)).unwrap();
    // A second publication services the effect lane during backoff.
    notify(&session, 3);
    assert_eq!(received.recv_timeout(wait).unwrap(), 3);
    assert!(received.try_recv().is_err());
    time.advance(Duration::from_micros(1)).unwrap();
    worker.wake();
    assert_eq!(received.recv_timeout(wait).unwrap(), 2);
    worker.stop().unwrap();
    drop(session);
    home.close().unwrap();
}

#[test]
fn dropping_a_worker_releases_its_schedule_captures_and_registration() {
    let (home, session) = opened(&clock());
    let worker = home
        .worker()
        .on_schedule::<File>(move |_, _| {
            let _principal = session.principal();
            Ok(())
        })
        .spawn()
        .unwrap();
    assert!(home
        .worker()
        .on_schedule::<File>(|_, _| Ok(()))
        .build()
        .is_err());
    drop(worker);
    drop(
        home.worker()
            .on_schedule::<File>(|_, _| Ok(()))
            .build()
            .unwrap(),
    );
    home.close().unwrap();
}

#[test]
fn inert_fork_never_dispatches_and_missing_routes_preserve_uncertainty() {
    let time = clock();
    let (home, session) = opened(&time);
    let (errors, seen) = mpsc::channel();
    let mut worker = home
        .worker()
        .on_error(move |_| errors.send(()).unwrap())
        .build()
        .unwrap();
    let branch = session.branches().create("preview").unwrap();
    session.branches().switch(branch).unwrap();
    let held = notify(&session, 10);
    assert_eq!(worker.drain_due().unwrap(), 0);
    assert_eq!(home.effects().effect(held).unwrap().sends(), 0);
    assert!(seen.try_recv().is_err());
    session.branches().switch(MAIN).unwrap();
    let live = notify(&session, 20);
    worker.drain_due().unwrap();
    seen.try_recv().unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    worker.drain_due().unwrap();
    seen.try_recv().unwrap();
    let row = home.effects().effect(live).unwrap();
    assert_eq!(
        (row.state(), row.sends(), row.probes()),
        (EffectState::Uncertain, 1, 1)
    );
    assert_eq!(home.effects().effect(held).unwrap().sends(), 0);
}

#[test]
fn raw_fallback_handles_other_operations_but_never_malformed_typed_payloads() {
    struct Raw;
    impl EffectDriver for Raw {
        fn dispatch(&self, _: &Dispatch<'_>, msg: &EffectIntent) -> DriverOutcome {
            assert_eq!(msg, &intent(12));
            DriverOutcome::Completed
        }
        fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
            unreachable!()
        }
    }
    let (home, session) = opened(&clock());
    let raw = Raw;
    let (errors, seen) = mpsc::channel();
    let mut worker = home
        .worker()
        .on_effect::<Notice>(|_, _| unreachable!())
        .fallback(&raw)
        .on_error(move |_| errors.send(()).unwrap())
        .build()
        .unwrap();
    let (_, receipt) = session
        .act::<Notify, _>(Run::Fresh, session.principal(), None, |w| {
            w.send_effect(intent(12))?;
            w.send_effect(intent(11))
        })
        .and_then(Acted::executed)
        .unwrap();
    worker.drain_due().unwrap();
    let state = |i: usize| home.effects().effect(receipt.effects()[i]).unwrap().state();
    assert_eq!(state(0), EffectState::Completed);
    assert_eq!(state(1), EffectState::Uncertain);
    assert_eq!(seen.try_iter().count(), 1);
}
