use super::*;
use crate::facade::{
    ProductBranchReferenceSnapshot, RuntimeWorldCancellationToken, RuntimeWorldPublicationOutcome,
};
use worth_execution::time::{RawClockAdapter, TimeSampler};
use worth_foundational::time::{BootEpoch, ClockSourceIdentity, TimeUnavailable};

struct PanickingClock;
impl RawClockAdapter for PanickingClock {
    fn read_wall_unix_nanos(&self) -> Result<u64, TimeUnavailable> {
        Ok(0)
    }
    fn source_identity(&self) -> ClockSourceIdentity {
        ClockSourceIdentity::new(1)
    }
    fn read_monotonic_ticks(&self) -> (u64, BootEpoch) {
        panic!("clock fails at exact-cell cutoff")
    }
}

struct CancellingClock(Arc<RuntimeWorldCancellationSource>);
impl RawClockAdapter for CancellingClock {
    fn read_wall_unix_nanos(&self) -> Result<u64, TimeUnavailable> {
        Ok(0)
    }
    fn source_identity(&self) -> ClockSourceIdentity {
        ClockSourceIdentity::new(1)
    }
    fn read_monotonic_ticks(&self) -> (u64, BootEpoch) {
        self.0.cancel();
        (0, BootEpoch::new(1))
    }
}

fn publish_with_clock_cutoff(
    label: &str,
    token: &RuntimeWorldCancellationToken,
    clock: RuntimeWorldClock,
) -> (
    std::thread::Result<RuntimeWorldPublicationOutcome>,
    ProductBranchReferenceSnapshot,
    ProductBranchObservation,
    RelationalAttemptProgressPosture,
) {
    let (fixture, owner, expected) = setup();
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(&owner.state.execution.request_policy()),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);
    let intent =
        CompositePublicationIntent::without_signal(RelationalTransactionIntent::ordinary())
            .with_prepared_relational_candidate(
                fixture.prepare_relational_owner_candidate(&execution, label),
            );
    let prepared = owner
        .prepare_publication(
            expected.clone(),
            intent,
            token,
            Some(
                owner
                    .state
                    .clock
                    .now()
                    .checked_add(std::time::Duration::from_nanos(10))
                    .unwrap(),
            ),
        )
        .unwrap();
    let settlement = settled(execute_without_signal(execution, &owner, prepared));
    let successor = settlement.successor_basis().unwrap().clone();
    let ready = settlement
        .ready(successor)
        .unwrap()
        .capture_memory_original(
            &execution,
            &owner.state.history,
            &owner.state.relational_services().basis_port(),
        )
        .unwrap();
    let cell = owner.state.branches.root_cell().unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ready.publish_controlled(&cell, token, &clock, &owner.state.operation_control)
    }));
    let snap = cell.atomic_snapshot();
    let posture = owner
        .recovery_handles()
        .pop()
        .map(|handle| {
            owner
                .inspect_recovery(&handle)
                .unwrap()
                .progress()
                .relational_posture()
        })
        .unwrap_or_else(|| match &outcome {
            Ok(RuntimeWorldPublicationOutcome::ProductUnpublished(r)) => {
                r.progress().relational_posture()
            }
            other => panic!("expected recoverable or unpublished effect: {other:?}"),
        });
    (outcome, snap, expected, posture)
}

#[test]
fn final_clock_panic_keeps_owner_effects_without_product_movement() {
    let cancellation = RuntimeWorldCancellationSource::new();
    let (outcome, snap, expected, posture) = publish_with_clock_cutoff(
        "clock-panic",
        &cancellation.token(),
        RuntimeWorldClock::new(Arc::new(TimeSampler::new(Arc::new(PanickingClock)))),
    );
    assert!(outcome.is_err());
    assert_eq!(snap, *expected.snapshot());
    assert_eq!(posture, RelationalAttemptProgressPosture::Settled);
}

#[test]
fn cancellation_during_clock_check_prevents_product_movement() {
    let source = Arc::new(RuntimeWorldCancellationSource::new());
    let (outcome, snap, expected, posture) = publish_with_clock_cutoff(
        "late-cancellation",
        &source.token(),
        RuntimeWorldClock::new(Arc::new(TimeSampler::new(Arc::new(CancellingClock(
            Arc::clone(&source),
        ))))),
    );
    let Ok(RuntimeWorldPublicationOutcome::ProductUnpublished(record)) = outcome else {
        panic!("cancellation before final atomic cutoff")
    };
    assert_eq!(
        record.cause(),
        ProductUnpublishedCause::CancellationAfterEffect
    );
    assert_eq!(snap, *expected.snapshot());
    assert_eq!(posture, RelationalAttemptProgressPosture::Settled);
}
