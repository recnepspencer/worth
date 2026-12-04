//! Native direct and producer entry refusals preserve the selected commit.

use worth_query_execution::facade::primary_graph::CommitPlan;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::program_fixture::admitted_program_required_program;
use crate::process::domain_computation::primary_graph::tests::application_attempt::*;
use worth_query_execution::court_doors_for_test::equality_type_id::EqualityTypeId as TypeId;

#[test]
fn declaration_derived_program_requirement_denies_the_raw_commit_entry() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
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
    let operation = world
        .application
        .installed_schema()
        .installed_operation(ProgramRequiredOperation::reference())
        .unwrap();
    let admission = world
        .application
        .with_host_advancement(|phase| {
            world
        .selected_product(&(phase).test_host_request_for_test(), )
        .authorize_operation(&phase,
            &principal,
            &account,
            &operation,
            worth_query_declaration::facade::application_schema::TypedMutationPreconditions::new(),
            &request,
        )
        .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let (_, projection, _) = world
        .application
        .with_host_advancement(|phase| {
            world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, projected| {
                        reader
                            .require_decision_field(projected, select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"))
                            .unwrap();
                    },
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .into_parts()
        })
        .expect("the fixture read owns its installed host call");
    let mut effects = world
        .application
        .with_host_advancement(|phase| {
            world
                .application
                .begin_projected_application_read_attempt(
                    &phase,
                    admission,
                    projection,
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .complete_projected_dependencies(
                    &phase,
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .begin_effect_program()
        })
        .expect("the fixture read owns its installed host call");
    let account = effects.existing_entity(&account).unwrap();
    effects
        .write_field(
            &account,
            select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
            ProgramRequiredInput::new("program-owned").status,
        )
        .unwrap();
    let program = effects.finish().unwrap();
    let predecessor = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .product()
                .selected_commit()
                .clone()
        })
        .expect("the fixture read owns its installed host call");

    let WorthQueryApplicationCommitOutcome::Denied(denial) = world.application.compare_and_commit(
        program,
        CommitPlan::ordinary(idempotency(37, 37)),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    ) else {
        panic!("a declaration-required program must deny the raw commit entry");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationCommitDenialKind::ApplicationProgramRequired
    );
    assert_eq!(
        denial.stage(),
        WorthQueryApplicationCommitDenialStage::ProposalBinding
    );
    let expected = format!(
        "operation {} requires the program commit lane",
        std::any::type_name::<ProgramRequiredOperation>()
    );
    assert_eq!(denial.detail(), Some(expected.as_str()));
    world
        .application
        .with_host_advancement(|phase| {
            assert_eq!(
                world
                    .selected_product(&(phase).test_host_request_for_test(),)
                    .product()
                    .selected_commit(),
                &predecessor
            )
        })
        .expect("the fixture read owns its installed host call");
}

#[test]
fn installed_program_denies_raw_commit_for_an_unlisted_operation() {
    let mut world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    assert!(!(*world.application.program_required_operations_for_test())
        .contains(&TypeId::of_for_test::<TouchAccountOperation>()));
    (*world.application.program_support_mut_for_test()) = Some(installed_program_support(
        world.application.installed_schema_for_test(),
    ));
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
    let predecessor = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .product()
                .selected_commit()
                .clone()
        })
        .expect("the fixture read owns its installed host call");
    let program = world
        .application
        .with_host_advancement(|phase| {
            admitted_program(
                &phase,
                &world,
                &principal,
                &account,
                &request,
                "program-owned",
            )
        })
        .expect("the fixture read owns its installed host call");
    let WorthQueryApplicationCommitOutcome::Denied(denial) = world.application.compare_and_commit(
        program,
        CommitPlan::ordinary(idempotency(38, 38)),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    ) else {
        panic!("an installed program must deny every raw commit entry");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationCommitDenialKind::ApplicationProgramRequired
    );
    assert_eq!(
        denial.stage(),
        WorthQueryApplicationCommitDenialStage::ProposalBinding
    );
    let expected = format!(
        "operation {} requires the program commit lane",
        std::any::type_name::<TouchAccountOperation>()
    );
    assert_eq!(denial.detail(), Some(expected.as_str()));
    world
        .application
        .with_host_advancement(|phase| {
            assert_eq!(
                world
                    .selected_product(&(phase).test_host_request_for_test(),)
                    .product()
                    .selected_commit(),
                &predecessor
            )
        })
        .expect("the fixture read owns its installed host call");
}

#[test]
fn program_output_producer_names_an_operation_not_installed_as_conditional() {
    {
        let mut world = installed_authorization_world(true, worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());
        (*world.application.program_support_mut_for_test()) = Some(installed_program_support(
            world.application.installed_schema_for_test(),
        ));
        let request = live_scope();
        let principal = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();

                authenticated_principal(
                    &(host_custody.phase_for_application_for_test(&world.application))
                        .test_host_request_for_test(),
                    &world,
                    &request,
                )
            })
            .expect("the fixture read owns its installed host call");
        let account = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();

                resolved_account(
                    &(host_custody.phase_for_application_for_test(&world.application))
                        .test_host_request_for_test(),
                    &world,
                    "open",
                    &request,
                )
            })
            .expect("the fixture read owns its installed host call");
        let predecessor = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();

                world
                    .selected_product(
                        &(host_custody.phase_for_application_for_test(&world.application))
                            .test_host_request_for_test(),
                    )
                    .product()
                    .selected_commit()
                    .clone()
            })
            .expect("the fixture read owns its installed host call");
        let program = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();

                admitted_program_required_program(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &world,
                    &principal,
                    &account,
                    &request,
                    "program-owned",
                )
            })
            .expect("the fixture read owns its installed host call");
        let outcome = world
            .application
            .with_application_advancement(&request, |phase| {
                let execution = &phase.borrowed_request_for_test();
                world.application.compare_and_commit(
                    program,
                    CommitPlan::ordinary(idempotency(39, 39))
                        .within_request(&phase, execution)
                        .for_output_producer(None)
                        .retain_output_observation(),
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
            })
            .unwrap();
        let WorthQueryApplicationCommitOutcome::Denied(denial) = outcome else {
            panic!("an ordinary mutation cannot enter as a conditional producer: {outcome:?}");
        };
        assert_eq!(
            denial.kind(),
            WorthQueryApplicationCommitDenialKind::ApplicationProgramRequired
        );
        assert_eq!(
            denial.stage(),
            WorthQueryApplicationCommitDenialStage::ProposalBinding
        );
        let expected = format!(
            "operation {} is not installed as a conditional operation",
            std::any::type_name::<ProgramRequiredOperation>()
        );
        assert_eq!(denial.detail(), Some(expected.as_str()));
        world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();

                assert_eq!(
                    world
                        .selected_product(
                            &(host_custody.phase_for_application_for_test(&world.application))
                                .test_host_request_for_test(),
                        )
                        .product()
                        .selected_commit(),
                    &predecessor
                )
            })
            .expect("the fixture read owns its installed host call");
    }
}
