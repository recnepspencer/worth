pub(crate) use worth_query_testkit_certification_application_graph::facade::certification::application_graph::workflow_approval::instance_cancellation::*;

#[test]
fn a_cancel_before_the_effect_refuses_the_admitted_step_as_cancelled() {
    let (application, _, instance, proposal, required, _) = approval_journey("applied", 88_000);
    approve(&application, &instance, &required, &proposal, 88_010);
    let operation = match advance_instance(&application, instance.clone(), 88_011) {
        Ok(WorkflowProgressOutcome::AwaitingOperation(operation)) => operation,
        other => panic!("expected an admitted operation, got {other:?}"),
    };

    let done = cancelled(cancel_instance(&application, instance.clone(), 88_012));
    assert_eq!(done.instance(), &instance);
    assert!(done.performed_node_paths().is_empty());
    let replay =
        crate::recorded_receipt::cancelled(cancel_instance(&application, instance.clone(), 88_012));
    crate::recorded_receipt::assert_agrees(&replay, done.receipt());
    assert_eq!(
        Some(replay.outcome_identity()),
        done.receipt().outcome_identity()
    );
    assert_eq!(
        cancellation_denial(cancel_instance(&application, instance.clone(), 88_013)),
        WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled,
        "another request for a cancelled instance is refused as cancelled",
    );

    let runtime = application.runtime();
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    let effect = runtime
        .request(&principal, &scope)
        .on_branch(instance.branch())
        .mutate(ReviewedSetRetentionIntent {
            input: super::super::document_retention_model::schema::SetRetentionInput {
                identity: DOCUMENT_IDENTITY.to_owned(),
                retention_days: 8,
            },
        })
        .without_source()
        .idempotency(&88_014)
        .for_workflow_operation(&application, &operation)
        .expect("the request still matches the requirement it was issued")
        .advanced()
        .execute_in_program(
            application.program_runtime(),
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        );
    match effect {
        Err(WorthQueryApplicationRequestMutationDenial::WorkflowTransitionCurrentness(denial)) => {
            assert_eq!(
                denial.kind(),
                WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled,
                "a step admitted before the cancellation names the cancellation",
            );
        }
        other => panic!("a step admitted before the cancellation never performs: {other:?}"),
    }
    assert_eq!(
        read_retention(application.runtime(), instance.branch()),
        SEED_RETENTION
    );
    match advance_instance(&application, instance, 88_015) {
        Err(WorthQueryWorkflowAdvancePreparationDenial::TransitionPreparation(
            WorkflowTransitionPreparationDenial::Attempt(attempt),
        )) => assert_eq!(
            attempt.kind(),
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled
        ),
        other => panic!("a cancelled instance names its cancellation: {other:?}"),
    }
}

#[test]
fn a_cancel_after_the_effect_reports_it_and_leaves_it_performed() {
    let (application, _, instance, proposal, required, _) = approval_journey("applied", 88_100);
    approve(&application, &instance, &required, &proposal, 88_110);
    perform_approved_effect(&application, &instance, 88_111);

    let done = cancelled(cancel_instance(&application, instance.clone(), 88_113));
    assert_eq!(done.performed_node_paths(), ["apply".to_owned()]);
    let replay =
        crate::recorded_receipt::cancelled(cancel_instance(&application, instance.clone(), 88_113));
    crate::recorded_receipt::assert_agrees(&replay, done.receipt());
    assert_eq!(read_retention(application.runtime(), instance.branch()), 8);
}

#[test]
fn a_cancel_prepared_before_the_effect_goes_stale_when_the_effect_lands_first() {
    let (application, _, instance, proposal, required, _) = approval_journey("applied", 88_200);
    approve(&application, &instance, &required, &proposal, 88_210);
    let early = prepare_cancellation(&application, instance.clone(), 88_211)
        .expect("the cancellation prepares before the effect");
    perform_approved_effect(&application, &instance, 88_212);
    match early() {
        WorkflowInstanceCancellationOutcome::Application(
            WorthQueryApplicationUncommitted::Stale(stale),
        ) => assert!(stale.stale_fact_count() > 0),
        other => panic!("a cancellation read before the effect is stale: {other:?}"),
    }
    // The stale attempt claimed no key: the same key now cancels afresh and
    // reports the effect that won the race.
    let done = cancelled(cancel_instance(&application, instance.clone(), 88_211));
    assert_eq!(done.performed_node_paths(), ["apply".to_owned()]);
    if let Some(trace) = std::env::var_os("WORTH_WORKFLOW_PUBLICATION_TRACE") {
        let recovered = crate::recorded_receipt::cancelled(cancel_instance(
            &application,
            instance.clone(),
            88_211,
        ));
        crate::recorded_receipt::assert_agrees(&recovered, done.receipt());
        std::fs::write(trace, r##"{
  "#meta": {"format": "ITF", "format-description": "https://apalache-mc.org/docs/adr/015adr-trace.html"},
  "vars": ["kind", "stale", "outcome"],
  "states": [
    {"#meta": {"index": 0}, "kind": "", "stale": false, "outcome": ""},
    {"#meta": {"index": 1}, "kind": "cancellation", "stale": true, "outcome": "stale"},
    {"#meta": {"index": 2}, "kind": "cancellation", "stale": false, "outcome": "landed"},
    {"#meta": {"index": 3}, "kind": "cancellation", "stale": false, "outcome": "recovered"}
  ]
}"##).expect("write observed workflow lifecycle trace");
    }
    assert_eq!(read_retention(application.runtime(), instance.branch()), 8);
}

#[test]
fn a_completed_instance_has_nothing_left_to_cancel_and_a_sibling_runs_on() {
    let (application, definition, instance, proposal, required, _) =
        approval_journey("applied", 88_300);
    let sibling = match start_instance(&application, definition, 88_320)
        .expect("a sibling instance prepares")
    {
        WorkflowInstanceStartOutcome::Started(started) => started.instance().clone(),
        other => panic!("expected a sibling instance, got {other:?}"),
    };
    // Cancelling one instance leaves its sibling free to run to completion.
    cancelled(cancel_instance(&application, sibling, 88_321));
    approve(&application, &instance, &required, &proposal, 88_310);
    perform_approved_effect(&application, &instance, 88_311);
    match advance_instance(&application, instance.clone(), 88_313) {
        Ok(WorkflowProgressOutcome::Completed(performed)) => assert!(performed.terminal()),
        other => panic!("the instance completes at its terminal: {other:?}"),
    }
    assert_eq!(
        cancellation_denial(cancel_instance(&application, instance, 88_314)),
        WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCompleted,
    );
}

#[test]
fn a_cancellation_replays_exactly_after_its_branch_adopts_a_new_program() {
    let (mut application, _, instance, _, _, _) = approval_journey("approved", 88_400);
    let done = cancelled(cancel_instance(&application, instance.clone(), 88_410));
    support_workflow_program::<RetentionProgramP1>(&mut application);
    let main = application.current_world();
    publish_adoption(
        &application,
        prepare_second_program_adoption(
            &application,
            main,
            Some(worth_query_host::facade::primary_graph::WorthQueryWorkflowDispositions::carry_compatible()),
        ),
    );

    let replay =
        crate::recorded_receipt::cancelled(cancel_instance(&application, instance.clone(), 88_410));
    crate::recorded_receipt::assert_agrees(&replay, done.receipt());
    assert_eq!(
        Some(replay.outcome_identity()),
        done.receipt().outcome_identity()
    );
    assert_eq!(
        cancellation_denial(cancel_instance(&application, instance, 88_411)),
        WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled,
    );
}

#[test]
fn a_cancellation_replays_after_adoption_leaves_its_retired_definition_behind() {
    let (mut application, definition, instance, proposal, required, _) =
        approval_journey("applied", 88_500);
    approve(&application, &instance, &required, &proposal, 88_510);
    perform_approved_effect(&application, &instance, 88_511);
    let done = cancelled(cancel_instance(&application, instance.clone(), 88_513));
    match retire_definition(&application, definition, 88_514).expect("retirement prepares") {
        WorkflowDefinitionRetirementOutcome::Retired(_) => {}
        other => panic!("the definition did not retire: {other:?}"),
    }
    // Neither a current definition nor a live instance asks adoption to
    // carry it, so the adopted program cannot run the definition.
    support_workflow_program::<RetentionProgramP1>(&mut application);
    let main = application.current_world();
    publish_adoption(
        &application,
        prepare_second_program_adoption(
            &application,
            main,
            Some(worth_query_host::facade::primary_graph::WorthQueryWorkflowDispositions::carry_compatible()),
        ),
    );

    let replay =
        crate::recorded_receipt::cancelled(cancel_instance(&application, instance.clone(), 88_513));
    crate::recorded_receipt::assert_agrees(&replay, done.receipt());
    assert_eq!(
        Some(replay.outcome_identity()),
        done.receipt().outcome_identity()
    );
    let refused = cancel_instance(&application, instance, 88_515);
    let stale = refused.as_ref().expect_err("another key is refused");
    let cause = std::error::Error::source(stale)
        .and_then(|cause| cause.downcast_ref::<WorkflowInstancePreparationDenial>());
    assert!(matches!(
        cause,
        Some(WorkflowInstancePreparationDenial::Attempt(attempt))
            if attempt.kind() == WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled
    ));
    assert_eq!(
        cancellation_denial(refused),
        WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled,
        "another key is refused as cancelled, not as unsupported",
    );
}
