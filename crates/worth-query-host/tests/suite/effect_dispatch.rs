//! The trusted driver sees only durable claims, and forked schedules
//! enqueue under the fork's own effect authority.

use std::cell::RefCell;
use std::time::Duration;

use worth_query_host::{
    Acted, CursorKey, DriveReport, DriverOutcome, EffectDriver, EffectIntent, EffectPosture,
    EffectState, HomeConfig, HomeId, IdempotencyKey, Inbound, MissedTicks, RamDisk, RamMedia,
    ReconcileOutcome, Run, Temporal, TickSpan, MAIN,
};

use super::effects_and_schedules::{intent, ops, ticket, Notify};
use super::fixture::{clock, HOME};

struct Provider<'a> {
    ledger: worth_query_host::HomeEffectLedger<'a>,
    id: u64,
    answer: DriverOutcome,
    calls: RefCell<Vec<IdempotencyKey>>,
}

impl EffectDriver for Provider<'_> {
    fn dispatch(&self, key: &IdempotencyKey, intent: &EffectIntent) -> DriverOutcome {
        let record = self.ledger.effect(self.id).unwrap();
        assert_eq!(record.intent(), intent);
        assert!(matches!(record.state(), EffectState::InFlight { .. }));
        self.calls.borrow_mut().push(*key);
        self.answer
    }

    fn reconcile(&self, key: &IdempotencyKey) -> DriverOutcome {
        assert_eq!(
            self.ledger.effect(self.id).unwrap().state(),
            EffectState::Uncertain
        );
        self.calls.borrow_mut().push(*key);
        DriverOutcome::Uncertain
    }
}

#[test]
fn only_proven_nonexecution_permits_resend_and_terminal_outcomes_stay_settled() {
    for (answer, terminal) in [
        (DriverOutcome::Failed, EffectState::Failed),
        (DriverOutcome::Completed, EffectState::Completed),
    ] {
        let (home, session, _) = ops(&clock());
        let row = ticket(&session);
        session
            .act::<Notify, _>(Run::Fresh, row.id(), None, |w| w.send_effect(intent(22)))
            .and_then(Acted::executed)
            .unwrap();
        let ledger = home.effects();
        let id = ledger.due_effects(1).unwrap()[0].id();
        let mut driver = Provider {
            ledger: home.effects(),
            id,
            answer: DriverOutcome::Uncertain,
            calls: RefCell::default(),
        };
        assert_eq!(
            ledger.drive_effects(&driver, 0).unwrap(),
            DriveReport::default()
        );
        let sent = ledger.drive_effects(&driver, 1).unwrap();
        assert_eq!(
            (sent.dispatched, sent.uncertain, sent.reconciled),
            (1, 1, 0)
        );
        let asked = ledger.drive_effects(&driver, 1).unwrap();
        assert_eq!((asked.dispatched, asked.reconciled), (0, 1));
        assert!(ledger.claim_effect(id).is_err());
        assert!(matches!(
            ledger
                .reconcile_effect(id, ReconcileOutcome::ProvenNotExecuted)
                .unwrap(),
            Inbound::Recorded(_)
        ));
        driver.answer = answer;
        assert_eq!(ledger.drive_effects(&driver, 1).unwrap().dispatched, 1);
        assert_eq!(ledger.effect(id).unwrap().state(), terminal);
        assert_eq!(
            ledger.drive_effects(&driver, 1).unwrap(),
            DriveReport::default()
        );
        assert_eq!(*driver.calls.borrow(), [intent(22).key(HOME); 3]);
    }
}

#[test]
fn forked_schedules_dispatch_only_new_intents_after_explicit_opt_in() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let row = ticket(&session);
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act::<Notify, _>(Run::Fresh, row.id(), None, |w| {
            w.send_effect(intent(99))?;
            w.schedule::<Notify>(b"notify", every)
        })
        .and_then(Acted::executed)
        .unwrap();
    let parent = home.effects().due_effects(8).unwrap();
    let inherited = parent[0].id();
    let fork_id = HomeId::from_bytes([19; 16]);
    let config = |id| HomeConfig::new(id, clock.clone(), CursorKey::new([9; 32]));
    assert!(home
        .environment_fork(RamMedia::new(&RamDisk::new()), config(HOME))
        .is_err());
    let (fork, _) = home
        .environment_fork(RamMedia::new(&RamDisk::new()), config(fork_id))
        .unwrap();
    let ledger = fork.effects();
    assert!(!ledger.effect(inherited).unwrap().is_dispatchable());
    assert_eq!(ledger.effect_posture().unwrap(), EffectPosture::Inert);
    assert!(fork.tick_schedules(MAIN).unwrap().is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = fork.tick_schedules(MAIN).unwrap();
    assert_eq!(fired.len(), 1);
    assert!(fired[0].refused.is_none());
    assert!(ledger.due_effects(8).unwrap().is_empty());
    let mut driver = Provider {
        ledger: fork.effects(),
        id: inherited,
        answer: DriverOutcome::Completed,
        calls: RefCell::default(),
    };
    assert_eq!(
        ledger.drive_effects(&driver, 8).unwrap(),
        DriveReport::default()
    );
    ledger.set_effect_posture(EffectPosture::Live).unwrap();
    assert!(ledger.claim_effect(inherited).is_err());
    let due = ledger.due_effects(8).unwrap();
    assert_eq!(due.len(), 1);
    driver.id = due[0].id();
    assert_ne!(driver.id, inherited);
    assert_eq!(ledger.drive_effects(&driver, 8).unwrap().dispatched, 1);
    assert_eq!(
        *driver.calls.borrow(),
        [intent(fired[0].occurrence.ordinal()).key(fork_id)]
    );
    assert_eq!(
        ledger.effect(driver.id).unwrap().state(),
        EffectState::Completed
    );
    assert_eq!(home.effects().due_effects(8).unwrap(), parent);
    assert!(home.effects().effect(driver.id).is_err());
}

#[test]
fn redoing_an_inherited_cancellation_never_makes_it_dispatchable() {
    let clock = clock();
    let (home, session, who) = ops(&clock);
    let row = ticket(&session);
    session
        .act::<Notify, _>(Run::Fresh, row.id(), None, |w| {
            w.set(row, super::effects_and_schedules::Ticket::SENT, 1)?;
            w.send_effect(intent(99))
        })
        .and_then(Acted::executed)
        .unwrap();
    let id = home.effects().due_effects(1).unwrap()[0].id();
    session.history().undo().unwrap();
    assert_eq!(
        home.effects().effect(id).unwrap().state(),
        EffectState::Cancelled
    );
    let config = HomeConfig::new(HomeId::from_bytes([43; 16]), clock, CursorKey::new([9; 32]));
    let (fork, _) = home
        .environment_fork(RamMedia::new(&RamDisk::new()), config)
        .unwrap();
    fork.session(who).unwrap().history().redo().unwrap();
    fork.effects()
        .set_effect_posture(EffectPosture::Live)
        .unwrap();
    assert_eq!(
        fork.effects().effect(id).unwrap().state(),
        EffectState::Pending
    );
    assert!(fork.effects().claim_effect(id).is_err());
    session.history().redo().unwrap();
    assert!(home.effects().claim_effect(id).is_ok());
}

fn enqueue(session: &worth_query_host::Session<super::effects_and_schedules::Ops>, operation: u64) {
    let row = ticket(session);
    session
        .act::<Notify, _>(Run::Fresh, row.id(), None, |w| {
            w.send_effect(intent(operation))
        })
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
        let (fork, _) = home
            .environment_fork(RamMedia::new(&RamDisk::new()), config)
            .unwrap();
        fork.effects()
            .set_effect_posture(EffectPosture::Live)
            .unwrap();
        enqueue(&fork.session(who).unwrap(), u64::from(id));
        let effect = fork.effects().due_effects(1).unwrap()[0].id();
        let claim = fork.effects().claim_effect(effect).unwrap();
        (fork, claim)
    };
    let (a, first) = sibling(50);
    let (b, second) = sibling(51);
    assert_ne!(first.home_id(), second.home_id());
    assert_eq!(first.effect(), second.effect());
    assert_eq!(first.incarnation(), second.incarnation());
    assert_eq!(first.generation(), second.generation());
    for (fork, foreign, local) in [(&a, second, first), (&b, first, second)] {
        let ledger = fork.effects();
        for outcome in [
            DriverOutcome::Completed,
            DriverOutcome::Failed,
            DriverOutcome::Uncertain,
        ] {
            let err = ledger.settle_effect(foreign, outcome).unwrap_err();
            assert_eq!(err.spec().code, "REL_STALE_CLAIM");
        }
        ledger.complete_effect(local).unwrap();
        assert_eq!(
            ledger.effect(local.effect()).unwrap().state(),
            EffectState::Completed
        );
    }
}

struct DuringCall<D, R> {
    send: D,
    poll: R,
}

impl<D: Fn() -> DriverOutcome, R: Fn() -> DriverOutcome> EffectDriver for DuringCall<D, R> {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        (self.send)()
    }
    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        (self.poll)()
    }
}

#[test]
fn a_late_provider_answer_never_overwrites_a_newer_claim() {
    for (answer, uncertain_again) in [
        (DriverOutcome::Uncertain, false),
        (DriverOutcome::Completed, false),
        (DriverOutcome::Failed, false),
        (DriverOutcome::Completed, true),
        (DriverOutcome::Failed, true),
    ] {
        let (home, session, _) = ops(&clock());
        enqueue(&session, 1);
        let ledger = home.effects();
        let id = ledger.due_effects(1).unwrap()[0].id();
        let first = ledger.claim_effect(id).unwrap();
        ledger
            .settle_effect(first, DriverOutcome::Uncertain)
            .unwrap();
        let fresh = std::cell::Cell::new(None);
        let driver = DuringCall {
            send: || panic!("uncertain effects cannot dispatch"),
            poll: || {
                ledger
                    .reconcile_effect(id, ReconcileOutcome::ProvenNotExecuted)
                    .unwrap();
                let claim = ledger.claim_effect(id).unwrap();
                fresh.set(Some(claim));
                if uncertain_again {
                    ledger
                        .settle_effect(claim, DriverOutcome::Uncertain)
                        .unwrap();
                }
                answer
            },
        };
        ledger.drive_effects(&driver, 1).unwrap();
        let newer = fresh.get().unwrap();
        assert!(newer.generation() > first.generation());
        if uncertain_again {
            assert_eq!(ledger.effect(id).unwrap().state(), EffectState::Uncertain);
        } else {
            ledger.complete_effect(newer).unwrap();
            assert_eq!(ledger.effect(id).unwrap().state(), EffectState::Completed);
        }
    }
}

#[test]
fn an_inert_switch_during_dispatch_stops_all_later_provider_calls() {
    for pending in 1..=3 {
        let (home, session, _) = ops(&clock());
        let ledger = home.effects();
        enqueue(&session, 0);
        let id = ledger.due_effects(1).unwrap()[0].id();
        ledger
            .settle_effect(ledger.claim_effect(id).unwrap(), DriverOutcome::Uncertain)
            .unwrap();
        for operation in 1..=pending {
            enqueue(&session, operation);
        }
        let driver = DuringCall {
            send: || {
                assert_eq!(ledger.effect_posture().unwrap(), EffectPosture::Live);
                ledger.set_effect_posture(EffectPosture::Inert).unwrap();
                DriverOutcome::Completed
            },
            poll: || panic!("inert homes cannot ask providers"),
        };
        let report = ledger.drive_effects(&driver, 8).unwrap();
        assert_eq!((report.dispatched, report.reconciled), (1, 0));
        assert_eq!(ledger.effect(id).unwrap().state(), EffectState::Uncertain);
        ledger.set_effect_posture(EffectPosture::Live).unwrap();
        assert_eq!(
            ledger.due_effects(8).unwrap().len(),
            usize::try_from(pending - 1).unwrap()
        );
    }
}

#[test]
fn every_provider_question_obeys_the_latest_destination_scope() {
    for posture in [EffectPosture::Inert, EffectPosture::Scoped([8].into())] {
        let (home, session, _) = ops(&clock());
        let ledger = home.effects();
        for operation in 1..=3 {
            enqueue(&session, operation);
            let id = ledger.due_effects(1).unwrap()[0].id();
            ledger
                .settle_effect(ledger.claim_effect(id).unwrap(), DriverOutcome::Uncertain)
                .unwrap();
        }
        let driver = DuringCall {
            send: || panic!("uncertain effects cannot dispatch"),
            poll: || {
                assert_eq!(ledger.effect_posture().unwrap(), EffectPosture::Live);
                ledger.set_effect_posture(posture.clone()).unwrap();
                DriverOutcome::Completed
            },
        };
        assert_eq!(ledger.drive_effects(&driver, 3).unwrap().reconciled, 1);
        ledger.set_effect_posture(EffectPosture::Live).unwrap();
        let resume = DuringCall {
            send: || panic!("uncertain effects cannot dispatch"),
            poll: || DriverOutcome::Completed,
        };
        assert_eq!(ledger.drive_effects(&resume, 3).unwrap().reconciled, 2);
    }
}
