//! Local adapters use the durable ledger and the same graph as the daemon.
use super::{
    clock, enroll, expected_intent, intent, text, Edit, File, Notify, NotifyScheduleMode, Ops,
    OpsEditOp, OpsHooks, OpsNotifyOp, ScheduleActionKind, SendEffect, TemporalSpec, HOME,
};
use std::sync::{atomic::AtomicBool, mpsc, Arc, Mutex};
use std::time::Duration;
use worth_query_decl::{WorthBinaryValue, WorthEffect};
use worth_query_host::{Error, Home, Receipt, Session, Tick, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::EffectState;
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, Probe, ReconcileOutcome, Temporal,
};

#[derive(WorthBinaryValue, WorthEffect)]
#[worth(name = "ops.notice", destination = 7, operation = 11)]
pub struct Notice {
    pub ticket: u64,
}
mod clock_bounds;
mod isolation;
mod registration;

fn opened(time: &Arc<ManualClock>) -> (Home<Ops>, Session<Ops>) {
    opened_with_hooks(time, OpsHooks::default()).0
}

fn opened_with_hooks(
    time: &Arc<ManualClock>,
    hooks: OpsHooks,
) -> ((Home<Ops>, Session<Ops>), OpsHooks) {
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let (home, _) =
        worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(hooks.clone())
            .open()
            .unwrap();
    let session = home.session(enroll(&home, "watcher")).unwrap();
    ((home, session), hooks)
}

fn schedule(session: &Session<Ops>) {
    session
        .act(Edit::one(OpsEditOp::DefineSchedule {
            kind: ScheduleActionKind::Notify,
            name: text("page"),
            temporal: TemporalSpec::from_temporal(Temporal::AtOrAfter(Tick::new(2_000_000))),
        }))
        .unwrap();
}

fn enqueue(session: &Session<Ops>, ops: Vec<OpsNotifyOp>) -> Receipt {
    session
        .observe_publication(|session| {
            session.act(SendEffect {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1
}

fn notify(session: &Session<Ops>, ticket: u64) -> u64 {
    enqueue(session, vec![OpsNotifyOp::SendNotice { ticket }]).effects()[0]
}

#[test]
fn scheduled_message_is_decoded_again_for_a_probe_without_resending() {
    let time = clock();
    let hooks = OpsHooks {
        notify_schedule: Arc::new(Mutex::new(NotifyScheduleMode::SendNoticeOffset(41))),
        ..OpsHooks::default()
    };
    let ((home, session), _) = opened_with_hooks(&time, hooks);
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
        .on_schedule::<Notify>()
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
    let hooks = OpsHooks {
        notify_schedule: Arc::new(Mutex::new(NotifyScheduleMode::FailOnceThenNotice {
            failed: Arc::new(AtomicBool::new(true)),
            ticket: 2,
        })),
        ..OpsHooks::default()
    };
    let ((home, session), _) = opened_with_hooks(&time, hooks);
    schedule(&session);
    worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    let (sent, received) = mpsc::channel();
    let (errors, failed) = mpsc::channel();
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    drop(session);
    let worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<File>()
        .spawn()
        .unwrap();
    assert!(worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<File>()
        .build()
        .is_err());
    drop(worker);
    drop(
        worth_query_ops::HomeWorkerBuilder::new(&home)
            .on_schedule::<File>()
            .build()
            .unwrap(),
    );
    home.close().unwrap();
}

#[test]
fn a_schedule_only_worker_leaves_due_effects_pending() {
    let time = clock();
    let (tx, rx) = mpsc::channel();
    let hooks = OpsHooks {
        notify_schedule: Arc::new(Mutex::new(NotifyScheduleMode::RecordOrdinal(tx))),
        ..OpsHooks::default()
    };
    let ((home, session), _) = opened_with_hooks(&time, hooks);
    let id = notify(&session, 1);
    schedule(&session);
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let (sent, received) = mpsc::channel();
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::NestedWorkerDrain {
        home: home.clone(),
        sent,
    };
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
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
    let held = enqueue(&session, vec![OpsNotifyOp::SendOpsEffect { operation: 10 }]).effects()[0];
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
    let live = enqueue(&session, vec![OpsNotifyOp::SendOpsEffect { operation: 20 }]).effects()[0];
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
    let raw = Raw(expected_intent(12));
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
    let receipt = enqueue(
        &session,
        vec![
            OpsNotifyOp::SendOpsEffect { operation: 12 },
            OpsNotifyOp::SendNotice { ticket: 3 },
        ],
    );
    worker.drain_due().unwrap();
    assert_eq!(seen.try_iter().count(), 0);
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
    assert_eq!(seen.try_iter().count(), 1);
}

#[test]
fn a_probe_only_route_never_delegates_inline_sends_to_fallback() {
    let (home, session) = opened(&clock());
    let raw = Raw(expected_intent(12));
    let (errors, seen) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_reconcile::<Notice>(|_, _| unreachable!())
        .fallback(&raw)
        .on_error(move |_| errors.send(()).unwrap())
        .build()
        .unwrap();
    let receipt = enqueue(&session, vec![OpsNotifyOp::SendNotice { ticket: 3 }]);
    worker.drain_due().unwrap();
    assert_eq!(seen.try_iter().count(), 1);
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
    use worth_query_decl::lowering::BlobRef;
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
        ..intent(11).to_intent()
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
        .provide(OpsHooks::default())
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
