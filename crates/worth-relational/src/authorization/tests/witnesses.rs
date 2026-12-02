use crate::tests::support::{
    aspect_field_locator, aspect_key, create_entity, create_relation, field_key,
    runtime_with_test_schema,
};

use super::{forward_traversal, ENTITY_KIND, RELATION_KIND};
use crate::authorization::{
    RelationalAuthorizationFieldComparison, RelationalAuthorizationFieldConstraint,
    RelationalAuthorizationFieldOperand, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationPathPlan, RelationalAuthorizationPlanDenial,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection,
    RelationalAuthorizationTraversalMode,
};

#[test]
fn field_comparison_cannot_join_values_from_different_path_witnesses() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let principal = create_entity(execution, &runtime, "witness-principal");
    let left_a = create_entity(execution, &runtime, "A");
    let right_b = create_entity(execution, &runtime, "B");
    let left_b = create_entity(execution, &runtime, "B");
    let right_a = create_entity(execution, &runtime, "A");
    let scope = create_entity(execution, &runtime, "witness-scope");
    connect_branch(
        execution, &runtime, principal, left_a, right_b, scope, "first",
    );
    connect_branch(
        execution, &runtime, principal, left_b, right_a, scope, "second",
    );

    let evidence = observe_same_witness_names(execution, &runtime, principal, scope);
    assert!(
        !evidence.paths()[0].matched(),
        "cross-branch A/A and B/B values must not form a synthetic witness"
    );

    let matching_left = create_entity(execution, &runtime, "same");
    let matching_right = create_entity(execution, &runtime, "same");
    connect_branch(
        execution,
        &runtime,
        principal,
        matching_left,
        matching_right,
        scope,
        "matching",
    );
    let evidence = observe_same_witness_names(execution, &runtime, principal, scope);
    assert!(evidence.paths()[0].matched());
}

/// An `all` step keeps one witness per entity it reaches, so a comparison
/// between an entity reached before that step and one reached after would see
/// an arbitrary predecessor and could drop a matching witness. Such a plan is
/// refused; comparisons with the shared principal or with entities reached at
/// or after the `all` step stay admissible.
#[test]
fn field_comparison_reaching_back_across_an_all_step_is_refused() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = runtime_with_test_schema();
    let principal = create_entity(execution, &runtime, "all-principal");
    let scope = create_entity(execution, &runtime, "all-scope");
    let snapshot = runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let name = aspect_field_locator(aspect_key("name"), field_key("name"));
    let all = RelationalAuthorizationTraversal::with_mode(
        RELATION_KIND,
        ENTITY_KIND,
        ENTITY_KIND,
        RelationalAuthorizationTraversalDirection::Forward,
        RelationalAuthorizationTraversalMode::All,
    );
    let plan = |left: usize, right: usize| {
        let path = RelationalAuthorizationPathPlan::new(
            [forward_traversal(), all.clone(), forward_traversal()],
            [],
        )
        .with_field_constraints([RelationalAuthorizationFieldConstraint::new(
            RelationalAuthorizationFieldOperand::new(left, ENTITY_KIND, name.clone()),
            RelationalAuthorizationFieldComparison::Equal,
            RelationalAuthorizationFieldOperand::new(right, ENTITY_KIND, name.clone()),
        )]);
        RelationalAuthorizationObservationPlan::try_new(
            snapshot.clone(),
            principal,
            scope,
            ENTITY_KIND,
            ENTITY_KIND,
            [path],
        )
    };
    assert_eq!(
        plan(1, 3).err(),
        Some(
            RelationalAuthorizationPlanDenial::ConstraintAcrossAllTraversal {
                path: 0,
                constraint: 0,
                traversal: 1,
            }
        )
    );
    assert!(
        plan(0, 3).is_ok(),
        "the principal is shared by every witness"
    );
    assert!(
        plan(2, 3).is_ok(),
        "both entities are reached at or after `all`"
    );
}

fn observe_same_witness_names(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &crate::runtime::RelationalRuntime,
    principal: crate::identity::data::EntityId,
    scope: crate::identity::data::EntityId,
) -> crate::authorization::RelationalAuthorizationObservationEvidence {
    let name_field = aspect_field_locator(aspect_key("name"), field_key("name"));
    let path = RelationalAuthorizationPathPlan::new(
        [
            forward_traversal(),
            forward_traversal(),
            forward_traversal(),
        ],
        [],
    )
    .with_field_constraints([RelationalAuthorizationFieldConstraint::new(
        RelationalAuthorizationFieldOperand::new(1, ENTITY_KIND, name_field.clone()),
        RelationalAuthorizationFieldComparison::Equal,
        RelationalAuthorizationFieldOperand::new(2, ENTITY_KIND, name_field),
    )]);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        runtime
            .visibility_authority()
            .snapshot()
            .expect("current snapshot fixture is admitted"),
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path],
    )
    .expect("same-witness comparison plan is structurally valid");
    runtime
        .observe_authorization(plan, execution)
        .expect("same-witness graph observation")
}

fn connect_branch(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &crate::runtime::RelationalRuntime,
    principal: crate::identity::data::EntityId,
    left: crate::identity::data::EntityId,
    right: crate::identity::data::EntityId,
    scope: crate::identity::data::EntityId,
    label: &str,
) {
    create_relation(
        execution,
        runtime,
        principal,
        left,
        &format!("{label}-principal-left"),
    );
    create_relation(
        execution,
        runtime,
        left,
        right,
        &format!("{label}-left-right"),
    );
    create_relation(
        execution,
        runtime,
        right,
        scope,
        &format!("{label}-right-scope"),
    );
}
