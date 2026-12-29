//! Council soundness traps on effects, schedules and wakes: a claim is
//! durable before anything is sent, a dead incarnation's claim cannot
//! settle, a sent effect cannot be undone, an environment fork never sends
//! again, a schedule never fires twice across a reopen, and a commit that
//! touches only hidden rows wakes nobody.

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cad_graph_court::{READER, SCOPE};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{EffectDriver, HomeConfig};
use worth_id::{EntityId, HomeId, ScopeKey, TableId};
use worth_relational::{
    DriverOutcome, EffectIntent, EffectPayload, EffectState, Error, IdempotencyKey, ScheduleSpec,
    MAIN,
};
use worth_signal::{MissedTicks, Temporal, TickSpan};
use worth_store::{RamDisk, RamMedia};
use worth_value::InlineBytes;

use super::court_home::{face_in, Court};

fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: 9,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
        max_sends: None,
    }
}

fn enqueue(court: &Court, operation: u64) -> u64 {
    court
        .home
        .act(MAIN, |tx| {
            face_in(tx, SCOPE, operation as i64)?;
            tx.enqueue_effect(intent(operation));
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0]
}

/// Sends nothing anywhere; counts what it was asked to send, and runs
/// `during` at the moment of sending.
struct Provider<F: Fn()> {
    sent: Mutex<Vec<IdempotencyKey>>,
    during: F,
}

impl<F: Fn()> Provider<F> {
    fn new(during: F) -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
            during,
        }
    }
}

impl<F: Fn() + Send + Sync> EffectDriver for Provider<F> {
    fn dispatch(&self, send: &worth_home::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        (self.during)();
        self.sent.lock().unwrap().push(*send.key());
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &worth_home::Probe<'_>) -> worth_relational::ReconcileOutcome {
        worth_relational::ReconcileOutcome::Confirmed
    }
}

#[test]
fn a_claim_is_durable_before_its_effect_is_sent() {
    let court = Court::new();
    let effect = enqueue(&court, 1);
    let disk = court.disk.clone();
    let dying = Provider::new(|| {
        disk.crash();
        panic!("the power fails while the effect is being sent");
    });
    assert!(panic::catch_unwind(AssertUnwindSafe(|| court.home.drive_effects(&dying, 4))).is_err());
    let court = court.crash_and_reopen();
    assert!(matches!(
        court.home.effect(effect).unwrap().state(),
        EffectState::InFlight { .. }
    ));
}

#[test]
fn a_claim_from_a_dead_incarnation_cannot_settle_its_effect() {
    let court = Court::new();
    let effect = enqueue(&court, 1);
    let old = super::effect_reports::abandon(&court.home);
    let court = court.crash_and_reopen();
    let worker = Provider::new(|| panic!("reopened claim resent"));
    assert_eq!(court.home.drive_effects(&worker, 1).unwrap().reconciled, 1);
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Completed
    );
    assert!(matches!(
        court
            .home
            .report(old, worth_relational::ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        worth_relational::Inbound::ConflictingReport { .. }
    ));
}

#[test]
fn an_undo_refuses_to_take_back_a_sent_effect_but_cancels_a_pending_one() {
    let court = Court::new();
    let sent = enqueue(&court, 1);
    court.home.drive_effects(&Provider::new(|| ()), 4).unwrap();
    let head = court.home.branch(MAIN).unwrap().head();
    assert!(
        matches!(court.home.undo(&court.home.expected_head(MAIN).unwrap(), None), Err(Error::EffectAlreadySent { effect }) if effect == sent)
    );
    assert_eq!(court.home.branch(MAIN).unwrap().head(), head);
    let pending = enqueue(&court, 2);
    court
        .home
        .undo(&court.home.expected_head(MAIN).unwrap(), None)
        .unwrap();
    assert_eq!(
        court.home.effect(pending).unwrap().state(),
        EffectState::Cancelled
    );
}

#[test]
fn an_environment_fork_never_sends_an_inherited_effect_again() {
    let court = Court::new();
    let effect = enqueue(&court, 1);
    let (fork, _) = court
        .home
        .environment_fork(
            Arc::new(RamMedia::new(&RamDisk::new())),
            HomeConfig::new(HomeId::from_bytes([8; 16]), court.clock.clone()),
        )
        .unwrap();
    let provider = Provider::new(|| ());
    assert_eq!(fork.drive_effects(&provider, 4).unwrap().dispatched, 0);
    assert!(!fork.effect(effect).unwrap().is_dispatchable());
    assert_eq!(
        court.home.drive_effects(&provider, 4).unwrap().dispatched,
        1
    );
    assert_eq!(provider.sent.lock().unwrap().len(), 1);
}

const TICK: u64 = 3;

fn ticking(court: &Court) -> Arc<AtomicUsize> {
    let ran = Arc::new(AtomicUsize::new(0));
    let counted = ran.clone();
    court
        .home
        .register_action(TICK, move |tx, occurrence| {
            counted.fetch_add(1, Ordering::SeqCst);
            face_in(tx, SCOPE, occurrence.ordinal() as i64 + 100).map(|_| ())
        })
        .unwrap();
    ran
}

#[test]
fn a_schedule_never_fires_an_occurrence_twice_across_a_crash() {
    let court = Court::new();
    let period = TickSpan::new(1_000_000).unwrap();
    let spec = ScheduleSpec::new(
        EntityId::new(TableId::new(60), 1, 0),
        Temporal::Interval {
            period,
            missed: MissedTicks::CatchUpAll,
        },
        TICK,
    );
    let ran = ticking(&court);
    court.home.act(MAIN, |tx| tx.define_schedule(spec)).unwrap();
    court.home.fire_due(MAIN).unwrap();
    court.clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(court.home.fire_due(MAIN).unwrap().len(), 1);
    let court = court.crash_and_reopen();
    let again = ticking(&court);
    assert!(court.home.fire_due(MAIN).unwrap().is_empty());
    assert_eq!(
        (ran.load(Ordering::SeqCst), again.load(Ordering::SeqCst)),
        (1, 0)
    );
    court.clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(court.home.fire_due(MAIN).unwrap().len(), 1);
}

#[test]
fn a_commit_touching_only_hidden_rows_wakes_no_subscriber() {
    let court = Court::new();
    // Admit the reader to live delivery without widening its visible scope.
    court
        .home
        .act(MAIN, |tx| {
            tx.grant(&Grant::allow(
                EntityId::new(TableId::new(76), READER.slot(), 0),
                READER,
                Rights::of(&[Ability::Enter]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .unwrap();
    let subscription = court.home.subscribe(MAIN, READER).unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let counted = woken.clone();
    subscription
        .on_dirty(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    court
        .home
        .act(MAIN, |tx| face_in(tx, ScopeKey::__from_raw_storage(2), 1))
        .unwrap();
    assert_eq!(woken.load(Ordering::SeqCst), 0);
    assert!(subscription.poll().unwrap().changes.is_empty());
    court.face(2);
    assert_eq!(woken.load(Ordering::SeqCst), 1);
    assert_eq!(subscription.poll().unwrap().changes.len(), 1);
}
