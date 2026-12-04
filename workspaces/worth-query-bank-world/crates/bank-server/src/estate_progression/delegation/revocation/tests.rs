#![allow(
    clippy::result_large_err,
    reason = "The court observes native Query projection and attempt refusals directly"
)]
use bank_domain::proposals::BankIdempotencyKey;
use bank_domain::schema::{CapabilityGrant, CapabilityGrantRecord, EstateRecords};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::CommitPlan;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationCommitDenialKind, WorthQueryApplicationCommitDenialStage,
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationEffectProgram,
    WorthQueryApplicationIdempotencyBinding,
};
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

use super::*;
use crate::estate_capability_admission::fixture::{
    emergency_request_world_with_alternate_bound, request_scope, GrantSpec, ESTATE, GRANT,
};
use crate::estate_progression::delegation::command_courts::CommandCourtOutcome;

#[test]
fn generic_program_cannot_bypass_the_installed_revocation_action() {
    let fixture = revocation_world("capability-revocation-generic-bypass");
    let specialist = fixture.authenticate();
    let action = revocation_action();
    let admission =
        crate::test_host_policy::with_phase(fixture.runtime.application_runtime(), |phase| {
            fixture.runtime.admit_capability_revocation(
                phase,
                &specialist,
                action,
                &request_scope(),
            )
        })
        .expect("the exact command and target should admit specialized revocation");
    let program = generic_empty_program(&fixture.runtime, admission, GRANT);
    let outcome = fixture.runtime.application_runtime().compare_and_commit(
        program,
        CommitPlan::ordinary(query_idempotency(151)),
        worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
    );
    let WorthQueryApplicationCommitOutcome::Denied(denial) = outcome else {
        panic!("generic revocation must deny before provider execution: {outcome:?}");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationCommitDenialKind::ApplicationProgramRequired
    );
    assert_eq!(
        denial.stage(),
        WorthQueryApplicationCommitDenialStage::ProposalBinding
    );
}

#[test]
fn target_status_drift_after_materialization_stales_provider_commit() {
    let fixture = revocation_world("capability-revocation-provider-currentness");
    let specialist = fixture.authenticate();
    let action = revocation_action();
    let admission =
        crate::test_host_policy::with_phase(fixture.runtime.application_runtime(), |phase| {
            fixture.runtime.admit_capability_revocation(
                phase,
                &specialist,
                action,
                &request_scope(),
            )
        })
        .expect("the exact command should admit while the target is active");
    let program =
        crate::test_host_policy::with_phase(fixture.runtime.application_runtime(), |phase| {
            materialize_capability_revocation(
                fixture.runtime.application_runtime(),
                fixture.runtime.invariant_projection(),
                phase,
                admission,
                GRANT,
            )
        })
        .expect("the exact Active -> Revoked program should materialize");

    let drift = crate::estate_progression::delegation::command_courts::complete_revocation(
        &fixture.runtime,
        &specialist,
        action,
        &idempotency(153),
        &request_scope(),
    )
    .expect("a separate public command should revoke the prepared target");
    assert!(matches!(drift, CommandCourtOutcome::Committed(_)));

    let outcome = fixture
        .runtime
        .application_program()
        .admit_program_operation::<RevokeEstateCapabilityOperation>()
        .unwrap()
        .compare_and_commit_capability_revocation(program, query_idempotency(155));
    // The prepared decision read the target Active. That fact changed, so
    // the program stales before effects on the current product.
    let WorthQueryApplicationCommitOutcome::Stale(stale) = outcome else {
        panic!("the revoked target must stale the prepared revocation: {outcome:?}");
    };
    assert!(stale.stale_fact_count() > 0);
}

#[test]
fn exact_revocation_retry_replays_after_the_grant_is_revoked() {
    let fixture = revocation_world("capability-revocation-exact-replay");
    let specialist = fixture.authenticate();
    let action = revocation_action();
    let key = idempotency(159);
    let first = crate::estate_progression::delegation::command_courts::complete_revocation(
        &fixture.runtime,
        &specialist,
        action,
        &key,
        &request_scope(),
    )
    .expect("the active grant should revoke");
    assert!(matches!(first, CommandCourtOutcome::Committed(_)));
    let replay = crate::estate_progression::delegation::command_courts::complete_revocation(
        &fixture.runtime,
        &specialist,
        action,
        &key,
        &request_scope(),
    )
    .expect("the same request should replay after revocation");
    assert!(matches!(replay, CommandCourtOutcome::RecoveredCommitted(_)));
}

fn generic_empty_program(
    runtime: &BankIdentityRuntime,
    admission: AdmittedCapabilityRevocation,
    grant: CapabilityGrantId,
) -> WorthQueryApplicationEffectProgram<
    BankSchema,
    RevokeEstateCapabilityOperation,
    EstateAction,
    EstateCase,
> {
    let projected = crate::test_host_policy::with_phase(runtime.application_runtime(), |phase| {
        runtime.invariant_projection().project_admitted_operation(
            phase,
            &admission,
            |reader, estate| project_active_estate_grant(reader, estate, grant),
            ExecutionAllocationPolicy::SystemAllocation,
        )
    })
    .unwrap();
    let (result, projection, _) = projected.into_parts();
    result.unwrap();
    crate::test_host_policy::with_phase(runtime.application_runtime(), |phase| {
        let reads = runtime
            .application_runtime()
            .begin_projected_application_read_attempt(
                phase,
                admission,
                projection,
                ExecutionAllocationPolicy::SystemAllocation,
            )
            .unwrap();
        reads
            .resolve_entity(
                phase,
                select_field::<
                    _,
                    _,
                    _,
                    <CapabilityGrantIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    CapabilityGrant,
                    CapabilityGrantRecord,
                    "CapabilityGrantIdentityField",
                ),
                grant,
            )
            .unwrap();
        reads.complete_projected_dependencies(
            phase,
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
    })
    .unwrap()
    .begin_effect_program()
    .finish()
    .unwrap()
}

fn revocation_world(
    scenario: &str,
) -> crate::estate_capability_admission::fixture::CapabilityFixture {
    emergency_request_world_with_alternate_bound(
        scenario,
        GrantSpec::emergency_view(),
        GrantSpec::emergency_view(),
        bank_domain::estate::EstateWorkflowStage::Administration,
    )
}

fn revocation_action() -> EstateAction {
    EstateAction::RevokeCapability {
        estate: ESTATE,
        grant: GRANT,
    }
}

fn idempotency(seed: u8) -> BankIdempotencyKey {
    BankIdempotencyKey::new(format!("capability-revocation-owner-{seed}")).unwrap()
}

fn query_idempotency(seed: u8) -> WorthQueryApplicationIdempotencyBinding {
    WorthQueryApplicationIdempotencyBinding::for_host_commit::<
        BankSchema,
        RevokeEstateCapabilityOperation,
        _,
        _,
    >(&seed, &seed)
    .unwrap()
}
