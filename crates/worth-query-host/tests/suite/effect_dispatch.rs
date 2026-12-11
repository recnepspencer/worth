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
