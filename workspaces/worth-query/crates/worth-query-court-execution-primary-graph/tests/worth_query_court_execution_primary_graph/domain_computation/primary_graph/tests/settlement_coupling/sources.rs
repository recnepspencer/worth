//! A settlement couples exactly the entities its staged candidate writes.
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::settlement_coupled_sources;
use worth_execution::ExecutionRequest;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    AspectFieldPatch, CreateIntent, CreatedEntityRef, DeleteEntityIntent, EntityMutationIntent,
    EntityReference, EntitySpec, MutationIntent, RecordRef, RelationSpec, UpdateEntityFieldsIntent,
    WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, changed_entities, release_test_commit_snapshot,
};
use worth_testkit_relational::durable_publication::{field_patch, memory_runtime};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

fn entity(key: ClientKey, name: &str) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: key,
        fields: field_patch("name", "name", name),
    }))
}

/// Commit `count` entities to main in one ordinary commit.
fn held(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    count: usize,
) -> Vec<EntityId> {
    let mut batch = WorkerIntentBatch::new("held");
    for at in 0..count {
        batch = batch.push(entity(ClientKey::raw(format!("held-{at}")), "held"));
    }
    let mut transaction = begin_main_transaction(runtime);
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let outcome = transaction.commit(execution, runtime).unwrap();
    let held = changed_entities(&outcome);
    release_test_commit_snapshot(runtime, &outcome);
    held
}

#[test]
fn a_settlement_couples_exactly_the_entities_its_candidate_writes() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    // The target retains many records; the merge diff touches two of them.
    let target = held(execution, &runtime, 64);
    let (edited, retired) = (target[3], target[40]);
    // Identities another branch issued, which the merge carries in.
    let carried = EntityId::new(PartitionId::main(), 1 << 20, 1);
    let endpoint = EntityId::new(PartitionId::main(), (1 << 20) + 1, 1);
    let endpoint_key = ClientKey::carried(&RecordRef::Entity(endpoint));
    let batch = WorkerIntentBatch::new("merge")
        .push(MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent {
                entity_id: edited,
                fields: field_patch("name", "name", "merged").into(),
            },
        )))
        .push(MutationIntent::Entity(EntityMutationIntent::Delete(
            DeleteEntityIntent { entity_id: retired },
        )))
        .push(entity(
            ClientKey::carried(&RecordRef::Entity(carried)),
            "carried",
        ))
        .push(entity(endpoint_key.clone(), "endpoint"))
        // A fresh record owns no output on the target yet.
        .push(entity(ClientKey::raw("fresh"), "fresh"))
        // A created relation names its endpoints, here written twice over.
        .push(MutationIntent::Create(CreateIntent::Relation(
            RelationSpec {
                partition_id: PartitionId::main(),
                kind_id: KindId(1),
                client_key: ClientKey::raw("link"),
                source: EntityReference::Existing(edited),
                target: EntityReference::Created(CreatedEntityRef {
                    partition_id: PartitionId::main(),
                    kind_id: KindId(1),
                    client_key: endpoint_key,
                }),
                fields: AspectFieldPatch::default(),
            },
        )));
    let mut merging = runtime
        .begin_branch_transaction(
            &runtime
                .admit_branch_basis(&runtime.main_branch_identity())
                .unwrap(),
            RelationalTransactionIntent::carrying_identities(),
        )
        .unwrap();
    merging
        .push_batch(batch, execution.allocation_policy())
        .unwrap();

    let sources = settlement_coupled_sources(&merging);

    let mut expected = vec![edited, retired, carried, endpoint];
    expected.sort_unstable();
    assert_eq!(sources, expected);
    // Selection is bounded by the diff, not by what the target retains.
    assert!(sources.len() <= merging.footprint().writes().len());
}

#[test]
fn a_settlement_that_writes_nothing_couples_no_source() {
    let runtime = memory_runtime();
    let merging = runtime
        .begin_branch_transaction(
            &runtime
                .admit_branch_basis(&runtime.main_branch_identity())
                .unwrap(),
            RelationalTransactionIntent::carrying_identities(),
        )
        .unwrap();
    assert!(settlement_coupled_sources(&merging).is_empty());
}
