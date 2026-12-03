use std::cell::Cell;
use std::time::Duration;
use worth_query_execution::facade::domain_computation::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::authenticated_principal;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::capability_world_installation::installed_capability_authorization_world;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
use crate::domain_computation::primary_graph::tests::authorization::capability_progression::admitted_capability_operation;
use crate::domain_computation::primary_graph::tests::authorization::capability_progression::time;
use worth_query_execution::facade::domain_computation::WorthQueryOperationAuthorizationDenialKind;

#[test]
fn commit_authorization_rechecks_cancellation_when_governed() {
    let world = installed_capability_authorization_world();
    world
        .authorization_time
        .script([time(100), time(100), time(100)]);
    let cancellation = WorthQueryCancellationSource::new();
    let request = WorthQueryRequestScope::new(
        Some(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system().now() + Duration::from_secs(60)),
        cancellation.token(),
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let principal = world
        .application
        .with_host_advancement(|phase| {
            authenticated_principal(&(phase).test_host_request_for_test(), &world, &request)
        })
        .expect("the fixture read owns its installed host call");
    let mut admission = world
        .application
        .with_host_advancement(|phase| {
            admitted_capability_operation(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let commit_authorization = admission
        .take_authorization_dependencies_for_test(
            (*(*world.application.runtime_for_test()).authorization_for_test()).bridge(),
        )
        .unwrap();
    let commit_lane = (*(*world.application.runtime_for_test()).primary_provider_for_test())
        .application_branch_commit_lane_for_test(
            admission
                .graph_work_for_test()
                .mutation_product()
                .unwrap()
                .observation_for_test(),
        );
    let coordination = commit_lane.enter_for_test();
    let proof = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            commit_authorization
                .authorize_application_commit_for_test(
                    &host_custody.borrowed_request_for_test(),
                    &world.application,
                    &admission,
                    &coordination,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");

    cancellation.cancel();

    let governed_action_ran = Cell::new(false);
    assert!(proof
        .govern_for_test((), |()| governed_action_ran.set(true))
        .is_err());
    assert!(!governed_action_ran.get());
}

#[test]
fn commit_basis_cannot_be_paired_with_a_different_admitted_operation() {
    let world = installed_capability_authorization_world();
    world
        .authorization_time
        .script([time(100), time(100), time(100), time(100)]);
    let request = live_scope();
    let principal = world
        .application
        .with_host_advancement(|phase| {
            authenticated_principal(&(phase).test_host_request_for_test(), &world, &request)
        })
        .expect("the fixture read owns its installed host call");
    let mut source = world
        .application
        .with_host_advancement(|phase| {
            admitted_capability_operation(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let target = world
        .application
        .with_host_advancement(|phase| {
            admitted_capability_operation(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let source_authorization = source
        .take_authorization_dependencies_for_test(
            (*(*world.application.runtime_for_test()).authorization_for_test()).bridge(),
        )
        .unwrap();
    let commit_lane = (*(*world.application.runtime_for_test()).primary_provider_for_test())
        .application_branch_commit_lane_for_test(
            target
                .graph_work_for_test()
                .mutation_product()
                .unwrap()
                .observation_for_test(),
        );
    let coordination = commit_lane.enter_for_test();

    let Err(denial) = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            source_authorization.authorize_application_commit_for_test(
                &host_custody.borrowed_request_for_test(),
                &world.application,
                &target,
                &coordination,
            )
        })
        .expect("the fixture read owns its installed host call")
    else {
        panic!("a commit basis must remain bound to its originating admission");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::InconsistentDecision
        )
    );
}

#[test]
fn commit_basis_cannot_be_revalidated_by_a_foreign_runtime() {
    let source_world = installed_capability_authorization_world();
    let foreign_world = installed_capability_authorization_world();
    source_world
        .authorization_time
        .script([time(100), time(100)]);
    let request = live_scope();
    let principal = source_world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            authenticated_principal(&host_custody, &source_world, &request)
        })
        .expect("the fixture read owns its installed host call");
    let mut admission = source_world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            admitted_capability_operation(&host_custody, &source_world, &principal, &request)
        })
        .expect("the fixture read owns its installed host call");
    let commit_authorization = admission
        .take_authorization_dependencies_for_test(
            (*(*source_world.application.runtime_for_test()).authorization_for_test()).bridge(),
        )
        .unwrap();
    let commit_lane = (*(*source_world.application.runtime_for_test()).primary_provider_for_test())
        .application_branch_commit_lane_for_test(
            admission
                .graph_work_for_test()
                .mutation_product()
                .unwrap()
                .observation_for_test(),
        );
    let coordination = commit_lane.enter_for_test();

    let Err(denial) = foreign_world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            commit_authorization.authorize_application_commit_for_test(
                &host_custody.borrowed_request_for_test(),
                &foreign_world.application,
                &admission,
                &coordination,
            )
        })
        .expect("the fixture read owns its installed host call")
    else {
        panic!("a foreign runtime must not revalidate an admitted operation");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignRuntime)
    );
}

fn assert_held_lane_readmission_denial(
    world: &worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authorization_world_installation::AuthorizationWorld,
    workflow_approval: Option<worth_query_execution::court_doors_for_test::domain_computation::authorization::workflow_approval_authority::WorthQueryWorkflowApprovalAuthorityBasis>,
    expect_unchanged_fast_path: bool,
    while_lane_held: impl FnOnce(
        &worth_execution::ExecutionRequest<'_, '_>,
        worth_relational::facade::identity::EntityId,
    ),
    expected_refusal: AuthorizationRefusal,
) {
    use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::provider_execution as pe;
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::{
        idempotency, preimage_evidence::{retained_status_program, RetentionMutationBreadth}, resolved_account,
    };

    let request = live_scope();
    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            let app_phase = host.phase_for_application_for_test(&world.application);
            let app_host = app_phase.test_host_request_for_test();
            let principal = authenticated_principal(&app_host, world, &request);
            let mapping_id = principal.mapping_entity_id_for_test();
            let account = resolved_account(&app_host, world, "open", &request);
            let program = retained_status_program(
                &app_host, world, &principal, &account, &request,
                "held-lane-update", RetentionMutationBreadth::Narrow,
            );
            let key = idempotency(211, 212);
            let prepared = pe::phase::prepared::entry_custody::preparation::prepare_application_commit(
                &phase.borrowed_request_for_test(),
                pe::phase::prepared::WorthQueryApplicationCommitPreparationRequest::new_for_test(
                    world.application.validate_commit_program_in_advancement_for_test(&phase, program)
                        .unwrap_or_else(|outcome| panic!("fixture admission: {outcome:?}")),
                    key, None, None,
                ),
            );
            let pe::phase::prepared::WorthQueryApplicationCommitPreparation::Ready(prepared) = prepared else {
                panic!("fixture must reach ordinary prepared posture");
            };
            let running_commit = pe::phase::prepared::running::start_managed_application_commit(&phase, &world.application, prepared)
                .unwrap_or_else(|outcome| panic!("fixture must start: {outcome:?}"));
            let (coupled_outputs, admission, _lease, provider_attempt, outcome_identity, _wf,
                 authorization, idempotency, mut running, mutation_run, mut attempt_basis,
                 aftermath_causality, _completion) = running_commit.into_parts_for_test();
            let mut authorization = authorization.with_workflow_approval_authority(workflow_approval);
            let original_completion = attempt_basis.take_original_completion_for_test();
            let product = attempt_basis.retained_product();
            let provider = (*world.application.runtime_for_test()).primary_provider_for_test();
            let admitted = pe::phase::prepared::running::progression::session_admission::admit_provider_session(
                &phase, &mut running,
                (*world.application.runtime_for_test()).primary_graph_authority_for_test(),
                product.retained_clone_for_test(), mutation_run,
            ).unwrap_or_else(|_| panic!("fixture must admit provider session"));
            let _registered = admitted.register_for_test(
                &mut authorization, provider_attempt, attempt_basis,
                pe::phase::prepared::running::progression::registered::WorthQueryProviderAttemptRegistrationContext::new_for_test(
                    provider, &admission, idempotency, outcome_identity, aftermath_causality.as_ref(),
                ),
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            ).unwrap_or_else(|_| panic!("fixture must register"));
            let authorization = authorization.finish_registration().expect("registration preserves authorization facts");
            let commit_lane = (*provider).application_branch_commit_lane_for_test(product.observation_for_test());
            let coordination = commit_lane.enter_for_test();
            let authority = pe::phase::prepared::running::progression::WorthQueryApplicationCommitProgressionAuthority::new_for_test(
                &world.application, provider, &admission, authorization, idempotency,
                &coordination, &product, &original_completion, aftermath_causality, &coupled_outputs,
            );
            let execution = phase.borrowed_request_for_test();
            let held = pe::phase::prepared::running::progression::authorized::authorize_held_commit(&execution, &authority)
                .unwrap_or_else(|_| panic!("initial held authorization must succeed"));
            if expect_unchanged_fast_path {
                assert!(pe::phase::prepared::running::progression::authorized::readmit_if_basis_can_move(&execution, &authority, &held).is_none());
            }
            while_lane_held(&execution, mapping_id);
            let Some(Err(pe::outcome::WorthQueryProviderProgressionOutcome::Denied(denial))) =
                pe::phase::prepared::running::progression::authorized::readmit_if_basis_can_move(&execution, &authority, &held)
            else {
                panic!("moving basis in held lane must force readmission and deny");
            };
            assert_eq!(
                denial.authorization_denial_kind(),
                Some(WorthQueryOperationAuthorizationDenialKind::Refused(expected_refusal))
            );
        })
        .expect("fixture host advancement");
}

#[test]
fn observed_workflow_approval_expiring_in_held_lane_denies_with_capability_expired() {
    use crate::domain_computation::primary_graph::tests::authorization::workflow_approval_revalidation::durable_approval_basis;
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::capability_world_installation::installed_inspection_capability_world;

    let world = installed_inspection_capability_world();
    world.authorization_time.hold(time(100));
    let request = live_scope();
    let basis = world
        .application
        .with_host_advancement(|phase| {
            let principal =
                authenticated_principal(&phase.test_host_request_for_test(), &world, &request);
            let admission = admitted_capability_operation(
                &phase.test_host_request_for_test(),
                &world,
                &principal,
                &request,
            );
            let host = phase.test_host_request_for_test();
            durable_approval_basis(&host.borrowed_request_for_test(), &admission)
        })
        .expect("fixture approval basis");
    assert_held_lane_readmission_denial(
        &world,
        Some(basis),
        false,
        |_execution, _mapping| world.authorization_time.hold(time(10_000)),
        AuthorizationRefusal::CapabilityExpired,
    );
}

#[test]
fn non_lane_principal_revocation_in_held_lane_denies_with_stale_principal() {
    use crate::domain_computation::primary_graph::tests::authorization::capability_commit_revalidation::disable_mapping;
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::capability_world_installation::installed_inspection_capability_world;

    let world = installed_inspection_capability_world();
    world.authorization_time.hold(time(100));
    assert_held_lane_readmission_denial(
        &world,
        None,
        true,
        |execution, mapping_id| disable_mapping(execution, &world, mapping_id),
        AuthorizationRefusal::StalePrincipal,
    );
}
