use crate::facade::durability::RecoveryVerificationMode;
use crate::facade::history::BranchId;
use crate::facade::transactions::{
    EntityReference, MutationIntent, RelationMutationIntent, UpdateRelationEndpointsIntent,
    WorkerIntentBatch,
};
use crate::tests::support::{
    aspect_key, create_entity, create_relation, delete_relation_on_branch, field_key,
    runtime_with_test_schema, update_entity,
};
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, CanonicalFieldPath, InternedString, LocatorAuthority,
};

use super::{allow_plan, authorization_fixture, forward_traversal, ENTITY_KIND, RELATION_KIND};
use crate::authorization::{
    RelationalAuthorizationDependencyDenial, RelationalAuthorizationDurableDependencies,
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    RelationalAuthorizationPredicate, MAXIMUM_AUTHORIZATION_DEPENDENCY_BYTES,
};

#[test]
fn planned_locator_is_resolved_to_native_authoritative_revision() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let path = RelationalAuthorizationPathPlan::new(
        [forward_traversal(), forward_traversal()],
        [RelationalAuthorizationPredicate::new(
            1,
            ENTITY_KIND,
            AspectFieldLocator::new(
                LocatorAuthority::Planned,
                aspect_key("name"),
                CanonicalFieldPath::single(field_key("name")),
            ),
            AspectValue::String(InternedString::Raw("approver".to_owned())),
        )],
    );
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot,
        fixture.principal,
        fixture.scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path],
    )
    .expect("planned locator participates in the installed path");
    let evidence = fixture
        .runtime
        .observe_authorization(plan, execution)
        .unwrap();
    assert!(evidence.paths()[0].matched());
    fixture
        .runtime
        .capture_authorization_durable_dependencies(&evidence, execution)
        .expect("planned locator is stamped against its authoritative source field");
}

#[test]
fn source_native_stamp_survives_unrelated_publication_and_wire_roundtrip() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let before = stamp_now(execution, &fixture);
    let wire = before.to_wire(execution).expect("bounded stamp encodes");
    assert!(wire.len() <= MAXIMUM_AUTHORIZATION_DEPENDENCY_BYTES * 2);
    let recovered = RelationalAuthorizationDurableDependencies::from_wire(execution, &wire)
        .expect("canonical stamp decodes after restart");
    assert!(before.matches(&recovered));
    assert!(recovered
        .source_revisions_match(
            &fixture.runtime,
            execution,
            &fixture
                .runtime
                .visibility_authority()
                .snapshot()
                .expect("current snapshot fixture is admitted")
        )
        .unwrap());

    let unrelated = create_entity(execution, &fixture.runtime, "unrelated");
    let other = create_entity(execution, &fixture.runtime, "other");
    create_relation(
        execution,
        &fixture.runtime,
        unrelated,
        other,
        "unrelated-edge",
    );
    assert!(recovered.matches(&stamp_now(execution, &fixture)));
    assert!(recovered
        .source_revisions_match(
            &fixture.runtime,
            execution,
            &fixture
                .runtime
                .visibility_authority()
                .snapshot()
                .expect("current snapshot fixture is admitted")
        )
        .unwrap());
}

#[test]
fn pinned_stamp_does_not_depend_on_which_snapshot_is_latest() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    // An off-path edge in the pinned root: a whole-graph read would record it.
    let bystander = create_entity(execution, &fixture.runtime, "bystander");
    let other = create_entity(execution, &fixture.runtime, "bystander-other");
    create_relation(
        execution,
        &fixture.runtime,
        bystander,
        other,
        "bystander-edge",
    );
    let pinned = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let observe_pinned = || {
        fixture
            .runtime
            .observe_authorization(
                allow_plan(pinned.clone(), fixture.principal, fixture.scope),
                execution,
            )
            .expect("the pinned policy can be observed")
    };
    let stamp = |evidence| {
        fixture
            .runtime
            .capture_authorization_durable_dependencies(&evidence, execution)
            .expect("the pinned exact root has native provenance")
    };
    let first = observe_pinned();
    let first_counters = first.counters();
    let while_latest = stamp(first);

    let later = create_entity(execution, &fixture.runtime, "later");
    let later_other = create_entity(execution, &fixture.runtime, "later-other");
    create_relation(
        execution,
        &fixture.runtime,
        later,
        later_other,
        "later-edge",
    );

    // The same basis answers the same dependencies once a later publication
    // exists: evaluation reads the basis's own root, not the latest edition.
    let after_later = observe_pinned();
    assert_eq!(after_later.counters(), first_counters);
    assert_eq!(after_later.paths()[0].relations().len(), 2);
    assert!(stamp(after_later).matches(&while_latest));
}

#[test]
fn predicate_field_change_back_cannot_revive_old_stamp() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let evidence = fixture
        .runtime
        .observe_authorization(
            allow_plan(snapshot, fixture.principal, fixture.scope),
            execution,
        )
        .expect("original path is observable");
    let role = evidence.paths()[0]
        .witness()
        .and_then(|witness| witness.entity_at(1))
        .expect("approved role is in the original witness");
    let before = fixture
        .runtime
        .capture_authorization_durable_dependencies(&evidence, execution)
        .expect("exact original provenance");
    update_entity(execution, &fixture.runtime, role, "temporarily-disabled");
    update_entity(execution, &fixture.runtime, role, "approver");
    assert!(!before.matches(&stamp_now(execution, &fixture)));
    assert!(!before
        .source_revisions_match(
            &fixture.runtime,
            execution,
            &fixture
                .runtime
                .visibility_authority()
                .snapshot()
                .expect("current snapshot fixture is admitted")
        )
        .unwrap());
}

#[test]
fn adjacency_add_remove_cannot_revive_old_stamp() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let before = stamp_now(execution, &fixture);
    // The scope's inverse list anchors the point check, so the stamp
    // depends on its revision: an edge added into the scope and removed again
    // still moves that revision.
    let detour = create_entity(execution, &fixture.runtime, "detour");
    let edge = create_relation(
        execution,
        &fixture.runtime,
        detour,
        fixture.scope,
        "detour-edge",
    );
    delete_relation_on_branch(
        execution,
        &fixture.runtime,
        edge,
        BranchId("main".to_owned()),
    );
    assert!(!before.matches(&stamp_now(execution, &fixture)));
    assert!(!before
        .source_revisions_match(
            &fixture.runtime,
            execution,
            &fixture
                .runtime
                .visibility_authority()
                .snapshot()
                .expect("current snapshot fixture is admitted")
        )
        .unwrap());
}

#[test]
fn relation_retarget_and_return_cannot_revive_old_stamp() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let before = stamp_now(execution, &fixture);
    let alternative = create_entity(execution, &fixture.runtime, "alternative-scope");
    let role = role_for(execution, &fixture);
    retarget(execution, &fixture, role, alternative);
    retarget(execution, &fixture, role, fixture.scope);
    assert!(!before.matches(&stamp_now(execution, &fixture)));
    assert!(!before
        .source_revisions_match(
            &fixture.runtime,
            execution,
            &fixture
                .runtime
                .visibility_authority()
                .snapshot()
                .expect("current snapshot fixture is admitted")
        )
        .unwrap());
}

fn stamp_now(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    fixture: &super::AuthorizationFixture,
) -> RelationalAuthorizationDurableDependencies {
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let evidence = fixture
        .runtime
        .observe_authorization(
            allow_plan(snapshot, fixture.principal, fixture.scope),
            execution,
        )
        .expect("the current policy can be observed");
    fixture
        .runtime
        .capture_authorization_durable_dependencies(&evidence, execution)
        .expect("the current exact root has native provenance")
}

fn role_for(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    fixture: &super::AuthorizationFixture,
) -> crate::identity::data::EntityId {
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    fixture
        .runtime
        .observe_authorization(
            allow_plan(snapshot, fixture.principal, fixture.scope),
            execution,
        )
        .unwrap()
        .paths()[0]
        .witness()
        .unwrap()
        .entity_at(1)
        .unwrap()
}

fn retarget(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    fixture: &super::AuthorizationFixture,
    role: crate::identity::data::EntityId,
    target: crate::identity::data::EntityId,
) {
    let mut transaction =
        crate::tests::support::test_owner_begin_transaction_for_main(&fixture.runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("retarget-approval-path").push(MutationIntent::Relation(
                RelationMutationIntent::UpdateEndpoints(UpdateRelationEndpointsIntent {
                    relation_id: fixture.role_scope_relation,
                    kind_id: RELATION_KIND,
                    source: EntityReference::Existing(role),
                    target: EntityReference::Existing(target),
                }),
            )),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap();
    transaction.commit(execution, &fixture.runtime).unwrap();
}

mod funding;

#[path = "durable_dependencies/wire_admission.rs"]
mod wire_admission;

#[path = "durable_dependencies/recovery.rs"]
mod recovery;
