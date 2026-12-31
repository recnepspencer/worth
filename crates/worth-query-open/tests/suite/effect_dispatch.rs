//! The trusted driver sees only durable claims, and forked schedules
//! enqueue under the fork's own effect authority.

use worth_query_ops::EffectState;
mod isolation;
mod resumption;

use std::sync::Mutex;
use std::time::Duration;
use worth_query_ops::{Dispatch, EffectPin, Probe};

use worth_query_host::{Acted, HomeId, Run, TickSpan, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{
    DriveReport, DriverOutcome, EffectDriver, EffectIntent, EffectPosture, IdempotencyKey, Inbound,
    MissedTicks, ReconcileOutcome, Temporal,
};

use super::effects_and_schedules::{
    intent, ops, ticket, OpsNotifyOp, ScheduleActionKind, SendEffect, TemporalSpec,
};
use super::fixture::{clock, text, HOME};

struct Provider<'a> {
    ledger: &'a worth_query_host::Home<super::effects_and_schedules::Ops>,
    id: u64,
    answer: DriverOutcome,
    calls: Mutex<Vec<IdempotencyKey>>,
}

impl EffectDriver for Provider<'_> {
    fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome {
        let record = worth_query_ops::OpsHome::new(self.ledger)
            .effect(self.id)
            .unwrap();
        assert_eq!(send.origin(), record.origin());
        assert_eq!(record.intent(), intent);
        assert!(matches!(record.state(), EffectState::InFlight { .. }));
        self.calls.lock().unwrap().push(*send.key());
        self.answer
    }

    fn reconcile(&self, send: &Probe<'_>) -> ReconcileOutcome {
        assert_eq!(
            send.origin(),
            worth_query_ops::OpsHome::new(self.ledger)
                .effect(self.id)
                .unwrap()
                .origin()
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(self.ledger)
                .effect(self.id)
                .unwrap()
                .state(),
            EffectState::Uncertain
        );
        self.calls.lock().unwrap().push(*send.key());
        ReconcileOutcome::ProvenNotExecuted
    }
}

#[test]
fn only_proven_nonexecution_permits_resend_and_terminal_outcomes_stay_settled() {
    for (answer, terminal) in [
        (DriverOutcome::Failed, EffectState::Failed),
        (DriverOutcome::Completed, EffectState::Completed),
    ] {
        let clock = clock();
        let (home, session, _) = ops(&clock);
        let _row = ticket(&session);
        session
            .act(Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect {
                operation: 22,
            })))
            .and_then(Acted::executed)
            .unwrap();
        let ledger = &home;
        let id = worth_query_ops::OpsHome::new(ledger)
            .due_effects(1)
            .unwrap()[0]
            .id();
        let mut driver = Provider {
            ledger: &home,
            id,
            answer: DriverOutcome::Uncertain,
            calls: Mutex::default(),
        };
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .drive_effects(&driver, 0)
                .unwrap(),
            DriveReport::default()
        );
        let sent = worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 1)
            .unwrap();
        assert_eq!(
            (sent.dispatched, sent.uncertain, sent.reconciled),
            (1, 1, 0)
        );
        clock.advance(Duration::from_secs(1)).unwrap();
        let asked = worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 1)
            .unwrap();
        assert_eq!((asked.dispatched, asked.reconciled), (0, 1));
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .drive_effects(&driver, 1)
                .unwrap(),
            DriveReport::default()
        );
        clock.advance(Duration::from_secs(1)).unwrap();
        driver.answer = answer;
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .drive_effects(&driver, 1)
                .unwrap()
                .dispatched,
            1
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .effect(id)
                .unwrap()
                .state(),
            terminal
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .drive_effects(&driver, 1)
                .unwrap(),
            DriveReport::default()
        );
        assert_eq!(*driver.calls.lock().unwrap(), [intent(22).key(HOME); 3]);
    }
}

#[test]
fn forked_schedules_dispatch_only_new_intents_after_explicit_opt_in() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _row = ticket(&session);
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act(Run::fresh(SendEffect {
            ops: worth_query_decl::BoundedVec::new(vec![
                OpsNotifyOp::SendOpsEffect { operation: 99 },
                OpsNotifyOp::DefineSchedule {
                    kind: ScheduleActionKind::Notify,
                    name: text("notify"),
                    temporal: TemporalSpec::from_temporal(every),
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    let parent = worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap();
    let inherited = parent[0].id();
    let fork_id = HomeId::from_bytes([19; 16]);
    let config = |id| HomeConfig::new(id, clock.clone(), CursorKey::new([9; 32]));
    assert!(worth_query_ops::OpsHome::new(&home)
        .environment_fork(RamMedia::new(&RamDisk::new()), config(HOME))
        .is_err());
    let (fork, _) = worth_query_ops::OpsHome::new(&home)
        .environment_fork(RamMedia::new(&RamDisk::new()), config(fork_id))
        .unwrap();
    let ledger = &fork;
    assert!(!worth_query_ops::OpsHome::new(ledger)
        .effect(inherited)
        .unwrap()
        .is_dispatchable());
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect_posture()
            .unwrap(),
        EffectPosture::Inert
    );
    assert!(worth_query_ops::OpsHome::new(&fork)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(worth_query_ops::OpsHome::new(&fork)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    worth_query_ops::OpsHome::new(&fork)
        .set_schedule_posture(worth_query_ops::SchedulePosture::Running)
        .unwrap();
    let fired = worth_query_ops::OpsHome::new(&fork)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert!(fired[0].refused.is_none());
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap()
        .is_empty());
    let mut driver = Provider {
        ledger: &fork,
        id: inherited,
        answer: DriverOutcome::Completed,
        calls: Mutex::default(),
    };
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 8)
            .unwrap(),
        DriveReport::default()
    );
    worth_query_ops::OpsHome::new(ledger)
        .set_effect_posture(EffectPosture::Live)
        .unwrap();
    assert!(!worth_query_ops::OpsHome::new(ledger)
        .effect(inherited)
        .unwrap()
        .is_dispatchable());
    let due = worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap();
    assert_eq!(due.len(), 1);
    driver.id = due[0].id();
    assert_ne!(driver.id, inherited);
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 8)
            .unwrap()
            .dispatched,
        1
    );
    assert_eq!(
        *driver.calls.lock().unwrap(),
        [intent(fired[0].occurrence.ordinal()).key(fork_id)]
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(driver.id)
            .unwrap()
            .state(),
        EffectState::Completed
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap(),
        parent
    );
    assert!(worth_query_ops::OpsHome::new(&home)
        .effect(driver.id)
        .is_err());
}

#[test]
fn redoing_an_inherited_cancellation_never_makes_it_dispatchable() {
    let clock = clock();
    let (home, session, who) = ops(&clock);
    let row = ticket(&session);
    session
        .act(Run::fresh(SendEffect {
            ops: worth_query_decl::BoundedVec::new(vec![
                OpsNotifyOp::SetTicketSent {
                    ticket: row,
                    sent: 1,
                },
                OpsNotifyOp::SendOpsEffect { operation: 99 },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let id = worth_query_ops::OpsHome::new(&home).due_effects(1).unwrap()[0].id();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .effect(id)
            .unwrap()
            .state(),
        EffectState::Cancelled
    );
    let config = HomeConfig::new(HomeId::from_bytes([43; 16]), clock, CursorKey::new([9; 32]));
    let (fork, _) = worth_query_ops::OpsHome::new(&home)
        .environment_fork(RamMedia::new(&RamDisk::new()), config)
        .unwrap();
    let fork_session = fork.session(who).unwrap();
    fork_session
        .history()
        .redo(&fork_session.branch_head().unwrap())
        .unwrap();
    worth_query_ops::OpsHome::new(&fork)
        .set_effect_posture(EffectPosture::Live)
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&fork)
            .effect(id)
            .unwrap()
            .state(),
        EffectState::Pending
    );
    assert!(worth_query_ops::OpsHome::new(&fork)
        .due_effects(1)
        .unwrap()
        .is_empty());
    session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).due_effects(1).unwrap()[0].id(),
        id
    );
}

fn enqueue(session: &worth_query_host::Session<super::effects_and_schedules::Ops>, operation: u64) {
    let _row = ticket(session);
    session
        .act(Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect {
            operation,
        })))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn sibling_claims_never_settle_each_other_even_when_all_counters_match() {
    let clock = clock();
    let (home, _, who) = ops(&clock);
    let sibling = |id| {
        let config = HomeConfig::new(
            HomeId::from_bytes([id; 16]),
            clock.clone(),
            CursorKey::new([9; 32]),
        );
        let (fork, _) = worth_query_ops::OpsHome::new(&home)
            .environment_fork(RamMedia::new(&RamDisk::new()), config)
            .unwrap();
        worth_query_ops::OpsHome::new(&fork)
            .set_effect_posture(EffectPosture::Live)
            .unwrap();
        enqueue(&fork.session(who).unwrap(), u64::from(id));
        let effect = worth_query_ops::OpsHome::new(&fork).due_effects(1).unwrap()[0].id();
        let pin = dispatch_one(&fork, DriverOutcome::Accepted);
        (fork, pin, effect)
    };
    let (a, first, id) = sibling(50);
    let (b, second, other) = sibling(51);
    assert_eq!(id, other);
    for (fork, foreign, local) in [(&a, second, first), (&b, first, second)] {
        let ledger = worth_query_ops::OpsHome::new(fork);
        assert!(ledger
            .report_effect(foreign, ReconcileOutcome::Confirmed)
            .is_err());
        assert!(matches!(
            ledger
                .report_effect(local, ReconcileOutcome::Confirmed)
                .unwrap(),
            Inbound::Recorded(_)
        ));
        assert_eq!(ledger.effect(id).unwrap().state(), EffectState::Completed);
    }
}

pub(super) struct DuringCall<D, R> {
    pub(super) send: D,
    pub(super) poll: R,
}
impl<
        D: Fn(&Dispatch<'_>) -> DriverOutcome + Send + Sync,
        R: Fn(&Probe<'_>) -> ReconcileOutcome + Send + Sync,
    > EffectDriver for DuringCall<D, R>
{
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        (self.send)(send)
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        (self.poll)(probe)
    }
}
pub(super) fn dispatch_one(
    ledger: &worth_query_host::Home<super::effects_and_schedules::Ops>,
    answer: DriverOutcome,
) -> EffectPin {
    let pin = Mutex::new(None);
    let driver = DuringCall {
        send: |send: &Dispatch<'_>| {
            *pin.lock().unwrap() = Some(send.pin());
            answer
        },
        poll: |_: &Probe<'_>| panic!("unexpected question"),
    };
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 1)
            .unwrap()
            .dispatched,
        1
    );
    pin.into_inner().unwrap().unwrap()
}

#[test]
fn a_late_provider_answer_never_overwrites_a_newer_claim() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    enqueue(&session, 1);
    let ledger = &home;
    let id = worth_query_ops::OpsHome::new(ledger)
        .due_effects(1)
        .unwrap()[0]
        .id();
    let first = dispatch_one(ledger, DriverOutcome::Uncertain);
    clock.advance(Duration::from_secs(1)).unwrap();
    let driver = DuringCall {
        send: |_: &Dispatch<'_>| panic!("unexpected dispatch"),
        poll: |probe: &Probe<'_>| {
            assert_eq!(probe.through_generation(), 1);
            worth_query_ops::OpsHome::new(ledger)
                .report_effect(probe.pin(), ReconcileOutcome::ProvenNotExecuted)
                .unwrap();
            clock.advance(Duration::from_secs(1)).unwrap();
            dispatch_one(ledger, DriverOutcome::Uncertain);
            ReconcileOutcome::ProvenNotExecuted
        },
    };
    worth_query_ops::OpsHome::new(ledger)
        .drive_effects(&driver, 1)
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .report_effect(first, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(id)
            .unwrap()
            .generation(),
        2
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(id)
            .unwrap()
            .state(),
        EffectState::Uncertain
    );
}

#[test]
fn an_inert_switch_during_dispatch_stops_all_later_provider_calls() {
    for pending in 1..=3 {
        let clock = clock();
        let (home, session, _) = ops(&clock);
        let ledger = &home;
        enqueue(&session, 0);
        let id = worth_query_ops::OpsHome::new(ledger)
            .due_effects(1)
            .unwrap()[0]
            .id();
        dispatch_one(ledger, DriverOutcome::Uncertain);
        for operation in 1..=pending {
            enqueue(&session, operation);
        }
        let driver = DuringCall {
            send: |_: &Dispatch<'_>| {
                assert_eq!(
                    worth_query_ops::OpsHome::new(ledger)
                        .effect_posture()
                        .unwrap(),
                    EffectPosture::Live
                );
                worth_query_ops::OpsHome::new(ledger)
                    .set_effect_posture(EffectPosture::Inert)
                    .unwrap();
                DriverOutcome::Completed
            },
            poll: |_: &Probe<'_>| panic!("inert homes cannot ask providers"),
        };
        let report = worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 8)
            .unwrap();
        assert_eq!((report.dispatched, report.reconciled), (1, 0));
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .effect(id)
                .unwrap()
                .state(),
            EffectState::Uncertain
        );
        worth_query_ops::OpsHome::new(ledger)
            .set_effect_posture(EffectPosture::Live)
            .unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .due_effects(8)
                .unwrap()
                .len(),
            usize::try_from(pending - 1).unwrap()
        );
    }
}

#[test]
fn every_provider_question_obeys_the_latest_destination_scope() {
    for posture in [EffectPosture::Inert, EffectPosture::Scoped([8].into())] {
        let clock = clock();
        let (home, session, _) = ops(&clock);
        let ledger = &home;
        for operation in 1..=3 {
            enqueue(&session, operation);
            dispatch_one(ledger, DriverOutcome::Uncertain);
        }
        let driver = DuringCall {
            send: |_: &Dispatch<'_>| panic!("uncertain effects cannot dispatch"),
            poll: |_: &Probe<'_>| {
                assert_eq!(
                    worth_query_ops::OpsHome::new(ledger)
                        .effect_posture()
                        .unwrap(),
                    EffectPosture::Live
                );
                worth_query_ops::OpsHome::new(ledger)
                    .set_effect_posture(posture.clone())
                    .unwrap();
                ReconcileOutcome::Confirmed
            },
        };
        clock.advance(Duration::from_secs(1)).unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .drive_effects(&driver, 3)
                .unwrap()
                .reconciled,
            1
        );
        worth_query_ops::OpsHome::new(ledger)
            .set_effect_posture(EffectPosture::Live)
            .unwrap();
        let resume = DuringCall {
            send: |_: &Dispatch<'_>| panic!("uncertain effects cannot dispatch"),
            poll: |_: &Probe<'_>| ReconcileOutcome::Confirmed,
        };
        assert_eq!(
            worth_query_ops::OpsHome::new(ledger)
                .drive_effects(&resume, 3)
                .unwrap()
                .reconciled,
            2
        );
    }
}

#[test]
fn configuration_rejects_a_horizon_beyond_the_authority_clock_range() {
    let tick = Duration::from_micros(1);
    let horizon = Duration::from_micros(u64::try_from(i64::MAX).unwrap());
    let policy = worth_query_open::EffectRetry::new(tick, horizon, 1, 1, tick, tick).unwrap();
    assert!(HomeConfig::new(HOME, clock(), CursorKey::new([9; 32]))
        .effect_retry(policy)
        .is_err());
}

#[test]
fn a_provider_can_report_while_close_waits_for_a_session() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    enqueue(&session, 1);
    let ledger = &home;
    let pin = dispatch_one(ledger, DriverOutcome::Uncertain);
    assert!(home.close().is_err());
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(1)
        .is_err());
    worth_query_ops::OpsHome::new(ledger)
        .report_effect(pin, ReconcileOutcome::Confirmed)
        .unwrap();
    drop(session);
    home.close().unwrap();
}
