//! Real governance commits retain the predecessor on determinate refusal.
use worth_query_execution::facade::primary_graph::CommitPlan;
use super::capability_elevation::{
    approval_transition::{self, World},
    request_transition, terminal_lifecycle_support,
};
use super::capability_progression::time;
use worth_query_execution::facade::domain_computation::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialKind as DenialKind,
    WorthQueryApplicationCommitDenialStage as DenialStage, WorthQueryElevationApprovalOutcome,
    WorthQueryElevationCloseOutcome, WorthQueryElevationRequestOutcome, WorthQueryMandatoryReviewOutcome,
    WorthQueryOperationAuthorizationDenialKind, WorthQueryOperationAuthorizationRefusalKind,
};
use worth_query_execution::facade::primary_graph::governance::{GovernanceLifecycleKind, GovernanceLifecycleProgram};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::{
    application_attempt::{authenticated_principal, idempotency},
    fixture::{capability_elevation_seed::CapabilityElevationScenario, schema_types::live_scope,
        IdentityExecutionSchema, TouchAccountOperation},
};

mod capability_commands;
mod trace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Landed,
    DirectDenial,
    ForeignSeal,
    WindowExpired,
    StaleBasis,
}

const WINDOW_CASES: [Case; 5] = [
    Case::Landed,
    Case::DirectDenial,
    Case::ForeignSeal,
    Case::WindowExpired,
    Case::StaleBasis,
];

fn commit<K: GovernanceLifecycleKind, O: 'static, I: Clone + Send + Sync + 'static, E>(
    world: &mut World,
    mut program: GovernanceLifecycleProgram<K, IdentityExecutionSchema, O, I, E>,
    case: Case,
) -> K::Outcome {
    match case {
        Case::Landed | Case::StaleBasis => (),
        Case::DirectDenial => world.application.require_governance_program_for_test::<O>(),
        Case::ForeignSeal => {
            let donor = world
                .application
                .installed_schema()
                .installed_operation(TouchAccountOperation::reference())
                .unwrap();
            program.forge_installed_seal_for_test(donor.installed_view());
        }
        Case::WindowExpired => world.authorization_time.hold(time(106)),
    }
    world
        .application
        .compare_and_commit_governance(program, idempotency(221, 221))
}

fn assert_denial(case: Case, denial: WorthQueryApplicationCommitDenial) {
    match case {
        Case::DirectDenial => assert_eq!(denial.kind(), DenialKind::ApplicationProgramRequired),
        Case::ForeignSeal => assert_eq!(
            denial.authorization_denial_kind(),
            Some(WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::StaleInstalledOperation,
            )),
        ),
        Case::WindowExpired => {
            assert_eq!(denial.kind(), DenialKind::ProviderRejected);
            assert_eq!(denial.stage(), DenialStage::DecisionReadSet);
        }
        Case::StaleBasis => assert_stale_basis(denial),
        Case::Landed => panic!("valid program denied: {denial:?}"),
    }
}

#[test]
fn governance_commit_custody_follows_the_typed_lifecycle_outcome() {
    for case in WINDOW_CASES {
        request_case(case);
        approval_case(case);
        close_case(case);
    }
    review_case(Case::Landed);
    let command_landings = capability_commands::commands_obey_governance_custody(Case::Landed);
    for case in [Case::DirectDenial, Case::ForeignSeal] {
        review_case(case);
        capability_commands::commands_obey_governance_custody(case);
    }
    let (_, _, obligation) =
        super::capability_elevation::review_transition::denied_concurrent_review();
    assert_eq!(
        obligation.approved().request_binding().elevation_key(),
        "elevation-request-2"
    );
    capability_commands::commands_obey_governance_custody(Case::StaleBasis);
    trace::emit_governance_trace(command_landings);
}

fn request_case(case: Case) {
    let mut world = request_transition::request_world();
    let request = live_scope();
    let program = world
        .application
        .with_application_advancement(&request, |phase| {
            let custody = phase.test_host_request_for_test();
            let principal = authenticated_principal(&custody, &world, &request);
            request_transition::request_reads(
                &custody,
                &world,
                &principal,
                &request,
                request_transition::honest_input(),
            )
            .materialize_elevation_request_program()
            .unwrap()
        })
        .unwrap();
    if case == Case::StaleBasis {
        let replacement = world
            .application
            .with_application_advancement(&request, |phase| {
                let custody = phase.test_host_request_for_test();
                let principal = authenticated_principal(&custody, &world, &request);
                super::capability_progression::admitted_capability_program(
                    &phase,
                    &world,
                    &principal,
                    &request,
                    "changed label",
                )
                .0
            })
            .unwrap();
        let mutated = world.application.compare_and_commit(
            replacement,
            CommitPlan::ordinary(idempotency(220, 220)),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        );
        assert!(matches!(mutated, worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitOutcome::Committed(_)), "{mutated:?}");
    }
    match commit(&mut world, program, case) {
        WorthQueryElevationRequestOutcome::Requested(receipt) if case == Case::Landed => {
            assert_eq!(receipt.elevation_key(), "elevation-request-2");
        }
        WorthQueryElevationRequestOutcome::Denied(denial) => assert_denial(case, denial),
        other => panic!("request {case:?}: {other:?}"),
    }
}

fn approval_case(case: Case) {
    let (mut world, request, requested) =
        approval_transition::requested_world(CapabilityElevationScenario::Active);
    let identity = requested.elevation_identity().clone();
    let program = world
        .application
        .with_application_advancement(&request, |phase| {
            approval_transition::materialize_exact_approval(
                &phase.test_host_request_for_test(),
                &world,
                &request,
                requested,
            )
        })
        .unwrap();
    if case == Case::StaleBasis {
        change_retained_status(&world, &request);
    }
    match commit(&mut world, program, case) {
        WorthQueryElevationApprovalOutcome::Approved(receipt) if case == Case::Landed => {
            assert_eq!(receipt.request_binding().elevation_identity(), &identity);
        }
        WorthQueryElevationApprovalOutcome::Denied(denial, requested) => {
            assert_eq!(requested.elevation_identity(), &identity);
            if case == Case::StaleBasis {
                assert_stale_basis(denial);
            } else {
                assert_denial(case, denial);
            }
        }
        other => panic!("approval {case:?}: {other:?}"),
    }
}

fn close_case(case: Case) {
    let (mut world, request, approved) = approval_transition::exact_approved_world();
    let elevation = approved.elevation();
    let program = world
        .application
        .with_application_advancement(&request, |phase| {
            terminal_lifecycle_support::materialize_close(
                &phase.test_host_request_for_test(),
                &world,
                &request,
                approved,
            )
        })
        .unwrap();
    if case == Case::StaleBasis {
        change_retained_status(&world, &request);
    }
    match commit(&mut world, program, case) {
        WorthQueryElevationCloseOutcome::Closed(receipt) if case == Case::Landed => {
            assert_eq!(receipt.elevation(), elevation);
        }
        WorthQueryElevationCloseOutcome::Denied(denial, approved) => {
            assert_eq!(approved.elevation(), elevation);
            if case == Case::StaleBasis {
                assert_stale_basis(denial);
            } else {
                assert_denial(case, denial);
            }
        }
        other => panic!("close {case:?}: {other:?}"),
    }
}

fn review_case(case: Case) {
    let (mut world, request, approved) = approval_transition::exact_approved_world();
    let mandatory = terminal_lifecycle_support::close_exact(&world, &request, approved);
    let review = mandatory.review();
    let program = world
        .application
        .with_application_advancement(&request, |phase| {
            terminal_lifecycle_support::materialize_review(
                &phase.test_host_request_for_test(),
                &world,
                &request,
                mandatory,
            )
        })
        .unwrap();
    match commit(&mut world, program, case) {
        WorthQueryMandatoryReviewOutcome::Reviewed(receipt)
            if matches!(case, Case::Landed | Case::WindowExpired) =>
        {
            assert_eq!(receipt.review(), review);
        }
        WorthQueryMandatoryReviewOutcome::Denied(denial, mandatory) => {
            assert_eq!(mandatory.review(), review);
            assert_denial(case, denial);
        }
        other => panic!("review {case:?}: {other:?}"),
    }
}

fn change_retained_status(
    world: &World,
    request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
) {
    use super::capability_elevation::{mutation::set_status, CapabilityElevationStatus};
    world
        .application
        .with_application_advancement(request, |phase| {
            let custody = phase.test_host_request_for_test();
            set_status(
                &custody,
                &custody.borrowed_request_for_test(),
                world,
                "elevation-2",
                CapabilityElevationStatus::Revoked,
            );
        })
        .unwrap();
}

fn assert_stale_basis(denial: WorthQueryApplicationCommitDenial) {
    assert_eq!(denial.kind(), DenialKind::ProductBasisStale, "{denial:?}");
    assert_eq!(denial.stage(), DenialStage::InvariantExecution);
}
