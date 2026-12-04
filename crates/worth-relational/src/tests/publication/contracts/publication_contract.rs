use crate::tests::support::*;

#[test]
fn subscriber_patch_and_snapshot_visibility_agree_with_the_commit_result() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = runtime_with_test_schema();
    let committed = create_entity_outcome(execution, &runtime, "anchor");

    let publication = runtime.publication();
    let observation = publication.observation_snapshot();
    let subscriber = publication
        .read_subscriber_stream(SubscriberResumeRequest::from_head(8))
        .unwrap();

    assert_eq!(subscriber.patches[0].position, committed.patch_position());
    assert_eq!(
        observation.latest_commit_id,
        Some(committed.commit.commit_id)
    );
    assert_eq!(
        observation.publication_snapshot_id,
        Some(committed.final_snapshot_id())
    );
    assert!(subscriber.latest_available_checkpoint.is_some());
}

#[test]
fn publication_diagnostics_snapshot_projects_canonical_commit_summary() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = runtime_with_test_schema();
    let committed = create_entity_outcome(execution, &runtime, "anchor");
    let snapshot = runtime.publication().diagnostics_snapshot();

    assert_eq!(
        snapshot.observation.latest_commit_id,
        Some(committed.commit.commit_id)
    );
    assert_eq!(
        snapshot.diagnostics,
        [committed.envelope().diagnostics_summary.clone()]
    );
}

fn retire_roles(
    [source, output]: [crate::identity::data::EntityId; 2],
) -> [crate::mvcc::publication::application_publication::RequiredOutputRoleTarget; 2] {
    use crate::mvcc::publication::application_publication::{
        RequiredOutputRolePosture, RequiredOutputRoleTarget,
    };
    [("source", source), ("output", output)].map(|(role, id)| RequiredOutputRoleTarget {
        role: role.into(),
        entity_name: "native-unit-output".into(),
        kind: KindId(1),
        posture: RequiredOutputRolePosture::Retire,
        target: crate::transactions::data::EntityReference::Existing(id),
    })
}

#[test]
fn authored_retirement_anchor_selection_refuses_a_foreign_runtime_basis() {
    let host = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let local = OwnedOutputFixture::publish(execution, None);
    let foreign = OwnedOutputFixture::publish(execution, None);
    let basis = test_owner_main_basis(&foreign.runtime).unwrap();
    let roles = retire_roles([foreign.source, foreign.output]);
    assert_eq!(
        foreign
            .runtime
            .select_authored_retirement_anchors(execution, &foreign.installed, &basis, &roles)
            .unwrap(),
        Some(crate::facade::mvcc::AuthoredRetirementAnchors::declared(
            foreign.source,
            vec![]
        ))
    );
    let refusal = local
        .runtime
        .select_authored_retirement_anchors(execution, &local.installed, &basis, &roles)
        .expect_err("a different runtime's current custody cannot select local anchors");
    assert!(refusal.detail().contains("foreign or stale branch basis"));
}

#[test]
fn authored_retirement_anchor_selection_refuses_a_retained_basis_after_head_advance() {
    let host = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let fixture = OwnedOutputFixture::publish(execution, None);
    let basis = test_owner_main_basis(&fixture.runtime).unwrap();
    let roles = retire_roles([fixture.source, fixture.output]);
    let select = |basis| {
        fixture.runtime.select_authored_retirement_anchors(
            execution,
            &fixture.installed,
            basis,
            &roles,
        )
    };
    assert_eq!(
        select(&basis).unwrap(),
        Some(crate::facade::mvcc::AuthoredRetirementAnchors::declared(
            fixture.source,
            vec![]
        ))
    );
    create_entity(execution, &fixture.runtime, "unrelated-head-advance");
    let refusal = select(&basis).expect_err("advancing the branch invalidates retained selection");
    assert!(refusal.detail().contains("foreign or stale branch basis"));
    let current = test_owner_main_basis(&fixture.runtime).unwrap();
    assert_eq!(
        select(&current).unwrap(),
        Some(crate::facade::mvcc::AuthoredRetirementAnchors::declared(
            fixture.source,
            vec![]
        ))
    );
}
