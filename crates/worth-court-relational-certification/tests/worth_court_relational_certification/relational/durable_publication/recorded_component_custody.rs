//! A checkpoint retains only actual external component obligations.
//! Restored C2 roster census of
//! 0615dd733c:crates/worth-relational/src/tests/durability/contracts/recorded_component_checkpoint.rs
//! (`recorded_component_checkpoint_omits_released_components_and_plain_observations`).
//! Fixture adaptations: the same-SHA `original` fixture is the testkit's
//! `original` over `TestDurableMedium`; the private directory decode is the
//! owner's `inspect_component_roster`. The other C2 portions of that file are
//! restored in place in `recorded_original_checkpoint_journeys.rs`, with
//! `recorded_original_retirement_preserves_both_leases_across_busy_and_stop`.
use super::*;
use std::sync::Arc;
use worth_relational::facade::durability::{
    RelationalCheckpointArtifactPolicy, RelationalCheckpointMember, RelationalDurableColdSource,
};
use worth_relational::facade::history::BranchId;

#[test]
fn recorded_component_checkpoint_captures_both_recovered_roots_of_a_closed_branch() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let mut source = durable_runtime(&medium);
    create_entity(execution, &source, "retained-root-seed");
    super::branch_history_publications::fork(execution, &source, "closed");
    let branch = BranchId("closed".into());
    let identity = source.branch_identity(&branch).unwrap();

    let original = ["first-root", "second-root"].map(|key| {
        let outcome = super::checkpoint_root_publications::create_on_branch(
            execution,
            &source,
            key,
            branch.clone(),
        );
        release_test_commit_snapshot(&source, &outcome);
        let (_, basis) = source.observe_branch(&identity).unwrap();
        let recorded = source
            .owner_component_services()
            .basis_port()
            .export_recorded_current_component(execution, &basis)
            .unwrap();
        (recorded, source.retain_component_basis(&basis).unwrap())
    });
    let first = capture(execution, &source);
    let prior_members = first
        .members()
        .iter()
        .map(RelationalCheckpointMember::locator)
        .collect::<Vec<_>>();
    medium.file_checkpoint(first);
    let recorded = original.map(|(recorded, lease)| {
        source.release_component_basis(lease).unwrap();
        recorded
    });
    assert_ne!(recorded[0].target(), recorded[1].target());
    source.delete_branch(execution, &identity).unwrap();
    drop(source);

    let (recovered, authority) = recover(execution, &medium);
    assert!(recovered.branch_identity(&branch).is_err());
    let _leases = recorded.each_ref().map(|recorded| {
        let basis = authority
            .admit_recorded_component(execution, &recovered, recorded)
            .unwrap()
            .into_basis();
        recovered.retain_component_basis(&basis).unwrap()
    });
    let next = recovered
        .durability_authority()
        .native_checkpoint_with_policy(
            execution,
            execution.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &prior_members,
                source: Some(medium.clone()),
            },
        )
        .unwrap();
    medium.file_checkpoint(next.clone());
    let roster = next
        .inspect_component_roster(execution, medium)
        .unwrap()
        .unwrap();
    for recorded in &recorded {
        assert!(roster.recorded_components.contains(recorded.descriptor()));
    }
}

#[test]
fn recorded_component_checkpoint_omits_released_components_and_plain_observations() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let original = original(execution, false);
    let source: Arc<dyn RelationalDurableColdSource> = original.medium.clone();
    let checkpoint = capture(execution, &original.source);
    original.medium.file_checkpoint(checkpoint.clone());
    let roster = checkpoint
        .inspect_component_roster(execution, source.clone())
        .unwrap()
        .unwrap();
    assert_eq!(roster.retained_roots, 1);
    assert_eq!(roster.retained_empty_components, 0);
    assert!(!roster
        .recorded_components
        .iter()
        .any(|component| component == original.before.descriptor()
            || component == original.after.descriptor()));

    // An ordinary observation has no external durable component obligation.
    let (_, observed) = original
        .source
        .observe_branch(&original.source.main_branch_identity())
        .unwrap();
    create_entity(
        execution,
        &original.source,
        "observation-alone-is-not-a-component",
    );
    let next = capture(execution, &original.source);
    original.medium.file_checkpoint(next.clone());
    let roster = next
        .inspect_component_roster(execution, source)
        .unwrap()
        .unwrap();
    assert_eq!(roster.retained_roots, 1);
    drop(observed);
}
