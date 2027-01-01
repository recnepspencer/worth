//! Honest idempotency: a windowed key retired behind the retention
//! watermark is answered as unknown and never runs twice, a fresh one
//! runs, an unbounded one survives every retirement, effect state is read from the ledger, and reconciling an ambiguous
//! provider answer keeps the effect uncertain.

use std::time::Duration;
use worth_query_ops::EffectState;

use worth_query_decl::Timestamp;
use worth_query_host::{Delivery, Error, IdempotencyKey, Refused, Session};
use worth_query_ops::{DriverOutcome, Inbound, ReconcileOutcome};

use super::effects_and_schedules::{
    enroll, ops, ticket, tickets, Edit, Ops, OpsEditOp, OpsNotifyOp, OpsOut, SendEffect,
};
use super::fixture::{clock, text};

fn file(session: &Session<Ops>, key: IdempotencyKey) -> Result<OpsOut, Refused> {
    session
        .act_keyed(
            key,
            Edit::one(OpsEditOp::InsertTicket {
                title: text("keyed"),
                sent: 0,
            }),
        )
        .map_err(Refused::from)
}

#[test]
fn a_replay_returns_the_first_issue_instant_and_effect_ids() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    ticket(&session);
    let send = |s: &Session<Ops>, issued| {
        s.act_keyed(
            IdempotencyKey::windowed(issued, [9; 32]),
            SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 7 }),
        )
    };
    let first = home.clock().unwrap();
    let (made, receipt) = session.observe_publication(|s| send(s, first)).unwrap();
    let receipt = receipt.unwrap();
    let [id] = receipt.effects() else {
        panic!("one effect")
    };
    clock.advance(Duration::from_secs(1)).unwrap();
    let later = home.clock().unwrap();
    assert!(later > first);
    let replay = || {
        let (retry, delivery) = session.observe_delivery(|s| send(s, later)).unwrap();
        assert_eq!(retry, made);
        let Some(Delivery::Replayed(replayed)) = delivery else {
            panic!("expected replay")
        };
        assert_eq!(replayed.issued_at(), first);
        assert_eq!(replayed.stamp(), receipt.stamp());
        assert_eq!(replayed.effects(), &[*id]);
        worth_query_ops::OpsHome::new(&home)
            .effect(*id)
            .unwrap()
            .state()
    };
    assert_eq!(replay(), EffectState::Pending);
    super::effect_dispatch::dispatch_one(&home, DriverOutcome::Uncertain);
    assert_eq!(replay(), EffectState::Uncertain);
}

#[test]
fn a_replay_then_a_publication_reports_each_to_its_observer() {
    let (_home, session, _) = ops(&clock());
    let key = IdempotencyKey::unbounded([10; 32]);
    let (made, first) = session.observe_publication(|s| file(s, key)).unwrap();
    let first = first.unwrap().stamp();
    let retry_then_file = |s: &Session<Ops>, next| {
        assert_eq!(file(s, key)?, made);
        file(s, next)
    };
    let (_, delivery) = session
        .observe_delivery(|s| retry_then_file(s, IdempotencyKey::unbounded([11; 32])))
        .unwrap();
    let Some(Delivery::Replayed(replay)) = delivery else {
        panic!("expected replay first")
    };
    assert_eq!(replay.stamp(), first);
    let next = IdempotencyKey::unbounded([12; 32]);
    let (_, publication) = session
        .observe_publication(|s| retry_then_file(s, next))
        .unwrap();
    let later = publication.unwrap().stamp();
    assert!(later > first);
    let (_, delivery) = session.observe_delivery(|s| file(s, next)).unwrap();
    assert!(matches!(delivery, Some(Delivery::Replayed(r)) if r.stamp() == later));
}

#[test]
fn a_retired_windowed_key_is_unknown_and_never_runs_twice() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let issued = home.clock().unwrap();
    let key = IdempotencyKey::windowed(issued, [1; 32]);
    let original = file(&session, key).unwrap();
    assert_eq!(file(&session, key).unwrap(), original);
    clock.advance(Duration::from_secs(60)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .retire_keyed_runs(Duration::from_secs(30))
            .unwrap(),
        1
    );
    let unknown = file(&session, key).err().unwrap();
    assert!(matches!(unknown, Refused::IdempotencyExpired));
    let unknown = Error::from(unknown);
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
    let stale = IdempotencyKey::windowed(
        Timestamp::from_unix_micros(watermark.unix_micros() - 1),
        [3; 32],
    );
    assert!(matches!(
        file(&session, stale),
        Err(Refused::IdempotencyExpired)
    ));
    let at = IdempotencyKey::windowed(watermark, [4; 32]);
    file(&session, at).unwrap();
    let fresh = IdempotencyKey::windowed(home.clock().unwrap(), [5; 32]);
    file(&session, fresh).unwrap();
    assert_eq!(tickets(&session), 2, "the stale key ran nothing");
}

#[test]
fn an_unbounded_key_survives_every_retirement() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let key = IdempotencyKey::unbounded([6; 32]);
    let original = file(&session, key).unwrap();
    clock.advance(Duration::from_secs(3600)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .retire_keyed_runs(Duration::ZERO)
            .unwrap(),
        0
    );
    assert_eq!(file(&session, key).unwrap(), original);
    let _uuid =
        IdempotencyKey::uuid_v7([0x01, 0x8f, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(tickets(&session), 1);
}

#[test]
fn a_retry_returns_the_original_identities_while_the_ledger_tracks_live_effects() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    ticket(&session);
    let key = IdempotencyKey::unbounded([8; 32]);
    let send = |s: &Session<Ops>| {
        s.act_keyed(
            key,
            SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 7 }),
        )
    };
    let (original, receipt) = session.observe_publication(send).unwrap();
    let receipt = receipt.unwrap();
    let [effect] = receipt.effects() else {
        panic!("one effect")
    };
    let replayed_states = || {
        let (retry, publication) = session.observe_publication(send).unwrap();
        assert_eq!(retry, original);
        assert!(publication.is_none());
        vec![worth_query_ops::OpsHome::new(&home)
            .effect(*effect)
            .unwrap()
            .state()]
    };
    assert_eq!(replayed_states(), [EffectState::Pending]);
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
            let states = replayed_states();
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
        replayed_states(),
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
    let notify = |session: &Session<Ops>, key: IdempotencyKey, effects: u64| {
        session.act_keyed(
            key,
            SendEffect {
                ops: worth_query_decl::BoundedVec::new(
                    (0..effects)
                        .map(|operation| OpsNotifyOp::SendOpsEffect { operation })
                        .collect(),
                )
                .unwrap(),
            },
        )
    };
    let raw = [5; 32];
    let early = IdempotencyKey::windowed(home.clock().unwrap(), raw);
    let (made, receipt) = first.observe_publication(|s| notify(s, early, 1)).unwrap();
    assert_eq!(receipt.unwrap().effects().len(), 1);
    let (retry, receipt) = first.observe_publication(|s| notify(s, early, 1)).unwrap();
    assert_eq!(made, retry);
    assert!(receipt.is_none());
    clock.advance(Duration::from_secs(60)).unwrap();
    let retire = worth_query_ops::OpsHome::new(&home).retire_keyed_runs(Duration::from_secs(30));
    assert_eq!(retire.unwrap(), 1);

    // Another principal reuses the raw key, issued after the watermark,
    // and sends nothing: its replay names nothing.
    let second = home.session(enroll(&home, "second")).unwrap();
    let late = IdempotencyKey::windowed(home.clock().unwrap(), raw);
    let (made, receipt) = second.observe_publication(|s| notify(s, late, 0)).unwrap();
    assert_eq!(receipt.unwrap().effects().len(), 0);
    let (retry, receipt) = second.observe_publication(|s| notify(s, late, 0)).unwrap();
    assert_eq!(made, retry);
    assert!(receipt.is_none());
}

#[test]
fn reconciling_an_ambiguous_answer_keeps_the_effect_uncertain() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _subject = ticket(&session).id();
    let send = |key: u8| {
        let (_, receipt) = session
            .observe_publication(|session| {
                session.act_keyed(
                    IdempotencyKey::unbounded([key; 32]),
                    SendEffect::one(OpsNotifyOp::SendOpsEffect {
                        operation: u64::from(key),
                    }),
                )
            })
            .unwrap();
        receipt.unwrap().effects()[0]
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
