use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::process::domain_computation::primary_graph::tests::application_attempt::predecode_admission::*;
#[test]
fn installed_handler_reader_admits_actual_raw_scalar_and_uses_declared_decoder() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let completed = world
            .application
            .with_host_advancement(|phase| {
                crate::domain_computation::primary_graph::tests::application_attempt::predecode_admission::projection::with_reader(&phase, &world, &request, |reader| {
                    let scope = reader.scope().clone();
                    reader.field_with_predecode_admission(
                        &scope,
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                        |raw, check| {
                            check().unwrap();
                            let AspectValue::String(text) = raw else {
                                panic!("actual native string carrier expected")
                            };
                            let text = text.raw_text().expect("native scalar text");
                            assert_eq!(text, "open");
                            assert_eq!(raw.semantic_byte_width(), 5);
                            assert!(raw.owned_allocation_capacity_bytes() >= text.len());
                            Ok::<_, ()>(())
                        },
                    )
                })
            })
            .expect("the fixture read owns its installed host call");
    assert_eq!(completed.unwrap().unwrap(), Some("open".to_owned()));
}

#[test]
fn actual_admission_denial_is_preserved_without_a_decoded_value() {
    #[derive(Debug, PartialEq)]
    struct OwnerDenied(usize);
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let result = world
            .application
            .with_host_advancement(|phase| {
                crate::domain_computation::primary_graph::tests::application_attempt::predecode_admission::projection::with_reader(&phase, &world, &request, |reader| {
                    let scope = reader.scope().clone();
                    reader.field_with_predecode_admission(
                        &scope,
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                        |raw, _| Err(OwnerDenied(raw.semantic_byte_width())),
                    )
                })
            })
            .expect("the fixture read owns its installed host call");
    assert_eq!(result.unwrap(), Err(OwnerDenied(5)));
}

#[test]
fn large_carrier_denial_allocates_only_projection_metadata_before_decoder() {
    // The counting allocator is process-wide; isolate this measurement from
    // concurrent owner tests while retaining the same real call and bound.
    if std::env::var_os("WORTH_QUERY_PREDECODE_ALLOCATION_PROBE").is_none() {
        let filter = concat!(
            module_path!(),
            "::large_carrier_denial_allocates_only_projection_metadata_before_decoder"
        )
        .split_once("::")
        .unwrap()
        .1;
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", filter, "--test-threads=1", "--nocapture"])
            .env("WORTH_QUERY_PREDECODE_ALLOCATION_PROBE", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "predecode allocation probe failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
        return;
    }
    // Serial focused lane measures this real call, excluding fixture/label seed.
    // Any eager scalar clone or String binding decode would allocate >=128KiB.
    let payload = "q".repeat(128 * 1024);
    let world = installed_authorization_world_with_label(&payload, Default::default());
    let request = live_scope();
    let principal = world
        .application
        .with_host_advancement(|phase| {
            authenticated_principal(&(phase).test_host_request_for_test(), &world, &request)
        })
        .expect("the fixture read owns its installed host call");
    let account = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "open",
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let admission = world
        .application
        .with_host_advancement(|phase| {
            admitted_operation(&phase, &world, &principal, &account, &request)
        })
        .expect("the fixture read owns its installed host call");
    let mut allocated = 0;
    let completed = world
        .application
        .with_host_advancement(|phase| {
            world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, scope| {
                        let region = stats_alloc::Region::new(&stats_alloc::INSTRUMENTED_SYSTEM);
                        let result = reader.decision_field_with_predecode_admission_for_test(
                            scope,
                            select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel"),
                            |raw, _| {
                                let AspectValue::String(actual) = raw else {
                                    panic!("actual label carrier expected")
                                };
                                let actual = actual.raw_text().expect("native label text");
                                assert_eq!(actual.len(), payload.len());
                                Err::<(), _>("owner-work-limit")
                            },
                            &|| Ok(()),
                        );
                        allocated = region.change().bytes_allocated;
                        result
                    },
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(
        completed.output().as_ref().unwrap(),
        &Err("owner-work-limit")
    );
    assert!(
        allocated < payload.len(),
        "an eager carrier copy allocated {allocated} bytes"
    );
    assert_eq!(completed.work().field_reads(), 1);
}

#[test]
fn ordinary_decision_field_decodes_without_a_carrier_copy() {
    let filter = concat!(module_path!(), "::isolated_ordinary_field_decode")
        .split_once("::")
        .unwrap()
        .1;
    let output = worth_query_testkit_execution_primary_graph_application_attempt_2::process_deadline::output(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", filter, "--test-threads=1", "--nocapture"])
                .env("WORTH_QUERY_BORROWED_FIELD_DECODE_PROBE", "1"),
        )
        .unwrap();
    assert!(
        output.status.success(),
        "ordinary field allocation probe failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
}

#[test]
fn isolated_ordinary_field_decode() {
    {
        if std::env::var_os("WORTH_QUERY_BORROWED_FIELD_DECODE_PROBE").is_none() {
            return;
        }
        let small = installed_authorization_world_with_label("small", Default::default());
        let (_, fixed_allocation) = ordinary_field_allocation(&small);
        let payload = "q".repeat(128 * 1024);
        let large = installed_authorization_world_with_label(&payload, Default::default());
        let (actual, allocated) = ordinary_field_allocation(&large);
        assert_eq!(actual, payload);
        assert!(
            allocated <= fixed_allocation + payload.len(),
            "only the owned decoded String grows with the carrier: \
         allocated {allocated}, fixed allocation {fixed_allocation}"
        );
    }
}

#[test]
fn undeclared_and_foreign_reads_deny_before_raw_callback() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let other = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let foreign = other
        .application
        .with_host_advancement(|phase| {
            other
                .invariant
                .project(
                    &phase,
                    |reader| {
                        reader
                            .resolve_entity(select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"), "open".into())
                            .unwrap()
                    },
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .into_parts()
                .0
        })
        .expect("the fixture read owns its installed host call");
    let called = Cell::new(false);
    let result = world
            .application
            .with_host_advancement(|phase| {
                crate::domain_computation::primary_graph::tests::application_attempt::predecode_admission::projection::with_reader(&phase, &world, &request, |reader| {
                    reader.field_with_predecode_admission(
                        &foreign,
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                        |_, _| {
                            called.set(true);
                            Ok::<_, ()>(())
                        },
                    )
                })
            })
            .expect("the fixture read owns its installed host call");
    let denial = result
        .unwrap_err()
        .downcast::<worth_query_execution::facade::domain_computation::WorthQueryInvariantDecisionPlanDenial>()
        .unwrap();
    assert_eq!(
        denial.kind(),
        WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity
    );
    assert!(!called.get());

    let result = world
            .application
            .with_host_advancement(|phase| {
                crate::domain_computation::primary_graph::tests::application_attempt::predecode_admission::projection::with_reader(&phase, &world, &request, |reader| {
                    let scope = reader.scope().clone();
                    // ProgramRequiredOperation declares only AccountStatus, not AccountLabel.
                    reader.field_with_predecode_admission(
                        &scope,
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel"),
                        |_, _| {
                            called.set(true);
                            Ok::<_, ()>(())
                        },
                    )
                })
            })
            .expect("the fixture read owns its installed host call");
    let denial = result
        .unwrap_err()
        .downcast::<worth_query_execution::facade::domain_computation::WorthQueryInvariantDecisionPlanDenial>()
        .unwrap();
    assert_eq!(
        denial.kind(),
        WorthQueryInvariantDecisionPlanDenialKind::UndeclaredDecisionTarget
    );
    assert!(!called.get());
}
