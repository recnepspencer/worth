//! Honest idempotency: a windowed key retired behind the retention
//! watermark is answered as unknown and never runs twice, a fresh one
//! runs, an unbounded one survives every retirement, a replay reports the
//! live state of the effects its first run sent — and a key reused after
//! retirement never the retired run's — and reconciling an ambiguous
//! provider answer keeps the effect uncertain.

use std::time::Duration;
use worth_query_ops::EffectState;

use worth_query_decl::Timestamp;
use worth_query_host::{Acted, Error, Run, RunKey, Session};
use worth_query_ops::{DriverOutcome, Inbound, ReconcileOutcome};

use super::effects_and_schedules::{
    enroll, ops, ticket, tickets, Edit, Ops, OpsEditOp, OpsNotifyOp, OpsOut, SendEffect,
};
use super::fixture::{clock, text};

fn file(session: &Session<Ops>, key: RunKey) -> Result<Acted<OpsOut>, Error> {
    session.act(
        Run::fresh(Edit::one(OpsEditOp::InsertTicket {
            title: text("keyed"),
            sent: 0,
        }))
        .with_request_key(key.with_request([2; 32])),
    )
}

#[test]
fn a_retired_windowed_key_is_unknown_and_never_runs_twice() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let issued = home.clock().unwrap();
    let key = RunKey::windowed(issued, [1; 32]);
    assert!(matches!(file(&session, key).unwrap(), Acted::Executed(..)));
    assert!(matches!(
        file(&session, key).unwrap(),
        Acted::Replayed { .. }
    ));
    clock.advance(Duration::from_secs(60)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .retire_keyed_runs(Duration::from_secs(30))
            .unwrap(),
        1
    );
    let unknown = file(&session, key).err().unwrap();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&unknown),
            worth_query_runtime::ErrorInner::IdempotencyUnknown {
                reason: worth_query_runtime::IdempotencyUnknownReason::RetentionExpired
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
    worth_query_ops::OpsHome::new(&home)
        .retire_keyed_runs(Duration::from_secs(30))
        .unwrap();
    let watermark = Timestamp::from_unix_micros(home.clock().unwrap().unix_micros() - 30_000_000);
    let stale = RunKey::windowed(
        Timestamp::from_unix_micros(watermark.unix_micros() - 1),
        [3; 32],
    );
    assert!(matches!(
        file(&session, stale),
        Err(ref e) if e.code() == "HOST_IDEMPOTENCY_UNKNOWN"));
    let at = RunKey::windowed(watermark, [4; 32]);
    assert!(matches!(file(&session, at).unwrap(), Acted::Executed(..)));
    let fresh = RunKey::windowed(home.clock().unwrap(), [5; 32]);
    assert!(matches!(
        file(&session, fresh).unwrap(),
        Acted::Executed(..)
    ));
    assert_eq!(tickets(&session), 2, "the stale key ran nothing");
}

#[test]
fn an_unbounded_key_survives_every_retirement() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let key = RunKey::unbounded([6; 32]);
    assert!(matches!(file(&session, key).unwrap(), Acted::Executed(..)));
    clock.advance(Duration::from_secs(3600)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .retire_keyed_runs(Duration::ZERO)
            .unwrap(),
        0
    );
    assert!(matches!(
        file(&session, key).unwrap(),
        Acted::Replayed { .. }
    ));
    let _uuid = RunKey::uuid_v7([0x01, 0x8f, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(tickets(&session), 1);
}

/// The effect a keyed `Notify` run sent, replayed: its live state.
fn replayed_states(
    session: &Session<Ops>,
    key: RunKey,
    _subject: worth_query_decl::EntityId,
) -> Vec<EffectState> {
    let outcome = session
        .act(
            Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 7 }))
                .with_request_key(key.with_request([9; 32])),
        )
        .unwrap();
    let Acted::Replayed { effects, .. } = outcome else {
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
        .act(
            Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 7 }))
                .with_request_key(key.with_request([9; 32])),
        )
        .unwrap();
    let Acted::Executed(_, receipt) = first else {
        panic!("the first run executes")
    };
    let [effect] = receipt.effects() else {
        panic!("the run sent one effect")
    };
    assert_eq!(
        replayed_states(&session, key, subject),
        [EffectState::Pending]
    );
    let ledger = &home;
    let observe = super::effect_dispatch::DuringCall {
        send: |_: &worth_query_ops::Dispatch<'_>| {
            assert_eq!(
                worth_query_ops::OpsHome::new(ledger)
                    .effect(*effect)
                    .unwrap()
                    .generation(),
                1
            );
            let states = replayed_states(&session, key, subject);
            assert!(
                matches!(states[..], [EffectState::InFlight { .. }]),
                "{states:?}"
            );
            DriverOutcome::Uncertain
        },
        poll: |_: &worth_query_ops::Probe<'_>| panic!("unexpected probe"),
    };
    worth_query_ops::OpsHome::new(ledger)
        .drive_effects(&observe, 1)
        .unwrap();
    assert_eq!(
        replayed_states(&session, key, subject),
        [EffectState::Uncertain],
        "never a stale completion"
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .due_effects(8)
            .unwrap()
            .len(),
        0,
        "an uncertain effect is not resent"
    );
}

#[test]
fn a_key_reused_after_retirement_never_resurrects_the_retired_runs_effects() {
    let clock = clock();
    let (home, first, _) = ops(&clock);
    let _subject = ticket(&first).id();
    let notify = |session: &Session<Ops>, key: RunKey, effects: u64| {
        session.act(
            Run::fresh(SendEffect {
                ops: worth_query_decl::BoundedVec::new(
                    (0..effects)
                        .map(|operation| OpsNotifyOp::SendOpsEffect { operation })
                        .collect(),
                )
                .unwrap(),
            })
            .with_request_key(key.with_request([3; 32])),
        )
    };
    let raw = [5; 32];
    let early = RunKey::windowed(home.clock().unwrap(), raw);
    let sent = notify(&first, early, 1).unwrap();
    assert!(matches!(sent, Acted::Executed(..)), "{sent:?}");
    let replayed = notify(&first, early, 1).unwrap();
    let Acted::Replayed { effects, .. } = replayed else {
        panic!("the first principal's retry replays: {replayed:?}")
    };
    assert_eq!(effects.len(), 1, "the receipt names the run's effect");
    clock.advance(Duration::from_secs(60)).unwrap();
    let retire = worth_query_ops::OpsHome::new(&home).retire_keyed_runs(Duration::from_secs(30));
    assert_eq!(retire.unwrap(), 1);

    // Another principal reuses the raw key, issued after the watermark,
    // and sends nothing: its replay names nothing.
    let second = home.session(enroll(&home, "second")).unwrap();
    let late = RunKey::windowed(home.clock().unwrap(), raw);
    let quiet = notify(&second, late, 0).unwrap();
    assert!(matches!(quiet, Acted::Executed(..)), "{quiet:?}");
    let replayed = notify(&second, late, 0).unwrap();
    let Acted::Replayed { effects, .. } = replayed else {
        panic!("the second principal's retry replays: {replayed:?}")
    };
    assert!(effects.is_empty(), "a retired run's effect: {effects:?}");
}

#[test]
fn reconciling_an_ambiguous_answer_keeps_the_effect_uncertain() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _subject = ticket(&session).id();
    let send = |key: u8| {
        let outcome = session
            .act(
                Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect {
                    operation: u64::from(key),
                }))
                .with_request_key(RunKey::unbounded([key; 32]).with_request([key; 32])),
            )
            .unwrap();
        let Acted::Executed(_, receipt) = outcome else {
            panic!("executes")
        };
        receipt.effects()[0]
    };
    let ledger = &home;
    let (confirmed, retried) = (send(10), send(11));
    let pin = super::effect_dispatch::dispatch_one(ledger, DriverOutcome::Uncertain);
    super::effect_dispatch::dispatch_one(ledger, DriverOutcome::Uncertain);
    let still = worth_query_ops::OpsHome::new(ledger)
        .report_effect(pin, ReconcileOutcome::StillUncertain)
        .unwrap();
    assert_eq!(still, Inbound::AlreadyRecorded);
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(confirmed)
            .unwrap()
            .state(),
        EffectState::Uncertain
    );
    assert!(
        worth_query_ops::OpsHome::new(ledger)
            .due_effects(8)
            .unwrap()
            .is_empty(),
        "StillUncertain resends nothing"
    );
    assert!(matches!(
        worth_query_ops::OpsHome::new(ledger)
            .report_effect(pin, ReconcileOutcome::Confirmed)
            .unwrap(),
        Inbound::Recorded(_)
    ));
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(confirmed)
            .unwrap()
            .state(),
        EffectState::Completed
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    worth_query_ops::OpsHome::new(ledger)
        .drive_effects(
            &super::effect_dispatch::DuringCall {
                send: |_: &worth_query_ops::Dispatch<'_>| panic!("unexpected resend"),
                poll: |_: &worth_query_ops::Probe<'_>| ReconcileOutcome::ProvenNotExecuted,
            },
            1,
        )
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap()
        .is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(retried)
            .unwrap()
            .state(),
        EffectState::Pending
    );
    let due: Vec<_> = worth_query_ops::OpsHome::new(ledger)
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
    let conflicting = worth_query_ops::OpsHome::new(ledger)
        .report_effect(pin, ReconcileOutcome::ProvenNotExecuted)
        .unwrap();
    assert_eq!(
        conflicting,
        Inbound::ConflictingReport {
            recorded: EffectState::Completed
        }
    );
}
