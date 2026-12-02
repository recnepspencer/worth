//! Retained-commit branch-head navigation: a live head moves in place to an
//! older retained commit without authoring one, refuses a stale expected
//! head, and is replayed by recovery onto the same branch.
use super::branch_history_publications::{create_entity, update_entity};
use super::branch_history_recovery::{current_head, recover};
use super::checkpoint_truth_observation::read_entity_aspect_field_display;
use worth_execution::ExecutionRequest;
use worth_relational::facade::branch::{
    AdmittedRelationalBranchBasis, RelationalBranchNavigationDenial as Denial,
    RelationalBranchTransitionStop as Stop,
};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::aspect_storage::definition::{aspect_key, field_key};
use worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot;
use worth_testkit_relational::durable_medium::TestDurableMedium;
use worth_testkit_relational::durable_publication::{durable_runtime, memory_runtime};

fn main() -> BranchId {
    BranchId("main".into())
}

fn name(execution: &ExecutionRequest<'_, '_>, runtime: &RelationalRuntime, id: EntityId) -> String {
    read_entity_aspect_field_display(
        execution,
        runtime,
        &main(),
        id,
        aspect_key("name"),
        field_key("name"),
    )
}

fn head_basis(runtime: &RelationalRuntime) -> AdmittedRelationalBranchBasis {
    runtime
        .owner_component_services()
        .basis_port()
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap()
}

fn rename(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    id: EntityId,
    to: &str,
) {
    let result = update_entity(execution, runtime, id, to);
    release_test_commit_snapshot(runtime, &result);
}

fn navigate(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    expected: &AdmittedRelationalBranchBasis,
    target: &AdmittedRelationalBranchBasis,
) -> Result<AdmittedRelationalBranchBasis, Stop<Denial>> {
    runtime
        .owner_component_services()
        .lifecycle_port()
        .navigate_branch(execution, expected, target)
}

#[test]
fn navigation_moves_the_live_head_to_a_retained_commit_and_back() {
    let request = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&request);
    let runtime = memory_runtime();
    let id = create_entity(execution, &runtime, "v1");
    let at_v1 = head_basis(&runtime);
    let v1_head = current_head(&runtime, &main()).unwrap();
    rename(execution, &runtime, id, "v2");
    let at_v2 = head_basis(&runtime);
    let v2_head = current_head(&runtime, &main()).unwrap();

    let undone = navigate(execution, &runtime, &at_v2, &at_v1).unwrap();
    assert_eq!(current_head(&runtime, &main()), Some(v1_head.clone()));
    assert_eq!(name(execution, &runtime, id), "v1");
    assert_eq!(
        undone.reference().generation().get(),
        at_v2.reference().generation().get() + 1,
        "navigation advances the generation by exactly one"
    );
    let services = runtime.owner_component_services();
    assert!(services.basis_port().compare_current_exact(&undone).is_ok());
    assert!(
        services.basis_port().compare_current_exact(&at_v1).is_err(),
        "the original basis of the target never compares current again"
    );

    let redone = navigate(execution, &runtime, &undone, &at_v2).unwrap();
    assert_eq!(current_head(&runtime, &main()), Some(v2_head));
    assert_eq!(name(execution, &runtime, id), "v2");
    assert!(redone.reference().generation() > undone.reference().generation());
}

#[test]
fn navigation_refuses_a_stale_expected_head_or_the_current_target() {
    let request = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&request);
    let runtime = memory_runtime();
    let id = create_entity(execution, &runtime, "v1");
    let at_v1 = head_basis(&runtime);
    rename(execution, &runtime, id, "v2");
    let at_v2 = head_basis(&runtime);
    rename(execution, &runtime, id, "v3");
    let v3_head = current_head(&runtime, &main());

    assert!(matches!(
        navigate(execution, &runtime, &at_v2, &at_v1),
        Err(Stop::Denied(Denial::StaleExpectedHead))
    ));
    let at_v3 = head_basis(&runtime);
    assert!(matches!(
        navigate(execution, &runtime, &at_v3, &at_v3),
        Err(Stop::Denied(Denial::AlreadyAtTarget))
    ));
    assert_eq!(
        current_head(&runtime, &main()),
        v3_head,
        "refusals move nothing"
    );
    assert_eq!(name(execution, &runtime, id), "v3");
}

#[test]
fn recovery_replays_navigation_and_a_commit_authored_from_the_navigated_head() {
    let request = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&request);
    let medium = TestDurableMedium::new();
    let runtime = durable_runtime(&medium);
    let id = create_entity(execution, &runtime, "v1");
    let at_v1 = head_basis(&runtime);
    let v1_head = current_head(&runtime, &main()).unwrap();
    rename(execution, &runtime, id, "v2");
    let at_v2 = head_basis(&runtime);
    navigate(execution, &runtime, &at_v2, &at_v1).unwrap();
    drop((at_v1, at_v2));

    let navigated = recover(execution, &medium, durable_runtime(&medium)).1;
    assert_eq!(current_head(&navigated, &main()), Some(v1_head.clone()));
    assert_eq!(name(execution, &navigated, id), "v1");

    rename(execution, &runtime, id, "v2-prime");
    let diverged = current_head(&runtime, &main()).unwrap();
    assert_eq!(
        diverged.parents,
        vec![v1_head.commit_id],
        "authored from the navigated head"
    );
    let recovered = recover(execution, &medium, durable_runtime(&medium)).1;
    assert_eq!(current_head(&recovered, &main()), Some(diverged));
    assert_eq!(name(execution, &recovered, id), "v2-prime");
}
