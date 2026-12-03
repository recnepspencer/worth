//! All checkpoint index recovery paths require the same fork and commit lineage.
mod binding_fixture;
mod recovery_fixture;
mod seeded_recovery;
use binding_fixture::rebind_checkpoint;
use recovery_fixture::{assert_binding_rejected, assert_binding_survives_reclose};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    durability::{
        RelationalCheckpointArtifactPolicy, RelationalNativeCheckpoint, RelationalRecoveryStop,
    },
    history::BranchId,
    indexes::{
        DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexGeneration, DerivedIndexId,
        DerivedIndexKind,
    },
    mvcc::RelationalTransactionIntent,
    runtime::RelationalRuntime,
    storage::RelationalStorageUnavailableCause,
    transactions::RelationalExecutionDenialCause,
};
use worth_testkit_relational::{
    aspect_storage::{
        aspect_field_locator, aspect_key, field_key, publications::release_test_commit_snapshot,
    },
    cold_recovery::{capture_external_carrying, capture_external_checkpoint, members_source},
    durable_medium::immutable_members::ImmutableCheckpointMemberSource,
    durable_publication::{batch_create, memory_runtime},
    shared_relational_certification_test_execution_policy::serial_request,
};

#[test]
fn cold_index_binding_keeps_the_authoring_scope_across_a_retired_fork() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let mut producer = producer(execution);
    let main = BranchId("main".into());
    let index = scoped_index(&producer);
    let generation = build_at_head(execution, &producer, index, main.clone());
    let mid = fork(execution, &producer, &main, "mid");
    let leaf = fork(execution, &producer, &mid, "leaf");
    let mid_identity = producer.branch_identity(&mid).unwrap();
    producer.delete_branch(execution, &mid_identity).unwrap();
    assert!(producer.branch_identity(&mid).is_err());

    assert_binding_survives_reclose(execution, &producer, &leaf, &generation);
}

#[test]
fn cold_index_binding_keeps_a_non_authoring_scope_across_a_retired_fork() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let mut producer = producer(execution);
    let main = BranchId("main".into());
    let grandmid = fork(execution, &producer, &main, "grandmid");
    let index = scoped_index(&producer);
    let generation = build_at_head(execution, &producer, index, grandmid.clone());
    assert_eq!(generation.applicability.branch_id, grandmid);
    let mid = fork(execution, &producer, &grandmid, "mid");
    let leaf = fork(execution, &producer, &mid, "leaf");
    let mid_identity = producer.branch_identity(&mid).unwrap();
    producer.delete_branch(execution, &mid_identity).unwrap();
    assert!(producer.branch_identity(&mid).is_err());

    assert_binding_survives_reclose(execution, &producer, &leaf, &generation);
}

#[test]
fn cold_index_binding_rejects_a_sibling_generation() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = producer(execution);
    let main = BranchId("main".into());
    let sibling = fork(execution, &producer, &main, "sibling");
    let selected = fork(execution, &producer, &main, "selected");
    advance(execution, &producer, &sibling, "sibling-edit");
    advance(execution, &producer, &selected, "selected-edit");
    let index = scoped_index(&producer);
    let foreign = build_at_head(execution, &producer, index, sibling);
    let lawful = build_at_head(execution, &producer, index, selected);

    assert_binding_rejected(execution, &producer, &lawful, &foreign);
}

#[test]
fn cold_index_binding_rejects_a_source_generation_after_the_fork_point() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = producer(execution);
    let main = BranchId("main".into());
    let fork = fork(execution, &producer, &main, "fork");
    advance(execution, &producer, &main, "post-fork-source-edit");
    advance(execution, &producer, &fork, "fork-edit");
    let index = scoped_index(&producer);
    let foreign = build_at_head(execution, &producer, index, main);
    let lawful = build_at_head(execution, &producer, index, fork);

    assert_binding_rejected(execution, &producer, &lawful, &foreign);
}

#[test]
fn cold_index_binding_rejects_a_child_scope_at_the_shared_fork_commit() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = producer(execution);
    let main = BranchId("main".into());
    let fork = fork(execution, &producer, &main, "child");
    let index = scoped_index(&producer);
    let lawful = build_at_head(execution, &producer, index, main);
    let foreign = build_at_head(execution, &producer, index, fork);
    assert_eq!(foreign.source_commit_id, lawful.source_commit_id);

    assert_binding_rejected(execution, &producer, &lawful, &foreign);
}

fn producer(execution: &ExecutionRequest<'_, '_>) -> RelationalRuntime {
    let runtime = memory_runtime();
    advance(execution, &runtime, &BranchId("main".into()), "fork-anchor");
    runtime
}

fn advance(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    name: &str,
) {
    let identity = runtime.branch_identity(branch).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(batch_create(name), execution.allocation_policy())
        .unwrap();
    let outcome = transaction.commit(execution, runtime).unwrap();
    release_test_commit_snapshot(runtime, &outcome);
}

fn fork(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    parent: &BranchId,
    name: &str,
) -> BranchId {
    let branch = BranchId(name.into());
    let (_, source) = runtime.observe_fork_source(parent).unwrap();
    runtime
        .fork_branch(execution, branch.clone(), source)
        .unwrap();
    branch
}

fn scoped_index(runtime: &RelationalRuntime) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "checkpoint-name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: aspect_field_locator(aspect_key("name"), field_key("name")),
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .unwrap()
        .index_id
}

fn build_at_head(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    index: DerivedIndexId,
    branch: BranchId,
) -> DerivedIndexGeneration {
    let identity = runtime.branch_identity(&branch).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let mut built = runtime.index_authority().build_for_basis(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: basis.observation().commit_id().unwrap(),
            branch_id: branch,
            index_ids: vec![index],
        },
        &basis,
    );
    assert!(built.failed_indexes.is_empty(), "{built:?}");
    built.generations.pop().unwrap()
}
