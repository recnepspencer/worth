use super::*;

#[test]
fn execution_rechecks_deadline_after_reservation_before_first_owner_effect() {
    let clock = Arc::new(worth_execution::time::ControlledTime::at_unix_secs(0));
    let (_fixture, owner, expected) = setup_with_clock(RuntimeWorldClock::new(
        std::sync::Arc::new(worth_execution::time::TimeSampler::new(clock.clone())),
    ));
    let prepared = prepare_signal_with_deadline(
        &owner,
        &expected,
        None,
        Some(
            owner
                .state
                .clock
                .now()
                .checked_add(std::time::Duration::from_nanos(5))
                .unwrap(),
        ),
    )
    .expect("the future deadline admits the complete attempt reservation");
    clock.advance(std::time::Duration::from_nanos(5));

    let outcome = execute_with_empty_signal(&owner, prepared);
    assert!(matches!(
        outcome,
        OwnerExecutionOutcome::NoEffect(no_effect)
            if no_effect.cause() == crate::publication::NoEffectCause::DeadlineBeforeEffect
    ));
    assert_eq!(owner.recovery_record_count(), 0);
}
