use super::*;
use crate::facade::{NoEffectCause, RuntimeWorldOwner, RuntimeWorldPublicationOutcome};

pub(super) fn public_world() -> (
    RealReferenceFixture,
    RuntimeWorldOwner<(), (), (), (), ()>,
    ProductBranchObservation,
) {
    let mut fixture = reference_test_fixture::real_fixture(12, 12);
    let inputs = fixture.owner_inputs(
        budgets(4),
        RuntimeWorldClock::new(std::sync::Arc::new(
            worth_execution::time::TimeSampler::new(std::sync::Arc::new(
                worth_execution::time::ControlledTime::at_unix_secs(0),
            )),
        )),
    );
    let owner = RuntimeWorldOwner::builder()
        .with_execution_policy(inputs.execution.request_policy())
        .with_bridge_correspondence(inputs.bridge)
        .with_relational_services(inputs.relational)
        .with_signal_services(inputs.signal)
        .with_signal_definition_publication(inputs.signal_definition_publication)
        .with_budgets(inputs.budgets)
        .with_clock(inputs.clock)
        .build()
        .unwrap();
    let performed = match owner
        .lifecycle_port()
        .bootstrap_root(fixture.bootstrap_intent())
        .unwrap()
    {
        RuntimeWorldBootstrapOutcome::Performed(performed) => performed,
        other => panic!("public bootstrap: {other:?}"),
    };
    (fixture, owner, performed.product_branch().clone())
}

#[test]
fn query_home_selection_never_downgrades_an_unavailable_root_to_memory() {
    use crate::publication::WorldOpenAttemptRefusal as Refusal;
    let (_fixture, owner, expected) = public_world();
    let (_other_fixture, other, foreign) = public_world();
    let port = owner.publication_port();
    assert_eq!(
        port.query_publication_home_binding(&expected).unwrap(),
        None
    );
    assert!(matches!(
        port.query_publication_home_binding(&foreign),
        Err(Refusal::IdentityScope)
    ));
    let before = owner.root.state.publication_capacity.active();
    // Genuine owner close admission: ordinary service admission must not use
    // a merely retained, partly closed root as evidence of live memory.
    let policy = crate::test_execution_policy::serial_request();
    let request = worth_execution::ExecutionRequest::serial(&policy);
    owner.try_prepare_close_admission(&request).unwrap().begin();
    assert!(matches!(
        port.query_publication_home_binding(&expected),
        Err(Refusal::Reservation(refused)) if refused.cause() == NoEffectCause::OwnerUnavailable
    ));
    assert_eq!(owner.root.state.publication_capacity.active(), before);
    assert!(owner
        .lifecycle_port()
        .close(&request, &owner)
        .unwrap()
        .retained_records()
        .is_empty());
    assert!(matches!(
        port.query_publication_home_binding(&expected),
        Err(Refusal::Reservation(refused)) if refused.cause() == NoEffectCause::OwnerUnavailable
    ));
    let retained_root = other.root.clone();
    let lost_port = other.publication_port();
    drop(other);
    assert!(!retained_root.owner_is_present());
    assert!(matches!(
        lost_port.query_publication_home_binding(&foreign),
        Err(Refusal::Reservation(refused)) if refused.cause() == NoEffectCause::OwnerUnavailable
    ));
    assert_eq!(retained_root.state.publication_capacity.active(), 0);
}

#[test]
fn public_ports_complete_publication_and_consumption_permanently_closes_delivery() {
    let (fixture, owner, expected) = public_world();
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(
            &owner.root.state.execution.request_policy(),
        ),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let port = owner.publication_port();
    let cancellation = RuntimeWorldCancellationSource::new();
    let prepared = port
        .prepare_without_signal(
            expected.clone(),
            CompositePublicationIntent::without_signal(RelationalTransactionIntent::ordinary())
                .with_prepared_relational_candidate(
                    fixture.prepare_relational_owner_candidate(&execution, "public-relational"),
                ),
            &cancellation.token(),
            None,
        )
        .unwrap();
    let performed = match port.execute_without_signal(execution, prepared, &cancellation.token()) {
        RuntimeWorldPublicationOutcome::Performed(performed) => performed,
        other => panic!("public execution must finish its CAS: {other:?}"),
    };
    let commit = performed.commit().identity().clone();
    let receipt = performed.consume();
    assert_eq!(receipt.old_product_head(), expected.snapshot());
    let next = owner
        .observation_port()
        .observe_product_branch(expected.branch_identity())
        .unwrap();
    assert_eq!(receipt.new_product_head(), next.snapshot());
    assert_eq!(receipt.cost_counters().cas_wins(), 1);
    drop(receipt);
    assert!(owner
        .root
        .recover_performed_publication(&commit)
        .unwrap()
        .is_none());
    let stale = port
        .prepare_with_signal(
            expected,
            CompositePublicationIntent::with_signal(None),
            &cancellation.token(),
            None,
        )
        .unwrap_err();
    assert_eq!(stale.cause(), NoEffectCause::StaleExpectedProductHead);
    let prepared = port
        .prepare_with_signal(
            next,
            CompositePublicationIntent::with_signal(None),
            &cancellation.token(),
            None,
        )
        .unwrap();
    assert!(matches!(
        port.execute_with_signal(execution, prepared, &mut (), &cancellation.token(), |_| Ok(
            ()
        )),
        RuntimeWorldPublicationOutcome::Performed(_)
    ));
}

#[test]
fn public_owner_loss_denies_ports_even_when_an_in_flight_upgrade_keeps_engine_alive() {
    let (fixture, owner, expected) = public_world();
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(
            &owner.root.state.execution.request_policy(),
        ),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let engine = owner.root.to_arc();
    let observation = owner.observation_port();
    let publication = owner.publication_port();
    let cancellation = RuntimeWorldCancellationSource::new();
    let prepared = publication
        .prepare_with_signal(
            expected.clone(),
            CompositePublicationIntent::with_signal(None),
            &cancellation.token(),
            None,
        )
        .unwrap();
    drop(owner);
    assert!(observation
        .observe_product_branch(expected.branch_identity())
        .is_err());
    let outcome = publication.execute_with_signal(
        execution,
        prepared,
        &mut (),
        &cancellation.token(),
        |_| panic!("lost owner cannot call Signal"),
    );
    assert!(
        matches!(outcome,RuntimeWorldPublicationOutcome::NoEffect(no) if no.cause()==NoEffectCause::OwnerUnavailable)
    );
    assert_eq!(engine.state.operation.active(), 0);
    assert_eq!(
        fixture.observe_signal_current_basis().observation(),
        expected.basis().signal_basis().observation()
    );
}

#[test]
fn public_foreign_prepared_token_never_contacts_a_component() {
    let (_fixture, owner, expected) = public_world();
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(
            &owner.root.state.execution.request_policy(),
        ),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let (_foreign_fixture, foreign, _) = public_world();
    let cancellation = RuntimeWorldCancellationSource::new();
    let prepared = owner
        .publication_port()
        .prepare_with_signal(
            expected,
            CompositePublicationIntent::with_signal(None),
            &cancellation.token(),
            None,
        )
        .unwrap();
    let outcome = foreign.publication_port().execute_with_signal(
        execution,
        prepared,
        &mut (),
        &cancellation.token(),
        |_| panic!("foreign token cannot execute"),
    );
    assert!(
        matches!(outcome,RuntimeWorldPublicationOutcome::NoEffect(no) if no.cause()==NoEffectCause::OwnerDeniedBeforeEffect)
    );
    assert_eq!(owner.root.state.operation.active(), 0);
    assert_eq!(foreign.root.state.operation.active(), 0);
}

#[test]
fn public_close_denies_saved_ports_without_closing_components() {
    let (fixture, owner, expected) = public_world();
    let observation = owner.observation_port();
    let report = owner
        .lifecycle_port()
        .close(
            &worth_execution::ExecutionRequest::serial(
                &crate::test_execution_policy::serial_request(),
            ),
            &owner,
        )
        .unwrap();
    drop(report);
    assert!(observation
        .observe_product_branch(expected.branch_identity())
        .is_err());
    assert_eq!(
        fixture.observe_signal_current_basis().observation(),
        expected.basis().signal_basis().observation()
    );
}

#[test]
fn public_partial_recovery_preserves_foreign_and_live_capability_denials() {
    let (fixture, owner, expected) = public_world();
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(
            &owner.root.state.execution.request_policy(),
        ),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let (_foreign_fixture, foreign, _) = public_world();
    let cancellation = RuntimeWorldCancellationSource::new();
    let prepared = owner
        .publication_port()
        .prepare_with_signal(
            expected,
            CompositePublicationIntent::with_signal(Some(RelationalTransactionIntent::ordinary()))
                .with_prepared_relational_candidate(
                    fixture.prepare_relational_owner_candidate(&execution, "public-partial"),
                ),
            &cancellation.token(),
            None,
        )
        .unwrap();
    let record = match owner.publication_port().execute_with_signal(
        execution,
        prepared,
        &mut (),
        &cancellation.token(),
        |_| {
            cancellation.cancel();
            Ok(())
        },
    ) {
        RuntimeWorldPublicationOutcome::ProductUnpublished(record) => record,
        other => panic!("Relational moved before Signal cancellation: {other:?}"),
    };
    let original_receipt = record
        .component_results()
        .relational_settlement()
        .unwrap()
        .clone();
    let handle = record.recovery_handle();
    assert!(matches!(
        foreign.recovery_port().inspect_effects(&handle),
        Err(crate::facade::RuntimeWorldRecoveryDenial::ForeignHandle)
    ));
    assert!(matches!(
        owner.recovery_port().release_effects(
            &execution,
            &handle,
            0,
            Some(
                fixture
                    .relational_runtime()
                    .durability_authority()
                    .observe_memory_commit(&execution, &original_receipt)
                    .unwrap()
            )
        ),
        Err(crate::facade::RuntimeWorldRecoveryDenial::CallerCapabilityLive)
    ));
    drop(record);
    owner
        .recovery_port()
        .release_effects(
            &execution,
            &handle,
            0,
            Some(
                fixture
                    .relational_runtime()
                    .durability_authority()
                    .observe_memory_commit(&execution, &original_receipt)
                    .unwrap(),
            ),
        )
        .unwrap();
    assert!(matches!(
        owner.recovery_port().inspect_effects(&handle),
        Err(crate::facade::RuntimeWorldRecoveryDenial::MissingRecord)
    ));
}
