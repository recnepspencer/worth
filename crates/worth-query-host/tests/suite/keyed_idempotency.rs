//! Honest idempotency: a windowed key retired behind the retention
//! watermark is answered as unknown and never runs twice, a fresh one
//! runs, an unbounded one survives every retirement, a replay reports the
//! live state of the effects its first run sent, and reconciling an
//! ambiguous provider answer keeps the effect uncertain.

use std::time::Duration;

use worth_query_host::{
    DriverOutcome, EffectState, Error, IdempotencyUnknownReason, Inbound, KeyedRunOutcome,
    ReconcileOutcome, RunKey, Session, Timestamp,
};

use super::effects_and_schedules::{intent, ops, ticket, tickets, Notify, Ops, Ticket};
use super::fixture::{clock, text};

fn file(session: &Session<Ops>, key: RunKey) -> Result<KeyedRunOutcome<()>, Error> {
    let row = || Ticket {
        title: text("keyed"),
        sent: 0,
    };
    session.run_with_key(key, [2; 32], |w| w.insert(row()).map(|_| ()))
}

#[test]
fn a_retired_windowed_key_is_unknown_and_never_runs_twice() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let issued = home.clock().unwrap();
    let key = RunKey::windowed(issued, [1; 32]);
    assert!(matches!(
        file(&session, key).unwrap(),
        KeyedRunOutcome::Executed(..)
    ));
    assert!(matches!(
        file(&session, key).unwrap(),
        KeyedRunOutcome::Replayed { .. }
    ));
    clock.advance(Duration::from_secs(60)).unwrap();
    assert_eq!(
        home.storage()
            .retire_keyed_runs(Duration::from_secs(30))
            .unwrap(),
        1
    );
    let unknown = file(&session, key).err().unwrap();
    assert!(
        matches!(
            unknown,
            Error::IdempotencyUnknown {
                reason: IdempotencyUnknownReason::RetentionExpired
            }
        ),
        "{unknown}"
    );
    assert_eq!(unknown.spec().code, "HOST_IDEMPOTENCY_UNKNOWN");
    assert!(!unknown.spec().retryable);
    assert_eq!(tickets(&session), 1, "the retired key ran exactly once");
}

#[test]
fn a_fresh_windowed_key_at_or_past_the_watermark_runs() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    clock.advance(Duration::from_secs(60)).unwrap();
    home.storage()
        .retire_keyed_runs(Duration::from_secs(30))
        .unwrap();
    let watermark = Timestamp::from_unix_micros(home.clock().unwrap().unix_micros() - 30_000_000);
    let stale = RunKey::windowed(
        Timestamp::from_unix_micros(watermark.unix_micros() - 1),
        [3; 32],
    );
    assert!(matches!(
        file(&session, stale),
        Err(Error::IdempotencyUnknown { .. })
    ));
    let at = RunKey::windowed(watermark, [4; 32]);
    assert!(matches!(
        file(&session, at).unwrap(),
        KeyedRunOutcome::Executed(..)
    ));
    let fresh = RunKey::windowed(home.clock().unwrap(), [5; 32]);
    assert!(matches!(
        file(&session, fresh).unwrap(),
        KeyedRunOutcome::Executed(..)
    ));
    assert_eq!(tickets(&session), 2, "the stale key ran nothing");
}

#[test]
fn an_unbounded_key_survives_every_retirement() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let key = RunKey::unbounded([6; 32]);
    assert!(matches!(
        file(&session, key).unwrap(),
        KeyedRunOutcome::Executed(..)
    ));
    clock.advance(Duration::from_secs(3600)).unwrap();
    assert_eq!(home.storage().retire_keyed_runs(Duration::ZERO).unwrap(), 0);
    assert!(matches!(
        file(&session, key).unwrap(),
        KeyedRunOutcome::Replayed { .. }
    ));
    let uuid = RunKey::uuid_v7([0x01, 0x8f, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]);
    assert!(
        uuid.issued_at().is_some(),
        "a UUIDv7 key is windowed by its timestamp"
    );
    assert_eq!(tickets(&session), 1);
}

/// The effect a keyed `Notify` run sent, replayed: its live state.
fn replayed_states(
    session: &Session<Ops>,
    key: RunKey,
    subject: worth_query_host::EntityId,
) -> Vec<EffectState> {
    let outcome = session
        .run_action_with_key::<Notify, _>((key, [9; 32]), subject, |w| w.send_effect(intent(7)))
        .unwrap();
    let KeyedRunOutcome::Replayed {
        effects: Some(effects),
        ..
    } = outcome
    else {
        panic!("a replay names the effects its first run sent: {outcome:?}")
    };
    effects.iter().map(|effect| effect.state()).collect()
}

#[test]
fn a_replay_reports_the_live_state_of_the_effects_its_first_run_sent() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let subject = ticket(&session).id();
    let key = RunKey::unbounded([8; 32]);
    let first = session
        .run_action_with_key::<Notify, _>((key, [9; 32]), subject, |w| w.send_effect(intent(7)))
        .unwrap();
    let KeyedRunOutcome::Executed((), receipt) = first else {
        panic!("the first run executes")
    };
    let [effect] = receipt.effects() else {
        panic!("the run sent one effect")
    };
    assert_eq!(
        replayed_states(&session, key, subject),
        [EffectState::Pending]
    );
    let ledger = home.effects();
    let claim = ledger.claim_effect(*effect).unwrap();
    let states = replayed_states(&session, key, subject);
    assert!(
        matches!(states[..], [EffectState::InFlight { .. }]),
        "{states:?}"
    );
    ledger
        .settle_effect(claim, DriverOutcome::Uncertain)
        .unwrap();
    assert_eq!(
        replayed_states(&session, key, subject),
        [EffectState::Uncertain],
        "never a stale completion"
    );
    assert_eq!(
        ledger.due_effects(8).unwrap().len(),
        0,
        "an uncertain effect is not resent"
    );
}

#[test]
fn reconciling_an_ambiguous_answer_keeps_the_effect_uncertain() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let subject = ticket(&session).id();
    let send = |key: u8| {
        let outcome = session
            .run_action_with_key::<Notify, _>(
                (RunKey::unbounded([key; 32]), [key; 32]),
                subject,
                |w| w.send_effect(intent(u64::from(key))),
            )
            .unwrap();
        let KeyedRunOutcome::Executed((), receipt) = outcome else {
            panic!("executes")
        };
        receipt.effects()[0]
    };
    let ledger = home.effects();
    let (confirmed, retried) = (send(10), send(11));
    for effect in [confirmed, retried] {
        let claim = ledger.claim_effect(effect).unwrap();
        ledger
            .settle_effect(claim, DriverOutcome::Uncertain)
            .unwrap();
    }
    let still = ledger
        .reconcile_effect(confirmed, ReconcileOutcome::StillUncertain)
        .unwrap();
    assert_eq!(still, Inbound::AlreadyRecorded);
    assert_eq!(
        ledger.effect(confirmed).unwrap().state(),
        EffectState::Uncertain
    );
    assert!(
        ledger.due_effects(8).unwrap().is_empty(),
        "StillUncertain resends nothing"
    );
    assert!(matches!(
        ledger
            .reconcile_effect(confirmed, ReconcileOutcome::Confirmed)
            .unwrap(),
        Inbound::Recorded(_)
    ));
    assert_eq!(
        ledger.effect(confirmed).unwrap().state(),
        EffectState::Completed
    );
    ledger
        .reconcile_effect(retried, ReconcileOutcome::ProvenNotExecuted)
        .unwrap();
    assert_eq!(
        ledger.effect(retried).unwrap().state(),
        EffectState::Pending
    );
    let due: Vec<_> = ledger
        .due_effects(8)
        .unwrap()
        .iter()
        .map(|effect| effect.id())
        .collect();
    assert_eq!(
        due,
        [retried],
        "only a provably unsent effect may be sent again"
    );
    let conflicting = ledger
        .reconcile_effect(confirmed, ReconcileOutcome::ProvenNotExecuted)
        .unwrap();
    assert_eq!(
        conflicting,
        Inbound::ConflictingReport {
            recorded: EffectState::Completed
        }
    );
}
