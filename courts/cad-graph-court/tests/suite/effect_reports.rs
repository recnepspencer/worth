//! Provider reports reach the effect ledger through one pinned path.

use cad_graph_court::SCOPE;
use worth_id::HomeId;
use worth_relational::{
    DriverOutcome, EffectDriver, EffectIntent, EffectPayload, EffectState, Error, Inbound,
    ReconcileOutcome, MAIN,
};
use worth_value::InlineBytes;

use super::court_home::{face_in, Court};

struct Unsure;

impl EffectDriver for Unsure {
    fn dispatch(&self, _: &worth_relational::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &worth_relational::Probe<'_>) -> worth_relational::ReconcileOutcome {
        worth_relational::ReconcileOutcome::StillUncertain
    }
}

pub(super) struct Sure;

impl EffectDriver for Sure {
    fn dispatch(&self, _: &worth_relational::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &worth_relational::Probe<'_>) -> worth_relational::ReconcileOutcome {
        worth_relational::ReconcileOutcome::Confirmed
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
    let pin = court
        .home
        .effect_pin(
            effect,
            &court
                .home
                .effect(effect)
                .unwrap()
                .intent()
                .key(court.home.store().home()),
        )
        .unwrap();
    let early = court.home.report(pin, ReconcileOutcome::Confirmed).unwrap();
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
    // Authenticate the negative while its pre-I/O question still owns
    // this exact revision. Keep its pin to deliver a duplicate callback.
    struct Closing<'a>(
        &'a Court,
        std::sync::Mutex<Option<worth_relational::EffectPin>>,
    );
    impl EffectDriver for Closing<'_> {
        fn dispatch(&self, _: &worth_relational::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
            panic!("unexpected dispatch")
        }
        fn reconcile(&self, probe: &worth_relational::Probe<'_>) -> ReconcileOutcome {
            let pin = probe.pin();
            *self.1.lock().unwrap() = Some(pin);
            assert_eq!(
                self.0
                    .home
                    .report(pin, ReconcileOutcome::StillUncertain)
                    .unwrap(),
                Inbound::AlreadyRecorded
            );
            assert!(matches!(
                self.0
                    .home
                    .report(pin, ReconcileOutcome::ProvenNotExecuted)
                    .unwrap(),
                Inbound::Recorded(_)
            ));
            ReconcileOutcome::ProvenNotExecuted
        }
    }
    court
        .clock
        .advance(std::time::Duration::from_secs(1))
        .unwrap();
    let driver = Closing(&court, std::sync::Mutex::new(None));
    assert_eq!(court.home.drive_effects(&driver, 1).unwrap().reconciled, 1);
    let pin = driver.1.into_inner().unwrap().unwrap();
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Pending
    );
    assert!(court.home.due_effects(1).unwrap().is_empty());
    court
        .clock
        .advance(std::time::Duration::from_secs(1))
        .unwrap();
    let drive = court.home.drive_effects(&Sure, 10).unwrap();
    assert_eq!(
        drive.dispatched, 1,
        "the proven-unsent effect is sent again"
    );
    assert_eq!(
        court
            .home
            .report(pin, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
    assert!(court.home.dead_letters(None, 1).unwrap().is_empty());
    assert_eq!(court.home.effect(effect).unwrap().generation(), 2);
    assert_eq!(
        court.home.report(pin, ReconcileOutcome::Confirmed).unwrap(),
        Inbound::AlreadyRecorded
    );
}

#[test]
fn a_report_pinned_to_another_home_or_operation_is_refused() {
    let court = Court::new();
    let effect = enqueue(&court);
    court.home.drive_effects(&Unsure, 10).unwrap();
    let pin = court
        .home
        .effect_pin(
            effect,
            &court
                .home
                .effect(effect)
                .unwrap()
                .intent()
                .key(court.home.store().home()),
        )
        .unwrap();
    let mut key = court
        .home
        .effect(effect)
        .unwrap()
        .intent()
        .key(court.home.store().home());
    key.operation += 1;
    assert!(matches!(
        court.home.effect_pin(effect, &key),
        Err(Error::EffectPinMismatch { .. })
    ));
    let (fork, _) = court
        .home
        .environment_fork(
            std::sync::Arc::new(worth_store::RamMedia::new(&worth_store::RamDisk::new())),
            worth_relational::HomeConfig::new(HomeId::from_bytes([9; 16]), court.clock.clone()),
        )
        .unwrap();
    assert!(matches!(
        fork.report(pin, ReconcileOutcome::Confirmed),
        Err(Error::EffectPinMismatch { .. })
    ));
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Uncertain
    );
}

/// Simulate losing a task just after durable release, retaining only
/// the provider callback correlation. No authority leaves dispatch.
pub(crate) fn abandon(home: &worth_relational::Home) -> worth_relational::EffectPin {
    struct Lost;
    impl EffectDriver for Lost {
        fn dispatch(&self, s: &worth_relational::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
            std::panic::resume_unwind(Box::new(s.pin()))
        }
        fn reconcile(&self, _: &worth_relational::Probe<'_>) -> ReconcileOutcome {
            panic!("unexpected probe")
        }
    }
    let lost = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        home.drive_effects(&Lost, 1)
    }))
    .unwrap_err();
    *lost.downcast::<worth_relational::EffectPin>().unwrap()
}
