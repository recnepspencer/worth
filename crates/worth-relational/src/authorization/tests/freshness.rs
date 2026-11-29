use crate::identity::data::{KindId, PartitionId};
use crate::tests::support::{create_entity, create_relation};
use crate::transactions::data::{
    AspectFieldPatch, CreateIntent, EntityReference, MutationIntent, RelationSpec,
    WorkerIntentBatch,
};

use super::{allow_plan, authorization_fixture, role_and_direct_path_plan};
use crate::authorization::RelationalAuthorizationObservationFreshness;

#[test]
fn unrelated_relation_kind_does_not_widen_authorization_causality() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let admitted_snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let admitted = fixture
        .runtime
        .observe_authorization(
            allow_plan(admitted_snapshot, fixture.principal, fixture.scope),
            execution,
        )
        .unwrap();
    let unrelated = create_entity(execution, &fixture.runtime, "unrelated-kind-target");
    create_relation_of_kind(
        execution,
        &fixture.runtime,
        fixture.principal,
        unrelated,
        KindId(99),
    );
    let current = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");

    assert_eq!(
        fixture
            .runtime
            .compare_authorization_observation(&admitted, current, execution),
        RelationalAuthorizationObservationFreshness::Fresh
    );
}

#[test]
fn newly_matching_parallel_path_stales_the_exact_observation() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let admitted_snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let admitted = fixture
        .runtime
        .observe_authorization(
            role_and_direct_path_plan(admitted_snapshot, fixture.principal, fixture.scope),
            execution,
        )
        .unwrap();
    assert!(!admitted.paths()[1].matched());

    create_relation(
        execution,
        &fixture.runtime,
        fixture.principal,
        fixture.scope,
        "newly-matching-deny",
    );
    let current = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    assert_eq!(
        fixture
            .runtime
            .compare_authorization_observation(&admitted, current, execution),
        RelationalAuthorizationObservationFreshness::Stale
    );
}

fn create_relation_of_kind(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &crate::runtime::RelationalRuntime,
    source: crate::identity::data::EntityId,
    target: crate::identity::data::EntityId,
    kind_id: KindId,
) {
    let mut transaction = crate::tests::support::test_owner_begin_transaction_for_main(runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("unrelated-kind").push(MutationIntent::Create(
                CreateIntent::Relation(RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id,
                    client_key: crate::symbols::data::ClientKey::raw("unrelated-kind"),
                    source: EntityReference::Existing(source),
                    target: EntityReference::Existing(target),
                    fields: AspectFieldPatch::default(),
                }),
            )),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("test staging stays within configured resource budgets");
    transaction.commit(execution, runtime).unwrap();
}
