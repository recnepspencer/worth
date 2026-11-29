pub(crate) use worth_runtime_world::facade::*;
#[test]
fn partial_recovery_preserves_movement_rejects_foreign_and_only_releases_obligations() {
    let host_request = crate::test_execution_policy::serial_request();
    let request_execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let mut court = crate::court::ordinary_context::CompositeSupplyChainCourt::compile();
    let other = crate::court::ordinary_context::CompositeSupplyChainCourt::compile();
    let root = court.bootstrap();
    let foreign_root = other.bootstrap();
    let signal = court
        .signal
        .owner_component_services()
        .unwrap()
        .basis_port();
    let before = signal
        .owner_service_cost_snapshot()
        .unwrap()
        .canonical_movements();
    let effects = court.partial_after_relational(request_execution, &root);
    assert_eq!(effects.cause(), ProductUnpublishedCause::SiblingOwnerDenied);
    assert_eq!(effects.owner_effect_count(), 1);
    let moved = court
        .records
        .runtime
        .observe_branch(&court.records.runtime.main_branch_identity())
        .unwrap()
        .1;
    assert_ne!(
        moved.admission_identity(),
        root.basis().relational_basis().admission_identity()
    );
    assert_eq!(
        court.records.read(request_execution, &moved).records["grain"],
        "5"
    );
    assert_eq!(
        signal
            .owner_service_cost_snapshot()
            .unwrap()
            .canonical_movements(),
        before
    );
    assert_eq!(
        court.observe(&root).selected_commit(),
        root.selected_commit()
    );
    let handle = effects.recovery_handle();
    let recovery = court.world.recovery_port();
    assert!(matches!(
        other.world.recovery_port().inspect_effects(&handle),
        Err(RuntimeWorldRecoveryDenial::ForeignHandle)
    ));
    assert!(matches!(
        recovery.release_effects(
            request_execution,
            &handle,
            0,
            court.observe_recovery_original(request_execution, &handle)
        ),
        Err(RuntimeWorldRecoveryDenial::CallerCapabilityLive)
    ));
    let continuation = recovery
        .continue_effects_with_request(request_execution, effects)
        .unwrap();
    assert!(continuation
        .actions()
        .contains(&ProductUnpublishedNextAction::ReleaseObligations));
    assert_eq!(
        signal
            .owner_service_cost_snapshot()
            .unwrap()
            .canonical_movements(),
        before,
        "resume never calls unfinished sibling"
    );
    let page = court
        .world
        .inspection_port()
        .recovery_page(None, std::num::NonZeroUsize::new(1).unwrap())
        .unwrap();
    assert_eq!(page.examined(), 1);
    assert_eq!(page.rows()[0].age_ticks(), Some(0));
    assert!(matches!(
        recovery.release_effects(
            request_execution,
            &handle,
            1,
            court.observe_recovery_original(request_execution, &handle)
        ),
        Err(RuntimeWorldRecoveryDenial::TooYoung)
    ));
    let inspected = recovery
        .inspect_effects_with_request(request_execution, &handle)
        .unwrap();
    drop(inspected);
    let cleanup = recovery
        .release_effects(
            request_execution,
            &handle,
            0,
            court.observe_recovery_original(request_execution, &handle),
        )
        .unwrap()
        .into_parts();
    let (_original, cleanup) = cleanup;
    assert!(cleanup.owner_retirement_work().is_empty());
    assert_eq!(cleanup.unpublished_history_candidates().len(), 1);
    assert!(matches!(
        recovery.inspect_effects(&handle),
        Err(RuntimeWorldRecoveryDenial::MissingRecord)
    ));
    assert_eq!(
        court.observe(&root).selected_commit(),
        root.selected_commit(),
        "cleanup cannot publish product truth"
    );
    assert_eq!(
        signal
            .owner_service_cost_snapshot()
            .unwrap()
            .canonical_movements(),
        before
    );
    assert_eq!(
        court
            .records
            .runtime
            .observe_branch(&court.records.runtime.main_branch_identity())
            .unwrap()
            .1
            .admission_identity(),
        moved.admission_identity()
    );
    drop((root, foreign_root, moved));
    court.finish();
    other.finish();
}
#[test]
fn performed_capability_loss_reopens_one_claim_and_consumption_closes_it() {
    let court = crate::court::ordinary_context::CompositeSupplyChainCourt::compile();
    let policy = match court.world.execution_placement() {
        worth_runtime_world::facade::RuntimeWorldExecutionPlacement::Serial(policy)
        | worth_runtime_world::facade::RuntimeWorldExecutionPlacement::Leased { policy, .. } => {
            policy
        }
    };
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(&policy),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);

    let root = court.bootstrap();
    let prepared = court.prepare_cargo(&execution, &root, "5");
    let RuntimeWorldPublicationOutcome::Performed(done) =
        court.world.publication_port().execute_without_signal(
            execution,
            prepared,
            &RuntimeWorldCancellationSource::new().token(),
        )
    else {
        panic!("healthy publication")
    };
    let identity = done.commit().identity().clone();
    assert!(court
        .world
        .recovery_port()
        .recover_performed(&identity)
        .is_err());
    drop(done);
    let first_head = court.observe(&root);
    let next = court.publish_cargo(&first_head, "6");
    let latest = next.commit().identity().clone();
    drop(first_head);
    assert!(
        !court
            .world
            .recovery_port()
            .retire_changed_history_with_request(&worth_execution::ExecutionRequest::serial(
                &crate::test_execution_policy::serial_request()
            ))
            .unwrap()
            .contains(&identity),
        "available unconsumed delivery survives after a later actual head movement"
    );
    let recovered = court
        .world
        .recovery_port()
        .recover_performed(&identity)
        .unwrap();
    assert!(
        !court
            .world
            .recovery_port()
            .retire_changed_history_with_request(&worth_execution::ExecutionRequest::serial(
                &crate::test_execution_policy::serial_request()
            ))
            .unwrap()
            .contains(&identity),
        "a claimed original delivery remains live"
    );
    let receipt = recovered.consume();
    assert!(
        !court
            .world
            .recovery_port()
            .retire_changed_history_with_request(&worth_execution::ExecutionRequest::serial(
                &crate::test_execution_policy::serial_request()
            ))
            .unwrap()
            .contains(&identity),
        "consumption transfers rather than discards the delivery's actual protection"
    );
    assert!(court
        .world
        .recovery_port()
        .recover_performed(&identity)
        .is_err());
    assert_eq!(court.observe(&root).selected_commit(), &latest);
    drop(receipt);
    assert!(
        court
            .world
            .recovery_port()
            .retire_changed_history_with_request(&worth_execution::ExecutionRequest::serial(
                &crate::test_execution_policy::serial_request()
            ))
            .unwrap()
            .contains(&identity),
        "dropping the consumed owner wakes the actual retired interior"
    );
    assert_eq!(court.observe(&root).selected_commit(), &latest);
    drop((root, next));
    court.finish();
}

mod released_source;
