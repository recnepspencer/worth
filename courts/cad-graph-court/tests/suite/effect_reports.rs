//! Provider reports reach the effect ledger through one pinned path.

use cad_graph_court::SCOPE;
use worth_id::HomeId;
use worth_relational::{
    DriverOutcome, EffectDriver, EffectIntent, EffectPayload, EffectState, Error, IdempotencyKey,
    Inbound, ReconcileOutcome, MAIN,
};
use worth_value::InlineBytes;

use super::court_home::{face_in, Court};

struct Unsure;

impl EffectDriver for Unsure {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Uncertain
    }
}

struct Sure;

impl EffectDriver for Sure {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Completed
    }
}

fn enqueue(court: &Court) -> u64 {
    court
        .home
        .act(MAIN, |tx| {
            face_in(tx, SCOPE, 1)?;
            tx.enqueue_effect(EffectIntent {
                destination: 4,
                operation: 2,
                payload: EffectPayload::Inline(InlineBytes::from_array(&[7])),
            });
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0]
}

#[test]
fn a_report_before_the_effect_was_claimed_is_left_for_a_retry() {
    let court = Court::new();
    let effect = enqueue(&court);
    let pin = court.home.effect_pin(effect).unwrap();
    let early = court
        .home
        .complete_effect(pin, ReconcileOutcome::Confirmed)
        .unwrap();
    assert_eq!(early, Inbound::RetryBeforeAcceptance);
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Pending
    );
}

#[test]
fn a_proven_not_executed_report_makes_an_uncertain_effect_sendable_again() {
    let court = Court::new();
    let effect = enqueue(&court);
    court.home.drive_effects(&Unsure, 10).unwrap();
    let pin = court.home.effect_pin(effect).unwrap();
    assert_eq!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::StillUncertain)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
    assert!(matches!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::Recorded(_)
    ));
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Pending
    );
    let drive = court.home.drive_effects(&Sure, 10).unwrap();
    assert_eq!(
        drive.dispatched, 1,
        "the proven-unsent effect is sent again"
    );
    assert_eq!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::ConflictingReport {
            recorded: EffectState::Completed
        }
    );
    assert_eq!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::Confirmed)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
}

#[test]
fn a_report_pinned_to_another_home_or_incarnation_is_refused() {
    let court = Court::new();
    let effect = enqueue(&court);
    court.home.drive_effects(&Unsure, 10).unwrap();
    let pin = court.home.effect_pin(effect).unwrap();
    let elsewhere = worth_relational::EffectPin {
        home: HomeId::from_bytes([9; 16]),
        ..pin
    };
    let earlier = worth_relational::EffectPin {
        incarnation: worth_id::HomeIncarnation::new(pin.incarnation.get() + 1),
        ..pin
    };
    for wrong in [elsewhere, earlier] {
        assert!(matches!(
            court.home.complete_effect(wrong, ReconcileOutcome::Confirmed),
            Err(Error::EffectPinMismatch { effect: id }) if id == effect
        ));
    }
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Uncertain
    );
}
