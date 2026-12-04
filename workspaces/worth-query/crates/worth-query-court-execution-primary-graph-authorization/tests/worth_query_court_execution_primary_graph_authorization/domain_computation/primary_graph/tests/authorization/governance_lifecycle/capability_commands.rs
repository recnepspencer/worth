use super::super::capability_progression::{capability_input, time};
use super::{assert_denial, commit, idempotency, Case, World};
use worth_execution::ExecutionAllocationPolicy::SystemAllocation;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::domain_computation::{
    WorthQueryApplicationCommitOutcome, WorthQueryCapabilityRevocationProgram,
    WorthQueryDelegationActivationProgram,
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    capability::governance_commands::*, capability_world_installation::installed_delegated_capability_world,
    schema_types::live_scope, Account, AccountPolicy, CapabilityResource, CapabilityStatus,
    CapabilityTouchInput, CapabilityTouchOperation, ExecutionRecords,
    IdentityExecutionSchema, TouchAccountCapability,
};

pub(super) const TRUSTED_SECONDS: u64 = 100;

pub(super) fn commands_obey_governance_custody(case: Case) -> [bool; 2] {
    let mut delegated_world = installed_delegated_capability_world();
    delegated_world
        .authorization_time
        .hold(time(TRUSTED_SECONDS));
    let delegation = delegation_program(&delegated_world);
    if case == Case::StaleBasis {
        revoke_parent(&delegated_world);
    }
    let delegated = check_outcome(case, commit(&mut delegated_world, delegation, case), true);

    let mut revoked_world = installed_delegated_capability_world();
    revoked_world.authorization_time.hold(time(TRUSTED_SECONDS));
    let revocation = revocation_program(&revoked_world);
    if case == Case::StaleBasis {
        revoke_parent(&revoked_world);
    }
    let revoked = check_outcome(case, commit(&mut revoked_world, revocation, case), false);
    [delegated, revoked]
}

fn revoke_parent(world: &World) {
    let outcome = world
        .application
        .compare_and_commit_governance(revocation_program(world), idempotency(231, 231));
    assert!(
        matches!(outcome, WorthQueryApplicationCommitOutcome::Committed(_)),
        "{outcome:?}"
    );
}

fn check_outcome(
    case: Case,
    outcome: WorthQueryApplicationCommitOutcome,
    delegation: bool,
) -> bool {
    match (case, outcome, delegation) {
        (Case::Landed, WorthQueryApplicationCommitOutcome::Committed(_), _) => true,
        (Case::StaleBasis, WorthQueryApplicationCommitOutcome::Stale(stale), false) => {
            assert!(stale.stale_fact_count() > 0);
            false
        }
        (Case::StaleBasis, WorthQueryApplicationCommitOutcome::Denied(denial), true) => {
            assert_eq!(
                denial.kind(),
                super::DenialKind::ProviderRejected,
                "{denial:?}"
            );
            assert_eq!(
                denial.stage(),
                super::DenialStage::DecisionReadSet,
                "{denial:?}"
            );
            false
        }
        (
            Case::DirectDenial | Case::ForeignSeal,
            WorthQueryApplicationCommitOutcome::Denied(denial),
            _,
        ) => {
            assert_denial(case, denial);
            false
        }
        (case, other, delegation) => {
            panic!("capability command {case:?}, delegation={delegation}: {other:?}")
        }
    }
}

fn delegation_program(
    world: &World,
) -> WorthQueryDelegationActivationProgram<
    IdentityExecutionSchema,
    DelegateAccountGrant,
    CapabilityTouchInput,
    Account,
> {
    let request = live_scope();
    let application = &world.application;
    application
        .with_application_advancement(&request, |phase| {
            let custody = phase.test_host_request_for_test();
            let installed = application.installed_schema();
            let principal =
                super::approval_transition::authenticated(&custody, world, "bob", &request);
            let capability = installed
                .capability(
                    DelegateAccountCapability::reference(),
                    DelegateAccountGrant::reference(),
                )
                .unwrap();
            let target = installed
                .capability(
                    TouchAccountCapability::reference(),
                    CapabilityTouchOperation::reference(),
                )
                .unwrap();
            let operation = installed
                .installed_operation(DelegateAccountGrant::reference())
                .unwrap();
            let access = world
                .selected_product(&custody)
                .admit_capability_access(
                    &phase,
                    &principal,
                    &capability,
                    capability_input(100),
                    &request,
                )
                .unwrap();
            let admission = application
                .authorize_capability_delegation(
                    &phase,
                    access,
                    &target,
                    &operation,
                    Default::default(),
                )
                .unwrap();
            let (decision, projection, _) = world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, account| {
                        reader.require_decision_field(
                            account,
                            select_field::<_, _, _, String, _, _>(
                                ExecutionRecords,
                                Account,
                                AccountPolicy,
                                "AccountIdentity",
                            ),
                        )
                    },
                    SystemAllocation,
                )
                .unwrap()
                .into_parts();
            decision.unwrap();
            application
                .begin_projected_application_read_attempt(
                    &phase,
                    admission,
                    projection,
                    SystemAllocation,
                )
                .unwrap()
                .complete_projected_dependencies(&phase, SystemAllocation)
                .unwrap()
                .materialize_capability_delegation_program(&phase, SystemAllocation)
                .unwrap()
        })
        .unwrap()
}

fn revocation_program(
    world: &World,
) -> WorthQueryCapabilityRevocationProgram<
    IdentityExecutionSchema,
    RevokeAccountGrant,
    CapabilityTouchInput,
    Account,
> {
    let request = live_scope();
    let application = &world.application;
    application
        .with_application_advancement(&request, |phase| {
            let custody = phase.test_host_request_for_test();
            let installed = application.installed_schema();
            let principal =
                super::approval_transition::authenticated(&custody, world, "bob", &request);
            let capability = installed
                .capability(
                    RevokeAccountCapability::reference(),
                    RevokeAccountGrant::reference(),
                )
                .unwrap();
            let operation = installed
                .installed_operation(RevokeAccountGrant::reference())
                .unwrap();
            let access = world
                .selected_product(&custody)
                .admit_capability_access(
                    &phase,
                    &principal,
                    &capability,
                    capability_input(100),
                    &request,
                )
                .unwrap();
            let admission = application
                .authorize_capability_revocation(
                    &phase,
                    access,
                    &capability,
                    &operation,
                    Default::default(),
                )
                .unwrap();
            let (_, projection, _) = world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, account| {
                        let grant = reader
                            .resolve_entity(grant_identity(), TARGET_GRANT.into())
                            .unwrap();
                        reader
                            .require_decision_relation(
                                CapabilityResource::reference(),
                                &grant,
                                account,
                            )
                            .unwrap();
                        assert_eq!(
                            reader.decision_field(&grant, grant_status()).unwrap(),
                            Some(CapabilityStatus::Active)
                        );
                    },
                    SystemAllocation,
                )
                .unwrap()
                .into_parts();
            let reads = application
                .begin_projected_application_read_attempt(
                    &phase,
                    admission,
                    projection,
                    SystemAllocation,
                )
                .unwrap();
            let grant = reads
                .resolve_entity(&phase, grant_identity(), TARGET_GRANT.into())
                .unwrap();
            reads
                .complete_projected_dependencies(&phase, SystemAllocation)
                .unwrap()
                .materialize_capability_revocation_program(&grant)
                .unwrap()
        })
        .unwrap()
}
