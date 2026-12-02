//! A settlement couples exactly the entities its staged candidate writes.
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::settlement_coupled_sources;
use worth_execution::ExecutionRequest;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    AspectFieldPatch, CreateIntent, CreatedEntityRef, DeleteEntityIntent, DeleteRelationIntent,
    EntityMutationIntent, EntityReference, EntitySpec, MutationIntent, RecordRef,
    RelationMutationIntent, RelationSpec, UpdateEntityFieldsIntent, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, changed_entities, release_test_commit_snapshot,
};
use worth_relational::facade::config::CascadeDeletePolicy;
use worth_testkit_relational::aspect_storage::publications::string_aspect_field_patch;
use worth_testkit_relational::aspect_storage::{aspect_key, field_key, AspectSchemaFixture};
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

    let sources = settlement_coupled_sources(execution, &runtime, &merging).unwrap();

    let mut expected = vec![edited, retired, carried, endpoint];
    expected.sort_unstable();
    assert_eq!(sources, expected);
    // Selection is bounded by the diff, not by what the target retains.
    assert!(sources.len() <= merging.footprint().writes().len());
}

#[test]
fn a_settlement_that_writes_nothing_or_only_fresh_entities_couples_no_source() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let merging = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::carrying_identities())
        .unwrap();
    assert!(settlement_coupled_sources(execution, &runtime, &merging)
        .unwrap()
        .is_empty());
    let mut fresh_only = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::carrying_identities())
        .unwrap();
    fresh_only
        .push_batch(
            WorkerIntentBatch::new("fresh").push(entity(ClientKey::raw("fresh-only"), "fresh")),
            execution.allocation_policy(),
        )
        .unwrap();
    assert!(settlement_coupled_sources(execution, &runtime, &fresh_only)
        .unwrap()
        .is_empty());
}

#[test]
fn a_settlement_that_retires_a_relation_couples_both_endpoints() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let fixture = AspectSchemaFixture::with_default_declared_aspects(
        CascadeDeletePolicy::RetainDanglingForAudit,
    );
    let runtime = fixture.build_runtime();
    let named = |key: &str| {
        MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: fixture.entity_kind_id,
            client_key: ClientKey::raw(key),
            fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), key)]),
        }))
    };
    let batch = WorkerIntentBatch::new("held")
        .push(named("left"))
        .push(named("right"))
        .push(MutationIntent::Create(CreateIntent::Relation(
            RelationSpec {
                partition_id: PartitionId::main(),
                kind_id: fixture.relation_kind_id,
                client_key: ClientKey::raw("link"),
                source: created(&fixture, "left"),
                target: created(&fixture, "right"),
                fields: AspectFieldPatch::default(),
            },
        )));
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let outcome = transaction.commit(execution, &runtime).unwrap();
    let created_entities = outcome.semantic_result().created_entities();
    let left = created_entities
        .iter()
        .find(|entry| entry.key.client_key == "left")
        .unwrap()
        .assigned;
    let right = created_entities
        .iter()
        .find(|entry| entry.key.client_key == "right")
        .unwrap()
        .assigned;
    let link = outcome.semantic_result().created_relations()[0].assigned;
    release_test_commit_snapshot(&runtime, &outcome);

    let main = runtime.main_branch_identity();
    let before = runtime.admit_branch_basis(&main).unwrap();
    let mut merging = runtime
        .begin_branch_transaction(&before, RelationalTransactionIntent::carrying_identities())
        .unwrap();
    let batch = WorkerIntentBatch::new("merge").push(MutationIntent::Relation(
        RelationMutationIntent::Delete(DeleteRelationIntent { relation_id: link }),
    ));
    merging
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    // Retiring an existing relation couples both endpoints so producers scoped
    // on either endpoint can recompute atomically inside the settlement.
    let mut expected = vec![left, right];
    expected.sort_unstable();
    assert_eq!(
        settlement_coupled_sources(execution, &runtime, &merging).unwrap(),
        expected
    );
}

#[test]
fn a_retargeted_relation_couples_its_prior_and_new_sources() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let fixture = AspectSchemaFixture::with_default_declared_aspects(
        CascadeDeletePolicy::RetainDanglingForAudit,
    );
    let runtime = fixture.build_runtime();
    let mut batch = WorkerIntentBatch::new("held");
    for key in ["old-source", "old-target", "new-source"] {
        batch = batch.push(entity(ClientKey::raw(key), key));
    }
    let batch = batch.push(MutationIntent::Create(CreateIntent::Relation(
        RelationSpec {
            partition_id: PartitionId::main(),
            kind_id: fixture.relation_kind_id,
            client_key: ClientKey::raw("link"),
            source: created(&fixture, "old-source"),
            target: created(&fixture, "old-target"),
            fields: AspectFieldPatch::default(),
        },
    )));
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let outcome = transaction.commit(execution, &runtime).unwrap();
    let entities = outcome.semantic_result().created_entities();
    let new_source = entities
        .iter()
        .find(|row| row.key.client_key == "new-source")
        .unwrap()
        .assigned;
    let link = outcome.semantic_result().created_relations()[0].assigned;
    let carried = {
        let (_, fork) = runtime
            .observe_fork_source(&worth_relational::facade::history::BranchId("main".into()))
            .unwrap();
        let side = worth_relational::facade::history::BranchId("side".into());
        runtime.fork_branch(execution, side.clone(), fork).unwrap();
        let basis = runtime
            .admit_branch_basis(&runtime.branch_identity(&side).unwrap())
            .unwrap();
        let mut transaction = runtime
            .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
            .unwrap();
        transaction
            .push_batch(
                WorkerIntentBatch::new("carry")
                    .push(entity(ClientKey::raw("carried-target"), "target")),
                execution.allocation_policy(),
            )
            .unwrap();
        let committed = transaction.commit(execution, &runtime).unwrap();
        let carried = committed.semantic_result().created_entities()[0].assigned;
        release_test_commit_snapshot(&runtime, &committed);
        carried
    };
    release_test_commit_snapshot(&runtime, &outcome);
    let before = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let mut merge = runtime
        .begin_branch_transaction(&before, RelationalTransactionIntent::carrying_identities())
        .unwrap();
    let carried_key = ClientKey::carried(&RecordRef::Entity(carried));
    let batch = WorkerIntentBatch::new("retarget")
        .push(entity(carried_key.clone(), "carried-target"))
        .push(MutationIntent::Relation(
            RelationMutationIntent::UpdateEndpoints(
                worth_relational::facade::transactions::UpdateRelationEndpointsIntent {
                    relation_id: link,
                    kind_id: fixture.relation_kind_id,
                    source: EntityReference::Existing(new_source),
                    target: EntityReference::Created(CreatedEntityRef {
                        partition_id: carried.partition_id,
                        kind_id: fixture.entity_kind_id,
                        client_key: carried_key,
                    }),
                },
            ),
        ));
    merge
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let mut expected = entities.iter().map(|row| row.assigned).collect::<Vec<_>>();
    expected.push(carried);
    expected.sort_unstable();
    assert_eq!(
        settlement_coupled_sources(execution, &runtime, &merge).unwrap(),
        expected
    );
}

fn created(fixture: &AspectSchemaFixture, key: &str) -> EntityReference {
    EntityReference::Created(CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: fixture.entity_kind_id,
        client_key: ClientKey::raw(key),
    })
}
