#![allow(
    clippy::result_large_err,
    reason = "The court observes native Query projection and attempt refusals directly"
)]
//! Native uniqueness protects a child grant ID even when the delegation
//! decides without reading it.

use super::prepared_currentness::grants_named;
use super::*;
use crate::estate_progression::delegation::command_courts::CommandCourtOutcome;
use bank_domain::schema::{
    AccountRecords, Branch, BranchIdentity, EstateRecords, Institution, InstitutionIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

#[test]
fn concurrent_delegations_that_do_not_read_their_child_id_conflict() {
    let fixture = delegation_world("delegation-unread-child-identity");
    let specialist = fixture.authenticate();
    let action = delegated_action();
    let first = materialize_unread(&fixture.runtime, &specialist, action);
    let second = materialize_unread(&fixture.runtime, &specialist, action);

    let committed = commit(&fixture, first, 171);
    assert!(
        matches!(committed, WorthQueryApplicationCommitOutcome::Committed(_)),
        "the first delegation commits: {committed:?}"
    );
    assert_unique_value_taken(commit(&fixture, second, 173));
    assert_eq!(grants_named(&fixture, &specialist, CHILD), 1);

    // A request prepared after the commit observes the grant and is denied
    // by the unique law, with its own kind.
    let late = commit(
        &fixture,
        materialize_unread(&fixture.runtime, &specialist, action),
        175,
    );
    assert_unique_value_taken(late);
    assert_eq!(grants_named(&fixture, &specialist, CHILD), 1);

    // The committed request's retry resolves its record before the law runs.
    let retry = commit(
        &fixture,
        materialize_unread(&fixture.runtime, &specialist, action),
        171,
    );
    assert!(
        matches!(
            retry,
            WorthQueryApplicationCommitOutcome::RecoveredCommitted(_)
        ),
        "a retry of the committed delegation replays: {retry:?}"
    );
}

/// A grant id is never reused: once a grant's status changes, its id still
/// names it, so delegating that id again is denied.
#[test]
fn a_revoked_child_id_cannot_be_delegated_again() {
    let fixture = delegation_world("delegation-unread-revoked-child");
    let specialist = fixture.authenticate();
    let action = delegated_action();
    let delegated = crate::estate_progression::delegation::command_courts::complete_delegation(
        &fixture.runtime,
        &specialist,
        action,
        &idempotency(177),
        &request_scope(),
    )
    .expect("the child delegates");
    assert!(matches!(delegated, CommandCourtOutcome::Committed(_)));
    let revoked = crate::estate_progression::delegation::command_courts::complete_revocation(
        &fixture.runtime,
        &specialist,
        EstateAction::RevokeCapability {
            estate: ESTATE,
            grant: CHILD,
        },
        &idempotency(179),
        &request_scope(),
    )
    .expect("the child's status changes under the unique id");
    assert!(matches!(revoked, CommandCourtOutcome::Committed(_)));

    let again = commit(
        &fixture,
        materialize_unread(&fixture.runtime, &specialist, action),
        181,
    );
    assert_unique_value_taken(again);
    assert_eq!(grants_named(&fixture, &specialist, CHILD), 1);
}

/// The bank reads its child id itself, so its own rule denies a taken id
/// before the unique law is reached.
#[test]
fn the_bank_s_own_child_rule_is_seen_before_the_unique_law() {
    let fixture = delegation_world("delegation-unread-denial-order");
    let specialist = fixture.authenticate();
    let action = delegated_action();
    crate::estate_progression::delegation::command_courts::complete_delegation(
        &fixture.runtime,
        &specialist,
        action,
        &idempotency(183),
        &request_scope(),
    )
    .expect("the child delegates");
    let late = crate::estate_progression::delegation::command_courts::complete_delegation(
        &fixture.runtime,
        &specialist,
        action,
        &idempotency(185),
        &request_scope(),
    );
    assert!(
        matches!(
            late,
            Err(BankEstateProgressionDenial::CapabilityDelegationProjection(
                BankCapabilityDelegationProjectionDenial::ChildGrantExists
            ))
        ),
        "the bank's projection denies first: {late:?}"
    );
}

fn assert_unique_value_taken(outcome: WorthQueryApplicationCommitOutcome) {
    let WorthQueryApplicationCommitOutcome::Denied(denial) = outcome else {
        panic!("a taken child id denies the delegation: {outcome:?}");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationCommitDenialKind::UniqueValueTaken
    );
    let keyed = denial
        .keyed_entity()
        .expect("the declared key remains available");
    assert_eq!(keyed.entity(), "CapabilityGrant");
    assert_eq!(keyed.field(), "CapabilityGrantIdentityField");
    assert_eq!(
        keyed.key(),
        Some(&worth_foundational::facade::AspectValue::UInt64(
            CHILD.get()
        )),
    );
}

fn commit(
    fixture: &crate::estate_capability_admission::fixture::CapabilityFixture,
    program: DelegationProgram,
    seed: u8,
) -> WorthQueryApplicationCommitOutcome {
    fixture
        .runtime
        .application_program()
        .admit_program_operation::<DelegateEstateCapabilityOperation>()
        .unwrap()
        .compare_and_commit_capability_delegation(program, query_idempotency(seed))
}

/// Materializes the delegation from a projection that checks the scope's
/// relations and never selects the child id.
fn materialize_unread(
    runtime: &BankIdentityRuntime,
    principal: &BankAuthenticatedPrincipal,
    action: EstateAction,
) -> DelegationProgram {
    let child = delegation_command(action).unwrap().child;
    let admission = crate::test_host_policy::with_phase(runtime.application_runtime(), |phase| {
        runtime.admit_delegation(phase, principal, action, child, &request_scope())
    })
    .expect("the delegation admits");
    let projected = crate::test_host_policy::with_phase(runtime.application_runtime(), |phase| {
        runtime.invariant_projection().project_admitted_operation(
            phase,
            &admission,
            |reader, estate| {
                let branch = reader.resolve_entity(
                    select_field::<_, _, _, <BranchIdentityField as RecordSelection>::Value, _, _>(
                        EstateRecords,
                        Branch,
                        BranchIdentity,
                        "BranchIdentityField",
                    ),
                    child.scope.branch,
                )?;
                let institution = reader.resolve_entity(
                    select_field::<
                        _,
                        _,
                        _,
                        <InstitutionIdentityField as RecordSelection>::Value,
                        _,
                        _,
                    >(
                        AccountRecords,
                        Institution,
                        InstitutionIdentity,
                        "InstitutionIdentityField",
                    ),
                    child.scope.institution,
                )?;
                reader.require_decision_relation(EstateBranch::reference(), estate, &branch)?;
                reader.require_decision_relation(
                    BranchInstitution::reference(),
                    &branch,
                    &institution,
                )?;
                Ok::<_, BankCapabilityDelegationProjectionDenial>(())
            },
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
    })
    .expect("the scope projects");
    let (result, projection, _) = projected.into_parts();
    result.expect("the scope's relations hold");
    crate::test_host_policy::with_phase(runtime.application_runtime(), |phase| {
        runtime
            .application_runtime()
            .begin_projected_application_read_attempt(
                phase,
                admission,
                projection,
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .expect("the read attempt begins")
            .complete_projected_dependencies(
                phase,
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .expect("the dependencies complete")
            .materialize_capability_delegation_program(
                phase,
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
    })
    .expect("Query materializes the activation with its child id's absence")
}
