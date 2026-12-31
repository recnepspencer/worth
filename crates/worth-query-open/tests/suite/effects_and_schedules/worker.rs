//! Local adapters use the durable ledger and the same graph as the daemon.
use super::{clock, enroll, intent, File, Notify, Ops, HOME};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Duration;
use worth_query_decl::WorthBinaryValue;
use worth_query_decl::WorthEffect;
use worth_query_host::{Acted, Committed, Draft, Error, Home, Run, Session, Tick, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::EffectState;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, Probe, ReconcileOutcome, Temporal,
};

#[derive(WorthBinaryValue)]
#[worth(name = "ops.notice")]
pub struct Notice {
    ticket: u64,
}

impl WorthEffect for Notice {
    const DESTINATION: u64 = 7;
    const OPERATION: u64 = 11;
}
mod clock_bounds;
mod isolation;
mod registration;

fn opened(time: &Arc<ManualClock>) -> (Home<Ops>, Session<Ops>) {
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let (home, _) =
        worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let session = home.session(enroll(&home, "watcher")).unwrap();
    (home, session)
}

fn schedule(session: &Session<Ops>) {
    session
        .act(Run::fresh(session.principal(), File {}), |w, _| {
            w.schedule::<Notify>(b"page", Temporal::AtOrAfter(Tick::new(2_000_000)))
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn enqueue(
    session: &Session<Ops>,
    mut send: impl FnMut(&mut Draft<'_, Ops, Notify>) -> Result<(), Error>,
) -> Committed {
    session
        .act(Run::fresh(session.principal(), Notify {}), |draft, _| {
            send(draft)
        })
        .and_then(Acted::executed)
        .unwrap()
        .1
}

fn notify(session: &Session<Ops>, ticket: u64) -> u64 {
    enqueue(session, |w| w.send(&Notice { ticket })).effects()[0]
}

#[test]
fn scheduled_message_is_decoded_again_for_a_probe_without_resending() {
    let time = clock();
    let (home, session) = opened(&time);
    let (tx, rx) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_effect::<Notice>(move |send, message| {
            tx.send((
                send.pin().effect(),
                *send.key(),
                send.attempt().generation(),
                message.ticket,
            ))
            .unwrap();
            Ok(DriverOutcome::Uncertain)
        })
        .on_reconcile::<Notice>(|probe, message| {
            assert_eq!(message.ticket, 42);
            assert_eq!(probe.intent().key(HOME), *probe.key());
            assert_eq!(probe.through_generation(), 1);
            Ok(ReconcileOutcome::Confirmed)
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
    let row = worth_query_ops::OpsHome::new(&home).effect(id).unwrap();
    assert_eq!(row.state(), EffectState::Uncertain);
    let due = row.next_due().unwrap();
    assert_eq!(worker.wake_deadline(), Some(due));
    let wait = u64::try_from(due.unix_micros() - 2_000_000).unwrap();
    time.advance(Duration::from_micros(wait)).unwrap();
    worker.drain_due().unwrap();
    let row = worth_query_ops::OpsHome::new(&home).effect(id).unwrap();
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
    worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    let fail = AtomicBool::new(true);
    let (sent, received) = mpsc::channel();
    let (errors, failed) = mpsc::channel();
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |w, _| {
            if fail.swap(false, Ordering::SeqCst) {
                return Err(worth_query_host::Error::observation_unavailable());
            }
            w.send(&Notice { ticket: 2 })
        })
        .on_effect::<Notice>(move |_, message| {
            sent.send(message.ticket).unwrap();
            Ok(DriverOutcome::Completed)
        })
        .on_error(move |error| {
            errors
                .send(
                    matches!(worth_query_ops::OpsErrorExt::schedule_failures(error),
                    Some([(_, cause)]) if cause.code() == "HOST_OBSERVATION_UNAVAILABLE"),
                )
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
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<File>(move |_, _| {
            let _principal = session.principal();
            Ok(())
        })
        .spawn()
        .unwrap();
    assert!(worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<File>(|_, _| Ok(()))
        .build()
        .is_err());
    drop(worker);
    drop(
        worth_query_ops::HomeWorkerBuilder::new(&home)
            .on_schedule::<File>(|_, _| Ok(()))
            .build()
            .unwrap(),
    );
    home.close().unwrap();
}

#[test]
fn a_schedule_only_worker_leaves_due_effects_pending() {
    let time = clock();
    let (home, session) = opened(&time);
    let id = notify(&session, 1);
    schedule(&session);
    let (tx, rx) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, occ| {
            tx.send(occ.ordinal()).unwrap();
            Ok(())
        })
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    worker.drain_due().unwrap();
    assert_eq!(rx.try_recv().unwrap(), 1);
    let row = worth_query_ops::OpsHome::new(&home).effect(id).unwrap();
    assert_eq!((row.state(), row.sends()), (EffectState::Pending, 0));
}

#[test]
fn draining_inside_a_schedule_backs_off_after_one_contended_turn() {
    let time = clock();
    let (home, session) = opened(&time);
    let inner = home.clone();
    let (sent, received) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>(move |_, _| {
            let (report, reported) = mpsc::sync_channel(1);
            let mut nested = worth_query_ops::HomeWorkerBuilder::new(&inner)
                .on_error(move |error| {
                    assert!(matches!(error, e if e.code() == "HOST_CONTENDED"));
                    // Fail on an immediate retry instead of hanging on regression.
                    report.try_send(()).unwrap();
                })
                .build()?;
            assert_eq!(nested.drain_due()?, 1);
            reported.try_recv().unwrap();
            sent.send(nested.next_wake()).unwrap();
            Ok(())
        })
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    schedule(&session);
    time.advance(Duration::from_secs(1)).unwrap();
    worker.drain_due().unwrap();
    assert_eq!(received.try_recv().unwrap(), Some(Tick::new(2_250_000)));
}

#[test]
fn inert_fork_never_dispatches_and_missing_routes_preserve_uncertainty() {
    let time = clock();
    let (home, session) = opened(&time);
    let (errors, seen) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_effect::<Notice>(|_, _| unreachable!())
        .on_error(move |_| errors.send(()).unwrap())
        .build()
        .unwrap();
    let branch = session.branches().create("preview").unwrap();
    session.branches().switch(branch).unwrap();
    let held = enqueue(&session, |w| w.send_effect(intent(10))).effects()[0];
    assert_eq!(worker.drain_due().unwrap(), 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .effect(held)
            .unwrap()
            .sends(),
        0
    );
    assert!(seen.try_recv().is_err());
    session.branches().switch(MAIN).unwrap();
    let live = enqueue(&session, |w| w.send_effect(intent(20))).effects()[0];
    worker.drain_due().unwrap();
    seen.try_recv().unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    worker.drain_due().unwrap();
    seen.try_recv().unwrap();
    let row = worth_query_ops::OpsHome::new(&home).effect(live).unwrap();
    assert_eq!(
        (row.state(), row.sends(), row.probes()),
        (EffectState::Uncertain, 1, 1)
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .effect(held)
            .unwrap()
            .sends(),
        0
    );
}

struct Raw(EffectIntent);
impl EffectDriver for Raw {
    fn dispatch(&self, _: &Dispatch<'_>, msg: &EffectIntent) -> DriverOutcome {
        assert_eq!(msg, &self.0);
        DriverOutcome::Uncertain
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        assert_eq!(probe.intent(), &self.0);
        ReconcileOutcome::Confirmed
    }
}

#[test]
fn a_send_only_route_keeps_its_probes_and_malformed_bytes_out_of_fallback() {
    let time = clock();
    let (home, session) = opened(&time);
    let raw = Raw(intent(12));
    let (errors, seen) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_effect::<Notice>(|_, message| {
            assert_eq!(message.ticket, 3);
            Ok(DriverOutcome::Uncertain)
        })
        .fallback(&raw)
        .on_error(move |_| errors.send(()).unwrap())
        .build()
        .unwrap();
    let receipt = enqueue(&session, |w| {
        w.send_effect(intent(12))?;
        w.send_effect(intent(11))?;
        w.send(&Notice { ticket: 3 })
    });
    worker.drain_due().unwrap();
    assert_eq!(seen.try_iter().count(), 1);
    time.advance(Duration::from_secs(1)).unwrap();
    worker.drain_due().unwrap();
    let state = |i: usize| {
        worth_query_ops::OpsHome::new(&home)
            .effect(receipt.effects()[i])
            .unwrap()
            .state()
    };
    assert_eq!(state(0), EffectState::Completed);
    assert_eq!(state(1), EffectState::Uncertain);
    assert_eq!(state(2), EffectState::Uncertain);
    assert_eq!(seen.try_iter().count(), 2);
}

#[test]
fn a_probe_only_route_never_delegates_inline_sends_to_fallback() {
    let (home, session) = opened(&clock());
    let raw = Raw(intent(12));
    let (errors, seen) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_reconcile::<Notice>(|_, _| unreachable!())
        .fallback(&raw)
        .on_error(move |_| errors.send(()).unwrap())
        .build()
        .unwrap();
    let receipt = enqueue(&session, |w| {
        w.send_effect(intent(11))?;
        w.send(&Notice { ticket: 3 })
    });
    worker.drain_due().unwrap();
    assert_eq!(seen.try_iter().count(), 2);
    for &id in receipt.effects() {
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .effect(id)
                .unwrap()
                .state(),
            EffectState::Uncertain
        );
    }
}

#[test]
fn a_blob_on_a_typed_route_uses_the_raw_driver() {
    use worth_query_decl::BlobRef;
    use worth_query_ops::EffectPayload;
    let time = clock();
    let disk = RamDisk::new();
    // Only a system transaction may commit a blob effect.
    let schema = worth_relational::Schema::builder()
        .program_name("ops.core")
        .build()
        .unwrap();
    let config = worth_home::HomeConfig::new(HOME, time.clone());
    let (source, _) = worth_home::Home::open(RamMedia::new(&disk), schema, config).unwrap();
    let digest = source.blobs().put(b"page").unwrap().to_bytes();
    let raw = Raw(EffectIntent {
        payload: EffectPayload::Blob(BlobRef::new(digest, digest, 4)),
        ..intent(11)
    });
    let (_, receipt) = source
        .act(MAIN, |tx| {
            tx.enqueue_effect(raw.0.clone());
            Ok(())
        })
        .unwrap();
    source.close().unwrap();
    drop(source);
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let (home, _) = worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&disk), config)
        .open()
        .unwrap();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_effect::<Notice>(|_, _| unreachable!())
        .on_reconcile::<Notice>(|_, _| unreachable!())
        .fallback(&raw)
        .build()
        .unwrap();
    worker.drain_due().unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    worker.drain_due().unwrap();
    let row = worth_query_ops::OpsHome::new(&home)
        .effect(receipt.effects()[0])
        .unwrap();
    assert_eq!(row.state(), EffectState::Completed);
}
