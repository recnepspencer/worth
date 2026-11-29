use worth_query_decl::facade::application_schema::fragment::select_field;
pub(crate) use worth_query_testkit_certification::facade::certification::temporal_conditional_oracle_parity::managed_cleanup::lag::*;

#[test]
fn long_history_keeps_native_cleanup_through_fresh_release_without_a_retention_window() {
    let policy = worth_query_testkit_host::facade::host::certification_support::execution_policy::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&policy);
    let mut world = CourtroomWorld::publish_with_unrelated_rows("ready", 1);
    let guard = world
        .application
        .schedule_next_managed_cleanup_on_worker_for_test()
        .unwrap();
    let first = observe(&execution, &world);
    let [first] = first.execution_provenance() else {
        panic!("first retained terminal");
    };
    let run = first
        .managed_cleanup_run_identity()
        .expect("actual native terminal")
        .to_owned();
    assert_eq!(
        first.cause(),
        Some(Cause::ManagedCleanupRequired(Failure::Native(
            Native::BridgeFinalization(Bridge::SignalRuntimeThreadAffinityViolation)
        )))
    );
    drop(guard);
    let branch = world.application.current_world();
    let unrelated = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .on_branch(branch)
                .select(&phase)
                .unwrap()
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, u64, _, _>(
                        worth_query_testkit_host::facade::host::schema::TemporalModel,
                        worth_query_testkit_host::facade::host::schema::UnrelatedRecord,
                        worth_query_testkit_host::facade::host::schema::UnrelatedFacts,
                        "UnrelatedValueField",
                    ),
                    0,
                    &request_scope(),
                    WorthQueryPrincipalResolutionMode::Certification,
                )
                .unwrap()
                .relational_record_identity_parts()
        })
        .unwrap();
    // More genuine ordinary commits than the 128-position window this court
    // once exhausted. No window remains, so none of them is lost.
    for value in 1..=130 {
        world
            .application
            .publish_native_field_write_for_test(
                branch,
                unrelated,
                select_field::<_, _, _, u64, _, _>(
                    worth_query_testkit_host::facade::host::schema::TemporalModel,
                    worth_query_testkit_host::facade::host::schema::UnrelatedRecord,
                    worth_query_testkit_host::facade::host::schema::UnrelatedFacts,
                    "UnrelatedValueField",
                ),
                value,
                &request_scope(),
            )
            .unwrap();
    }
    // Replacing the engine after that history is still refused while the
    // actual native terminal is pending.
    assert_eq!(
        world.reinstall_conditional_runtime().unwrap_err().kind(),
        InstallationDenial::ManagedCleanupRetained(Failure::Native(Native::BridgeFinalization(
            Bridge::SignalRuntimeThreadAffinityViolation
        )))
    );
    let mut port = world.conditional_clock();
    assert_eq!(
        world
            .application
            .inspect_conditional_runtime()
            .retained_wake_count(),
        1
    );
    assert_eq!(
        (world.contacts.snapshot().2, world.contacts.snapshot().3),
        (1, 1)
    );
    world.clock_control.push(2, 11);
    let Outcome::Accepted(mut released) = port.observe(&execution) else {
        panic!("original Signal owner releases after the long history");
    };
    assert_eq!(
        released.take_granular_invalidation_batch().coverage(),
        WorthQueryGranularInvalidationCoverage::Exact,
        "no commit count loses subscription continuity"
    );
    assert_eq!(released.committed_operation_count(), 0);
    assert_eq!(released.retained_failed_wake_count(), 1);
    let [retained] = released.execution_provenance() else {
        panic!("release after the long history lost original evidence");
    };
    assert_eq!(retained.managed_cleanup_run_identity(), Some(run.as_str()));
    assert_eq!(retained.terminal(), Terminal::Indeterminate);
    assert_eq!(
        (world.contacts.snapshot().2, world.contacts.snapshot().3),
        (1, 1)
    );
    drop(port);
    world.reinstall_conditional_runtime().unwrap();
    assert_eq!(
        world
            .application
            .inspect_conditional_runtime()
            .retained_wake_count(),
        1
    );
    assert_authoritative_value(
        &world,
        select_field::<_, _, _, String, _, _>(
            worth_query_testkit_host::facade::host::schema::TemporalModel,
            worth_query_testkit_host::facade::host::adapters::TemporalIntent,
            worth_query_testkit_host::facade::host::schema::IntentFacts,
            "IntentEffectField",
        ),
        "payload".to_owned(),
    );
}
