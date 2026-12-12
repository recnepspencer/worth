//! Honest idempotency: a windowed key retired behind the retention
//! watermark is answered as unknown and never runs twice, a fresh one
//! runs, an unbounded one survives every retirement, a replay reports the
//! live state of the effects its first run sent — and a key reused after
//! retirement never the retired run's — and reconciling an ambiguous
//! provider answer keeps the effect uncertain.

use std::time::Duration;

use worth_query_host::{
    Acted, DriverOutcome, EffectState, Error, IdempotencyUnknownReason, Inbound, ReconcileOutcome,
    Run, RunKey, Session, Timestamp,
};

use super::effects_and_schedules::{
    enroll, intent, ops, ticket, tickets, Edit, Notify, Ops, Ticket,
};
use super::fixture::{clock, text};

fn file(session: &Session<Ops>, key: RunKey) -> Result<Acted<()>, Error> {
    let row = || Ticket {
        title: text("keyed"),
        sent: 0,
    };
    session.act::<Edit, _>(
        Run::Keyed {
            key,
            request: [2; 32],
        },
        session.principal(),
        None,
        |w| w.insert(row()).map(|_| ()),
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
fn an_expired_action_never_replays_a_newer_receipt_for_the_same_request() {
    for reuse in [false, true] {
        let clock = clock();
        let (home, session, _) = ops(&clock);
        let window = || RunKey::windowed(home.clock().unwrap(), [1; 32]);
        let old = window();
        file(&session, old).and_then(Acted::executed).unwrap();
        clock.advance(Duration::from_secs(1)).unwrap();
        assert_eq!(home.storage().retire_keyed_runs(Duration::ZERO).unwrap(), 1);
        if reuse {
            file(&session, window()).and_then(Acted::executed).unwrap();
        }
        let retry = file(&session, old);
        assert!(
            matches!(
                retry,
                Err(Error::IdempotencyUnknown {
                    reason: IdempotencyUnknownReason::RetentionExpired
                })
            ),
            "reuse={reuse}: {retry:?}"
        );
        assert_eq!(tickets(&session), if reuse { 2 } else { 1 });
    }
}

#[test]
fn an_expired_action_stays_unknown_while_a_newer_issue_is_running() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let old = RunKey::windowed(home.clock().unwrap(), [1; 32]);
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(home.storage().retire_keyed_runs(Duration::ZERO).unwrap(), 0);
    let key = RunKey::windowed(home.clock().unwrap(), [1; 32]);
    let peer = home.session(session.principal()).unwrap();
    let run = Run::Keyed {
        key,
        request: [2; 32],
    };
    session
        .act::<Edit, _>(run, session.principal(), None, |_| {
            let (expired, live) = std::thread::scope(|scope| {
                let contend = || (file(&peer, old), file(&peer, key));
                scope.spawn(contend).join().unwrap()
            });
            assert!(
                matches!(
                    expired,
                    Err(Error::IdempotencyUnknown {
                        reason: IdempotencyUnknownReason::RetentionExpired
                    })
                ),
                "{expired:?}"
            );
            assert!(matches!(live, Ok(Acted::InFlight)), "{live:?}");
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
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
    assert_eq!(home.storage().retire_keyed_runs(Duration::ZERO).unwrap(), 0);
    assert!(matches!(
        file(&session, key).unwrap(),
        Acted::Replayed { .. }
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
        .act::<Notify, _>(
            Run::Keyed {
                key,
                request: [9; 32],
            },
            subject,
            None,
            |w| w.send_effect(intent(7)),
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
        .act::<Notify, _>(
            Run::Keyed {
                key,
                request: [9; 32],
            },
            subject,
            None,
            |w| w.send_effect(intent(7)),
        )
        .unwrap();
    let Acted::Executed((), receipt) = first else {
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
    let observe = super::effect_dispatch::DuringCall {
        send: |_: &worth_query_host::Dispatch<'_>| {
            assert_eq!(ledger.effect(*effect).unwrap().generation(), 1);
            let states = replayed_states(&session, key, subject);
            assert!(
                matches!(states[..], [EffectState::InFlight { .. }]),
                "{states:?}"
            );
            DriverOutcome::Uncertain
        },
        poll: |_: &worth_query_host::Probe<'_>| panic!("unexpected probe"),
    };
    ledger.drive_effects(&observe, 1).unwrap();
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
fn a_key_reused_after_retirement_never_resurrects_the_retired_runs_effects() {
    let clock = clock();
    let (home, first, _) = ops(&clock);
    let subject = ticket(&first).id();
    let notify = |session: &Session<Ops>, key: RunKey, effects: u64| {
        session.act::<Notify, _>(
            Run::Keyed {
                key,
                request: [3; 32],
            },
            subject,
            None,
            |w| (0..effects).try_for_each(|operation| w.send_effect(intent(operation))),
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
    let retire = home.storage().retire_keyed_runs(Duration::from_secs(30));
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
    let subject = ticket(&session).id();
    let send = |key: u8| {
        let outcome = session
            .act::<Notify, _>(
                Run::Keyed {
                    key: RunKey::unbounded([key; 32]),
                    request: [key; 32],
                },
                subject,
                None,
                |w| w.send_effect(intent(u64::from(key))),
            )
            .unwrap();
        let Acted::Executed((), receipt) = outcome else {
            panic!("executes")
        };
        receipt.effects()[0]
    };
    let ledger = home.effects();
    let (confirmed, retried) = (send(10), send(11));
    let pin = super::effect_dispatch::dispatch_one(&ledger, DriverOutcome::Uncertain);
    super::effect_dispatch::dispatch_one(&ledger, DriverOutcome::Uncertain);
    let still = ledger
        .report(pin, ReconcileOutcome::StillUncertain)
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
        ledger.report(pin, ReconcileOutcome::Confirmed).unwrap(),
        Inbound::Recorded(_)
    ));
    assert_eq!(
        ledger.effect(confirmed).unwrap().state(),
        EffectState::Completed
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    ledger
        .drive_effects(
            &super::effect_dispatch::DuringCall {
                send: |_: &worth_query_host::Dispatch<'_>| panic!("unexpected resend"),
                poll: |_: &worth_query_host::Probe<'_>| ReconcileOutcome::ProvenNotExecuted,
            },
            1,
        )
        .unwrap();
    assert!(ledger.due_effects(8).unwrap().is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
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
        .report(pin, ReconcileOutcome::ProvenNotExecuted)
        .unwrap();
    assert_eq!(
        conflicting,
        Inbound::ConflictingReport {
            recorded: EffectState::Completed
        }
    );
}
