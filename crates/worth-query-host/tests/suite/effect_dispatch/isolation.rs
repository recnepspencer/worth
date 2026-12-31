//! Owner-only backlog and provider evidence must stay outside session actions.
use super::super::effects_and_schedules::{enroll, tickets};
use super::*;

#[test]
fn hidden_destination_backlog_does_not_change_ordinary_action_results() {
    let world = |hidden: u64| {
        let (home, session, _) = ops(&clock());
        let other = home.session(enroll(&home, "dispatcher")).unwrap();
        let row = ticket(&session);
        other
            .act::<Notify, _>(Run::Fresh, row.id(), None, |draft| {
                for destination in 1..=hidden {
                    draft.send_effect(EffectIntent {
                        destination,
                        ..intent(destination)
                    })?;
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        let (answer, _) = session
            .act::<Notify, _>(Run::Fresh, row.id(), None, |draft| {
                draft.send_effect(EffectIntent {
                    destination: 500,
                    ..intent(500)
                })?;
                Ok("notified")
            })
            .and_then(Acted::executed)
            .unwrap();
        assert!(home.next_effect_due().unwrap().is_some());
        (answer, tickets(&session))
    };
    assert_eq!(world(255), world(256));
}

#[test]
fn recapturing_a_lookup_pin_cannot_apply_an_old_negative_to_an_uncertain_retry() {
    let time = clock();
    let (home, session, _) = ops(&time);
    enqueue(&session, 1);
    let ledger = &home;
    let first = dispatch_one(ledger, DriverOutcome::Uncertain);
    time.advance(Duration::from_secs(1)).unwrap();
    let close = DuringCall {
        send: |_: &Dispatch<'_>| panic!("unexpected resend"),
        poll: |_: &Probe<'_>| ReconcileOutcome::ProvenNotExecuted,
    };
    assert_eq!(ledger.drive_effects(&close, 1).unwrap().reconciled, 1);
    time.advance(Duration::from_secs(1)).unwrap();
    let second = dispatch_one(ledger, DriverOutcome::Uncertain);
    let before = ledger.effect(second.effect()).unwrap();
    assert_eq!(before.generation(), 2);
    let lookup = ledger
        .effect_pin(first.effect(), &intent(1).key(HOME))
        .unwrap();
    assert!(ledger
        .report_effect(lookup, ReconcileOutcome::ProvenNotExecuted)
        .is_err());
    assert_eq!(
        ledger
            .report_effect(first, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
    assert_eq!(ledger.effect(second.effect()).unwrap(), before);
    time.advance(Duration::from_secs(1)).unwrap();
    let observe = DuringCall {
        send: |_: &Dispatch<'_>| panic!("blind generation three"),
        poll: |q: &Probe<'_>| {
            assert_eq!(q.through_generation(), 2);
            ReconcileOutcome::StillUncertain
        },
    };
    assert_eq!(ledger.drive_effects(&observe, 2).unwrap().reconciled, 1);
    assert!(matches!(
        ledger
            .report_effect(lookup, ReconcileOutcome::Confirmed)
            .unwrap(),
        Inbound::Recorded(_)
    ));
    assert_eq!(
        ledger.effect(first.effect()).unwrap().state(),
        EffectState::Completed
    );
}
