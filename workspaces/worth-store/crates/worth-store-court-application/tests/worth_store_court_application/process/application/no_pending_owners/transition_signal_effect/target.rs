//! Build and interrupt the original positioned mixed owner effects.
use super::*;
use std::time::Duration;
use worth_relational::facade::{
    indexes::DerivedIndexMaintenanceBudget, mvcc::RelationalCallerAssociation,
    runtime::RelationalHomeProgramStepContracts,
};

#[derive(Clone, Copy)]
pub(super) struct OriginalIdentity {
    pub(super) attempt: u64,
    pub(super) commit: u64,
}

pub(super) fn interrupt_target(
    fixture: &mut WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    cut: InterruptedAfter,
) -> OriginalIdentity {
    let contracts = target_contracts(fixture, request);
    let source = original::commit_intent_with_body_roster(
        fixture,
        &contracts,
        request,
        &[target_body_digest(request)],
    );
    let mut grant = fixture
        .home
        .admit_home_program_transition_step(0, &source, request)
        .unwrap();
    let reservation = grant.take_reservation().unwrap();
    let cancellation = RuntimeWorldCancellationSource::new();
    let port = fixture.home.world().publication_port();
    let change = target_change();
    let pending = port
        .prepare_home_transition_step(
            request,
            source.clone(),
            fixture.admit_initial_program_source(&source),
            CompositeComponentIntent::relational_and_signal(change),
            grant.plan(),
            grant.original(),
            reservation,
            grant.admission(),
            &cancellation.token(),
            None,
        )
        .unwrap();
    let mut outcome = pending.advance(request);
    let opened = loop {
        request.consult().unwrap();
        match outcome {
            WorldOpenAttemptOutcome::Opened(opened) => break opened,
            WorldOpenAttemptOutcome::Pending(pending) => outcome = pending.advance(request),
            other => panic!("the mixed transition open must commit: {other:?}"),
        }
    };
    let identity = OriginalIdentity {
        attempt: opened.attempt_identity().ordinal(),
        commit: opened.reserved_commit_identity().ordinal(),
    };
    let prepared = prepare_target(fixture, request, &contracts, &source, &grant, opened);
    let definition = fixture.prepare_authored_conditional_change(request, 7);
    let token = cancellation.token();
    let control = port.world_operation_control_for_test().unwrap();
    let publish = move || {
        let mut outcome = port.execute_durable_authored_conditional_definition(
            *request, prepared, definition, &token,
        );
        while let WorldDurablePublicationOutcome::Pending(pending) = outcome {
            outcome = pending.advance(request);
        }
        outcome
    };
    let outcome = if matches!(cut, InterruptedAfter::SignalPlan) {
        let cancellation = std::sync::Arc::new(cancellation);
        let stop = std::sync::Arc::clone(&cancellation);
        let _observed = control.observe_planned_signal_leg_for_test(move || stop.cancel());
        let outcome = publish();
        assert!(
            cancellation.token().is_cancelled(),
            "the durable Signal plan was acknowledged"
        );
        outcome
    } else {
        std::thread::scope(|scope| {
            let timeout = Duration::from_secs(30);
            if matches!(cut, InterruptedAfter::Signal) {
                let pause = control.pause_before_product_compare_for_test(NonZeroUsize::MIN);
                let publishing = scope.spawn(publish);
                assert!(pause.wait_until_reached(timeout));
                cancellation.cancel();
                pause.release();
                publishing.join().unwrap()
            } else {
                let pause = fixture.pause_before_authored_signal_write();
                let publishing = scope.spawn(publish);
                assert!(pause.wait_until_reached(timeout));
                cancellation.cancel();
                pause.release();
                publishing.join().unwrap()
            }
        })
    };
    assert!(
        matches!(
            outcome,
            WorldDurablePublicationOutcome::ProductUnpublished(_)
                | WorldDurablePublicationOutcome::RecoveryRequired { .. }
        ),
        "{outcome:?}"
    );
    identity
}

pub(super) fn prepare_target(
    fixture: &WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    contracts: &PreparedRelationalHomeProgramContracts,
    source: &ProductBranchObservation,
    grant: &worth_store_application::AdmittedApplicationHomeProgramStep,
    opened: WorldOpenedPublicationAttempt,
) -> WorldPreparedPublicationWithSignal {
    let native = fixture.home.relational().runtime();
    let association =
        RelationalCallerAssociation::from_bytes(opened.caller_association_bytes()).unwrap();
    let mut transaction = native
        .begin_home_program_step(
            request,
            source.basis().relational_basis(),
            RelationalHomeProgramStepContracts::Target {
                contracts,
                transition: Some((proposed(), None)),
            },
            grant.plan(),
            HomeProgramTransitionStepAssociation::from_recorded(grant.plan().identity(), 0),
            grant.original(),
            &association,
            grant.admission(),
            DerivedIndexMaintenanceBudget {
                maximum_work_units: None,
                maximum_cold_record_slots: None,
                maximum_derived_rows: None,
            },
        )
        .unwrap();
    transaction
        .push_batch(crate::batches::create(0), request.allocation_policy())
        .unwrap();
    let proposal = transaction.validate(request, native).unwrap();
    opened
        .prepare_signal(native, request, Some(proposal))
        .unwrap()
}
